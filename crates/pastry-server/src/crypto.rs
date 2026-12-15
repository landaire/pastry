//! Encryption of private pastes.
//!
//! The paste's URL carries a random secret. The server derives a lookup key,
//! a manifest key, and one key per file from it with HKDF-SHA256, and stores
//! none of them. Files are cut into chunks that are sealed separately with
//! AES-256-GCM, so any byte range can be read without the rest of the file.
//! A chunk's nonce is its index plus a flag marking the final chunk, which
//! prevents truncating a file or reordering its chunks.

use aes_gcm::Aes256Gcm;
use aes_gcm::Key;
use aes_gcm::KeyInit;
use aes_gcm::Nonce;
use aes_gcm::aead::AeadInOut;
use hkdf::Hkdf;
use pastry_core::PasteSecret;
use sha2::Digest;
use sha2::Sha256;

use crate::error::CryptoError;

/// Bytes of plain text per chunk.
pub const CHUNK_BYTES: u64 = 64 * 1024;

/// Bytes an authentication tag adds to each sealed chunk.
const TAG_BYTES: u64 = 16;

/// Database key of a private paste: a hash of its secret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LookupKey([u8; 32]);

impl LookupKey {
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// Keys derived from a paste secret.
pub struct PasteKeys {
    lookup: LookupKey,
    derivation: Hkdf<Sha256>,
}

impl PasteKeys {
    pub fn derive(secret: &PasteSecret) -> Self {
        let lookup = Sha256::new().chain_update(b"pastry lookup v1").chain_update(secret.bytes()).finalize();

        Self { lookup: LookupKey(lookup.into()), derivation: Hkdf::new(None, &secret.bytes()) }
    }

    pub fn lookup(&self) -> LookupKey {
        self.lookup
    }

    /// Encrypts the paste's manifest. Its key seals nothing else, so a fixed
    /// nonce is safe.
    pub fn seal_manifest(&self, manifest: &[u8]) -> Vec<u8> {
        let cipher = self.cipher(b"pastry manifest v1");
        let mut buffer = manifest.to_vec();
        cipher.seal(&[0; 12], &mut buffer);

        buffer
    }

    pub fn open_manifest(&self, sealed: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let cipher = self.cipher(b"pastry manifest v1");
        let mut buffer = sealed.to_vec();
        cipher.open(&[0; 12], &mut buffer)?;

        Ok(buffer)
    }

    pub fn file(&self, index: usize) -> FileCipher {
        let mut info = b"pastry file v1 ".to_vec();
        info.extend_from_slice(&(index as u64).to_be_bytes());

        FileCipher(self.cipher(&info))
    }

    fn cipher(&self, info: &[u8]) -> Cipher {
        let mut key = [0u8; 32];
        // 32 bytes is far below HKDF-SHA256's output limit.
        self.derivation.expand(info, &mut key).expect("32 bytes is a valid HKDF output length");

        Cipher(Aes256Gcm::new(&Key::<Aes256Gcm>::from(key)))
    }
}

#[derive(Clone)]
struct Cipher(Aes256Gcm);

impl Cipher {
    fn seal(&self, nonce: &[u8; 12], buffer: &mut Vec<u8>) {
        // Sealing into a growable buffer cannot fail.
        self.0.encrypt_in_place(&Nonce::from(*nonce), b"", buffer).expect("a Vec can hold the tag");
    }

    fn open(&self, nonce: &[u8; 12], buffer: &mut Vec<u8>) -> Result<(), CryptoError> {
        self.0.decrypt_in_place(&Nonce::from(*nonce), b"", buffer).map_err(|_| CryptoError::Authentication)
    }
}

/// Seals and opens the chunks of one file.
#[derive(Clone)]
pub struct FileCipher(Cipher);

impl FileCipher {
    pub fn seal_chunk(&self, index: u64, last: bool, buffer: &mut Vec<u8>) {
        self.0.seal(&chunk_nonce(index, last), buffer);
    }

    pub fn open_chunk(&self, index: u64, last: bool, buffer: &mut Vec<u8>) -> Result<(), CryptoError> {
        self.0.open(&chunk_nonce(index, last), buffer)
    }
}

/// How a file's bytes are kept in object storage.
#[derive(Clone)]
pub enum Sealing {
    Plain,
    Encrypted(FileCipher),
}

/// Positions of a file's chunks in its stored object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    plain_len: u64,
    encrypted: bool,
}

impl Layout {
    pub fn new(plain_len: u64, encrypted: bool) -> Self {
        Self { plain_len, encrypted }
    }

    pub fn plain_len(&self) -> u64 {
        self.plain_len
    }

    /// An empty encrypted file still has one chunk, whose tag shows it is complete.
    pub fn chunk_count(&self) -> u64 {
        let count = self.plain_len.div_ceil(CHUNK_BYTES);
        if self.encrypted { count.max(1) } else { count }
    }

    pub fn stored_chunk_start(&self, index: u64) -> u64 {
        let stride = if self.encrypted { CHUNK_BYTES + TAG_BYTES } else { CHUNK_BYTES };

        index * stride
    }

    pub fn stored_chunk_len(&self, index: u64) -> u64 {
        let plain = self.plain_len.saturating_sub(index * CHUNK_BYTES).min(CHUNK_BYTES);

        if self.encrypted { plain + TAG_BYTES } else { plain }
    }

