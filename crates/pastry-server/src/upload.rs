use std::sync::Arc;

use axum::extract::Multipart;
use axum::extract::multipart::Field;
use jiff::Timestamp;
use pastry_core::LinkPreview;
use pastry_core::MAX_FILES;
use pastry_core::PasteId;
use pastry_core::Visibility;
use pastry_core::field;

use crate::blobs::BlobWriter;
use crate::blobs::WrittenBlob;
use crate::error::StoreError;
use crate::error::UploadError;
use crate::highlight::Highlighter;
use crate::paste::Directory;
use crate::paste::FileName;
use crate::paste::FileRecord;
use crate::paste::Language;
use crate::paste::Manifest;
use crate::paste::ObjectName;
use crate::paste::Title;
use crate::store::Draft;
use crate::store::Store;

struct ReceivedFile {
    name: Option<FileName>,
    directory: Option<Directory>,
    from_text_field: bool,
    object: ObjectName,
    blob: WrittenBlob,
}

/// Name and directory of the text field's file, from the name field.
#[derive(Default)]
struct TextPath {
    name: Option<FileName>,
    directory: Option<Directory>,
}

/// Reads an upload form, storing each file as it arrives, and records the
/// paste. Objects already stored are deleted when the upload fails. The
/// caller has already checked that the request may upload.
pub async fn receive(multipart: Multipart, store: Arc<Store>, highlighter: Arc<Highlighter>) -> Result<PasteId, UploadError> {
    let mut stored = Vec::new();
    let result = receive_files(multipart, &store, highlighter, &mut stored).await;

    if result.is_err() {
        for object in &stored {
            if let Err(error) = store.blobs().delete(object).await {
                tracing::warn!(%error, "could not delete a file of a failed upload");
            }
        }
    }

    result
}

async fn receive_files(
    mut multipart: Multipart,
    store: &Store,
    highlighter: Arc<Highlighter>,
    stored: &mut Vec<ObjectName>,
) -> Result<PasteId, UploadError> {
    let mut visibility = Visibility::Private;
    let mut draft: Option<Draft> = None;
    let mut title = None;
    let mut preview = LinkPreview::default();
    let mut language = None;
    let mut text_path = TextPath::default();
    let mut files: Vec<ReceivedFile> = Vec::new();

    while let Some(mut part) = multipart.next_field().await? {
        let Some(part_name) = part.name().map(str::to_owned) else {
            // Parts without a name carry nothing this form defines.
            continue;
        };

        match part_name.as_str() {
            field::FILE | field::TEXT => {
                if files.len() == MAX_FILES {
                    return Err(UploadError::TooManyFiles { limit: MAX_FILES });
                }

                let from_text_field = part_name == field::TEXT;
                let path = if from_text_field { None } else { part.file_name() };
                let name = path.and_then(FileName::parse);
                let directory = path.and_then(Directory::parse);

                // The visibility is settled by the first file, which decides
                // whether the files are encrypted.
                let draft = match &mut draft {
                    Some(draft) => draft,
                    None => draft.insert(Draft::new(visibility)?),
                };
                let object = ObjectName::generate().map_err(StoreError::Random)?;
                let mut writer = store.blobs().writer(&object, draft.sealing(files.len()));

                if let Err(error) = copy_part(&mut part, &mut writer).await {
                    discard(writer).await;
                    return Err(error);
                }

                // A browser sends an empty, unnamed part for an empty file
                // input or text area.
                if writer.size().bytes() == 0 && name.is_none() {
                    discard(writer).await;
                    continue;
                }

                let blob = writer.finish().await?;
                stored.push(object.clone());
                files.push(ReceivedFile { name, directory, from_text_field, object, blob });
            }
            field::VISIBILITY => {
                if draft.is_some() {
                    return Err(UploadError::FieldOrder { field: field::VISIBILITY });
                }
                visibility = small_text(part, field::VISIBILITY).await?.trim().parse()?;
            }
            field::TITLE => title = Title::parse(&small_text(part, field::TITLE).await?),
            field::PREVIEW => preview = small_text(part, field::PREVIEW).await?.trim().parse()?,
            field::NAME => {
                let path = small_text(part, field::NAME).await?;
                text_path = TextPath { name: FileName::parse(&path), directory: Directory::parse(&path) };
            }
            field::LANGUAGE => {
                let token = small_text(part, field::LANGUAGE).await?;
                if !token.trim().is_empty() {
                    let resolved = highlighter.resolve(&token).ok_or(UploadError::UnknownLanguage { token })?;
                    language = Some(resolved);
                }
            }
            _ => {
                // Unknown fields are skipped so that newer clients work with
                // older servers.
            }
        }
    }

    let Some(draft) = draft.filter(|_| !files.is_empty()) else {
        return Err(UploadError::Empty);
    };

    let manifest = tokio::task::spawn_blocking(move || {
        let files = files.into_iter().map(|file| describe(&highlighter, file, &text_path, language.as_ref())).collect();
        Manifest { title, preview, files }
    })
    .await?;

    Ok(store.insert(draft, Timestamp::now(), &manifest).await?)
}

async fn copy_part(part: &mut Field<'_>, writer: &mut BlobWriter) -> Result<(), UploadError> {
    while let Some(chunk) = part.chunk().await? {
        writer.write(&chunk).await?;
    }

    Ok(())
}

async fn discard(writer: BlobWriter) {
    if let Err(error) = writer.discard().await {
        tracing::warn!(%error, "could not cancel an upload to object storage");
    }
}

fn describe(highlighter: &Highlighter, file: ReceivedFile, text_path: &TextPath, language: Option<&Language>) -> FileRecord {
    let (name, directory) = if file.from_text_field { (text_path.name.clone(), text_path.directory.clone()) } else { (file.name, file.directory) };
    let sniffed = &file.blob.sniffed;
    let media_type = sniffed.media_type(name.as_ref());

    let language = match sniffed.text_head() {
        Some(head) => language.cloned().or_else(|| highlighter.detect(name.as_ref(), head)),
        None => None,
    };

    FileRecord { directory, name, media_type, size: file.blob.size, object: file.object, language }
}

/// Reads a short text field without holding more than a few kilobytes.
async fn small_text(mut part: Field<'_>, field: &'static str) -> Result<String, UploadError> {
    const LIMIT: usize = 4096;

    let mut bytes = Vec::new();
    while let Some(chunk) = part.chunk().await? {
        if bytes.len() + chunk.len() > LIMIT {
            return Err(UploadError::FieldTooLong { field, limit: LIMIT });
        }
        bytes.extend_from_slice(&chunk);
    }

    String::from_utf8(bytes).map_err(|_| UploadError::FieldEncoding { field })
}
