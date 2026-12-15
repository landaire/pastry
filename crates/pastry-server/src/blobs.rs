use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use bytes::Bytes;
use futures_util::Stream;
use futures_util::StreamExt;
use futures_util::stream::BoxStream;
use object_store::GetOptions;
use object_store::ObjectStore;
use object_store::ObjectStoreExt;
use object_store::PutPayload;
use object_store::WriteMultipart;
use object_store::aws::AmazonS3Builder;
use object_store::local::LocalFileSystem;
use object_store::path::Path;
use object_store::prefix::PrefixStore;

use crate::crypto::CHUNK_BYTES;
use crate::crypto::ChunkSealer;
use crate::crypto::Layout;
use crate::crypto::Sealing;
use crate::error::BlobError;
use crate::paste::ByteSize;
use crate::paste::ObjectName;
use crate::sniff::ContentSniffer;
use crate::sniff::Sniffed;

/// Where file contents are kept.
pub enum StorageConfig {
    Local { directory: PathBuf },
    S3(S3Config),
}

pub struct S3Config {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,

    /// Key prefix for every object, so the bucket can hold other data.
    pub prefix: String,

    pub access_key_id: String,
    pub secret_access_key: String,
}

/// File contents in an object store, one object per file.
#[derive(Clone)]
pub struct BlobStore {
    store: Arc<dyn ObjectStore>,
}

impl BlobStore {
    pub fn open(config: StorageConfig) -> Result<Self, BlobError> {
        let store: Arc<dyn ObjectStore> = match config {
            StorageConfig::Local { directory } => {
                std::fs::create_dir_all(&directory).map_err(|source| BlobError::Directory { path: directory.clone(), source })?;
                Arc::new(LocalFileSystem::new_with_prefix(&directory)?)
            }
            StorageConfig::S3(s3) => {
                let bucket = AmazonS3Builder::new()
                    .with_endpoint(s3.endpoint)
                    .with_region(s3.region)
                    .with_bucket_name(s3.bucket)
                    .with_access_key_id(s3.access_key_id)
                    .with_secret_access_key(s3.secret_access_key)
                    .build()?;
                Arc::new(PrefixStore::new(bucket, s3.prefix))
            }
        };

        Ok(Self { store })
    }

    pub fn writer(&self, name: &ObjectName, sealing: Sealing) -> BlobWriter {
        BlobWriter {
            store: Arc::clone(&self.store),
            path: name.path(),
            upload: None,
            sealer: ChunkSealer::new(sealing),
            sniffer: ContentSniffer::new(),
            size: 0,
        }
    }

    pub async fn put_bytes(&self, path: &Path, bytes: Vec<u8>) -> Result<(), BlobError> {
        self.store.put(path, PutPayload::from(bytes)).await?;

        Ok(())
    }

    /// The whole object at `path`, or `None` when there is none.
    pub async fn get_bytes(&self, path: &Path) -> Result<Option<Bytes>, BlobError> {
        match self.store.get(path).await {
            Ok(result) => Ok(Some(result.bytes().await?)),
            Err(object_store::Error::NotFound { .. }) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub async fn delete(&self, name: &ObjectName) -> Result<(), BlobError> {
        Ok(self.store.delete(&name.path()).await?)
    }

    /// The whole plain text of a file.
    pub async fn read(&self, name: &ObjectName, layout: Layout, sealing: Sealing) -> Result<Vec<u8>, BlobError> {
        let mut plain = Vec::with_capacity(layout.plain_len() as usize);
        let mut chunks = std::pin::pin!(self.read_range(name, layout, sealing, 0..layout.plain_len()));
        while let Some(chunk) = chunks.next().await {
            plain.extend_from_slice(&chunk?);
        }

        Ok(plain)
    }

    /// Plain text of `range` of a file, fetched only as the stream is read.
    pub fn read_range(
        &self,
        name: &ObjectName,
        layout: Layout,
        sealing: Sealing,
        range: Range<u64>,
    ) -> impl Stream<Item = Result<Bytes, BlobError>> + Send + 'static {
        let verify_empty = layout.plain_len() == 0 && matches!(sealing, Sealing::Encrypted(_));
        let state = RangeReader {
            store: Arc::clone(&self.store),
            path: name.path(),
            layout,
            sealing,
            range,
            verify_empty,
            source: None,
            buffer: Vec::new(),
            next_chunk: 0,
        };

        futures_util::stream::try_unfold(state, RangeReader::next)
    }
}

/// Encrypts and uploads one file as it is received.
pub struct BlobWriter {
    store: Arc<dyn ObjectStore>,
    path: Path,

    /// Started when the first stored bytes are ready, so that a part that
    /// turns out to be empty costs no request.
    upload: Option<WriteMultipart>,