    pub fn is_last_chunk(&self, index: u64) -> bool {
        index + 1 == self.chunk_count()
    }
}

/// Cuts a stream of plain text into stored chunks.
pub struct ChunkSealer {
    sealing: Sealing,
    buffer: Vec<u8>,
    next_index: u64,
}

impl ChunkSealer {
    pub fn new(sealing: Sealing) -> Self {
        Self { sealing, buffer: Vec::new(), next_index: 0 }
    }

    /// Passes the stored form of `data` to `output`. A chunk is sealed only
    /// once more data arrives, because the final chunk is sealed differently.
    pub fn push(&mut self, data: &[u8], output: &mut impl FnMut(&[u8])) {
        let Sealing::Encrypted(cipher) = &self.sealing else {
            output(data);
            return;
        };

        self.buffer.extend_from_slice(data);
        let chunk = CHUNK_BYTES as usize;
        while self.buffer.len() > chunk {
            let mut sealed = Vec::with_capacity(chunk + TAG_BYTES as usize);
            sealed.extend(self.buffer.drain(..chunk));
            cipher.seal_chunk(self.next_index, false, &mut sealed);
            output(&sealed);
            self.next_index += 1;
        }
    }

    pub fn finish(mut self, output: &mut impl FnMut(&[u8])) {
        let Sealing::Encrypted(cipher) = &self.sealing else {
            return;
        };

        cipher.seal_chunk(self.next_index, true, &mut self.buffer);
        output(&self.buffer);
    }
}

fn chunk_nonce(index: u64, last: bool) -> [u8; 12] {
    let mut nonce = [0u8; 12];
    nonce[..8].copy_from_slice(&index.to_be_bytes());
    nonce[11] = u8::from(last);

    nonce
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys() -> PasteKeys {
        PasteKeys::derive(&PasteSecret::from_bytes([42; PasteSecret::BYTES]))
    }

    fn seal(sealing: Sealing, data: &[u8], piece: usize) -> Vec<u8> {
        let mut stored = Vec::new();
        let mut sealer = ChunkSealer::new(sealing);
        for part in data.chunks(piece) {
            sealer.push(part, &mut |bytes| stored.extend_from_slice(bytes));
        }
        sealer.finish(&mut |bytes| stored.extend_from_slice(bytes));

        stored
    }

    fn open_all(cipher: &FileCipher, layout: Layout, stored: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let mut plain = Vec::new();
        for index in 0..layout.chunk_count() {
            let start = layout.stored_chunk_start(index) as usize;
            let mut chunk = stored[start..start + layout.stored_chunk_len(index) as usize].to_vec();
            cipher.open_chunk(index, layout.is_last_chunk(index), &mut chunk)?;
            plain.extend_from_slice(&chunk);
        }

        Ok(plain)
    }

    #[test]
    fn sealed_files_open_to_their_contents_at_chunk_boundaries() {
        let keys = keys();
        let chunk = CHUNK_BYTES as usize;

        for len in [0, 1, chunk - 1, chunk, chunk + 1, 3 * chunk, 3 * chunk + 5] {
            let data: Vec<u8> = (0..len).map(|value| value as u8).collect();
            let layout = Layout::new(len as u64, true);
            let stored = seal(Sealing::Encrypted(keys.file(0)), &data, 7000);

            let expected_len: u64 = (0..layout.chunk_count()).map(|index| layout.stored_chunk_len(index)).sum();
            assert_eq!(stored.len() as u64, expected_len, "stored length for {len}");
            assert_eq!(open_all(&keys.file(0), layout, &stored).unwrap(), data, "contents for {len}");
        }
    }

    #[test]
    fn plain_files_are_stored_unchanged() {
        let data = vec![9u8; 2 * CHUNK_BYTES as usize + 3];

        assert_eq!(seal(Sealing::Plain, &data, 1000), data);
    }

    #[test]
    fn tampering_and_truncation_are_detected() {
        let keys = keys();
        let len = 2 * CHUNK_BYTES as usize + 10;
        let data = vec![1u8; len];
        let layout = Layout::new(len as u64, true);
        let stored = seal(Sealing::Encrypted(keys.file(0)), &data, 4096);

        let mut flipped = stored.clone();
        flipped[5] ^= 1;
        assert!(open_all(&keys.file(0), layout, &flipped).is_err());

        // Dropping the final chunk leaves a chunk that was not sealed as final.
        let truncated_layout = Layout::new(2 * CHUNK_BYTES, true);
        let truncated = &stored[..truncated_layout.stored_chunk_start(2) as usize];
        assert!(open_all(&keys.file(0), truncated_layout, truncated).is_err());

        // Each file has its own key.
        assert!(open_all(&keys.file(1), layout, &stored).is_err());
    }

    #[test]
    fn manifests_open_only_with_their_secret() {
        let sealed = keys().seal_manifest(b"{\"title\":null}");
        let other = PasteKeys::derive(&PasteSecret::from_bytes([7; PasteSecret::BYTES]));

        assert_eq!(keys().open_manifest(&sealed).unwrap(), b"{\"title\":null}");
        assert!(other.open_manifest(&sealed).is_err());
        assert_ne!(keys().lookup(), other.lookup());
    }
}