    sealer: ChunkSealer,
    sniffer: ContentSniffer,
    size: u64,
}

impl BlobWriter {
    pub async fn write(&mut self, data: &[u8]) -> Result<(), BlobError> {
        // Parts in flight are held in memory, so their number is bounded.
        const MAX_PARTS_IN_FLIGHT: usize = 4;

        if data.is_empty() {
            return Ok(());
        }

        let upload = match &mut self.upload {
            Some(upload) => upload,
            None => self.upload.insert(WriteMultipart::new(self.store.put_multipart(&self.path).await?)),
        };
        upload.wait_for_capacity(MAX_PARTS_IN_FLIGHT).await?;

        self.sealer.push(data, &mut |stored| upload.write(stored));
        self.sniffer.update(data);
        self.size += data.len() as u64;

        Ok(())
    }

    pub fn size(&self) -> ByteSize {
        ByteSize::new(self.size)
    }

    pub async fn finish(self) -> Result<WrittenBlob, BlobError> {
        let Self { store, path, upload, sealer, sniffer, size } = self;

        let mut tail = Vec::new();
        sealer.finish(&mut |stored| tail.extend_from_slice(stored));

        match upload {
            Some(mut upload) => {
                upload.write(&tail);
                upload.finish().await?;
            }
            None => {
                store.put(&path, PutPayload::from(tail)).await?;
            }
        }

        Ok(WrittenBlob { size: ByteSize::new(size), sniffed: sniffer.finish() })
    }

    /// Cancels the upload and removes what was stored.
    pub async fn discard(self) -> Result<(), BlobError> {
        let Some(upload) = self.upload else {
            return Ok(());
        };

        Ok(upload.abort().await?)
    }
}

pub struct WrittenBlob {
    pub size: ByteSize,
    pub sniffed: Sniffed,
}

/// State of a [`BlobStore::read_range`] stream.
struct RangeReader {
    store: Arc<dyn ObjectStore>,
    path: Path,
    layout: Layout,
    sealing: Sealing,

    /// Plain text bytes still to produce.
    range: Range<u64>,

    /// An empty encrypted file has no bytes to request, but its one sealed
    /// chunk is still opened to show that the object is intact.
    verify_empty: bool,

    source: Option<BoxStream<'static, object_store::Result<Bytes>>>,
    buffer: Vec<u8>,
    next_chunk: u64,
}

impl RangeReader {
    async fn next(mut self) -> Result<Option<(Bytes, Self)>, BlobError> {
        if self.range.is_empty() {
            if self.verify_empty {
                verify_sealed_empty(Arc::clone(&self.store), self.path.clone(), self.sealing.clone()).await?;
            }
            return Ok(None);
        }

        if self.source.is_none() {
            self.start().await?;
        }

        let index = self.next_chunk;
        let stored_len = self.layout.stored_chunk_len(index) as usize;
        while self.buffer.len() < stored_len {
            let source = self.source.as_mut().expect("start opened the source");
            let Some(bytes) = source.next().await else {
                return Err(BlobError::Truncated { path: self.path.to_string() });
            };
            self.buffer.extend_from_slice(&bytes?);
        }

        let rest = self.buffer.split_off(stored_len);
        let mut chunk = std::mem::replace(&mut self.buffer, rest);
        if let Sealing::Encrypted(cipher) = &self.sealing {
            cipher.open_chunk(index, self.layout.is_last_chunk(index), &mut chunk)?;
        }
        self.next_chunk += 1;

        let chunk_start = index * CHUNK_BYTES;
        let from = (self.range.start - chunk_start) as usize;
        let to = (self.range.end.min(chunk_start + chunk.len() as u64) - chunk_start) as usize;
        let piece = Bytes::copy_from_slice(&chunk[from..to]);
        self.range.start = chunk_start + to as u64;

        Ok(Some((piece, self)))
    }

    /// Requests the stored bytes of every chunk that `range` touches.
    async fn start(&mut self) -> Result<(), BlobError> {
        let first = self.range.start / CHUNK_BYTES;
        let last = (self.range.end - 1) / CHUNK_BYTES;
        let stored_start = self.layout.stored_chunk_start(first);
        let stored_end = self.layout.stored_chunk_start(last) + self.layout.stored_chunk_len(last);

        let options = GetOptions::new().with_range(Some(stored_start..stored_end));
        let result = self.store.get_opts(&self.path, options).await?;
        self.source = Some(result.into_stream());
        self.next_chunk = first;

        Ok(())
    }
}

/// Opens the one sealed chunk of an empty encrypted file.
async fn verify_sealed_empty(store: Arc<dyn ObjectStore>, path: Path, sealing: Sealing) -> Result<(), BlobError> {
    let mut chunk = store.get(&path).await?.bytes().await?.to_vec();
    if let Sealing::Encrypted(cipher) = &sealing {
        cipher.open_chunk(0, true, &mut chunk)?;
    }

    Ok(())
}
