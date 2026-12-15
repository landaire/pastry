use std::sync::Arc;

use jiff::Timestamp;
use pastry_core::PasteId;
use pastry_core::PasteSecret;
use pastry_core::PublicId;
use pastry_core::Visibility;

use crate::blobs::BlobStore;
use crate::crypto::Layout;
use crate::crypto::PasteKeys;
use crate::crypto::Sealing;
use crate::db::Database;
use crate::db::StoredPaste;
use crate::error::StoreError;
use crate::paste::FileRecord;
use crate::paste::Manifest;
use crate::paste::PasteRecord;

/// Paste metadata in SQLite and file contents in an object store.
pub struct Store {
    database: Arc<Database>,
    blobs: BlobStore,
}

/// A paste whose files are being received. A private paste's secret exists
/// only here and in the URL returned to the uploader.
pub enum Draft {
    Public,
    Private { secret: PasteSecret, keys: PasteKeys },
}

impl Draft {
    pub fn new(visibility: Visibility) -> Result<Self, StoreError> {
        let draft = match visibility {
            Visibility::Public => Self::Public,
            Visibility::Private => {
                let secret = PasteSecret::generate()?;
                Self::Private { secret, keys: PasteKeys::derive(&secret) }
            }
        };

        Ok(draft)
    }

    pub fn sealing(&self, index: usize) -> Sealing {
        match self {
            Self::Public => Sealing::Plain,
            Self::Private { keys, .. } => Sealing::Encrypted(keys.file(index)),
        }
    }
}

/// A stored paste and, for a private paste, the keys its URL produced.
pub struct OpenedPaste {
    pub id: PasteId,
    pub record: PasteRecord,
    keys: Option<PasteKeys>,
}

impl OpenedPaste {
    pub fn sealing(&self, index: usize) -> Sealing {
        match &self.keys {
            None => Sealing::Plain,
            Some(keys) => Sealing::Encrypted(keys.file(index)),
        }
    }

    pub fn layout(&self, file: &FileRecord) -> Layout {
        Layout::new(file.size.bytes(), self.keys.is_some())
    }
}

impl Store {
    pub fn new(database: Database, blobs: BlobStore) -> Self {
        Self { database: Arc::new(database), blobs }
    }

    pub fn database(&self) -> &Arc<Database> {
        &self.database
    }

    pub fn blobs(&self) -> &BlobStore {
        &self.blobs
    }

    pub async fn insert(&self, draft: Draft, created: Timestamp, manifest: &Manifest) -> Result<PasteId, StoreError> {
        let json = serde_json::to_vec(manifest)?;
        let database = Arc::clone(&self.database);

        let id = tokio::task::spawn_blocking(move || match draft {
            Draft::Public => database.insert_public(created, &json).map(PasteId::Public),
            Draft::Private { secret, keys } => {
                database.insert_private(keys.lookup(), created, &keys.seal_manifest(&json))?;
                Ok(PasteId::Private(secret))
            }
        })
        .await??;

        Ok(id)
    }

    /// Finds a paste. A private paste is found, and its manifest opened, only
    /// with the secret from its URL.
    pub async fn open_paste(&self, id: PasteId) -> Result<Option<OpenedPaste>, StoreError> {
        let database = Arc::clone(&self.database);

        let opened = tokio::task::spawn_blocking(move || -> Result<Option<OpenedPaste>, StoreError> {
            let (stored, keys) = match id {
                PasteId::Public(public) => (database.public(public)?, None),
                PasteId::Private(secret) => {
                    let keys = PasteKeys::derive(&secret);
                    (database.private(keys.lookup())?, Some(keys))
                }
            };
            let Some(StoredPaste { created, manifest }) = stored else {
                return Ok(None);
            };

            let json = match &keys {
                Some(keys) => keys.open_manifest(&manifest)?,
                None => manifest,
            };
            let manifest = serde_json::from_slice(&json)?;

            Ok(Some(OpenedPaste { id, record: PasteRecord { created, manifest }, keys }))
        })
        .await??;

        Ok(opened)
    }

    /// The newest public pastes, newest first.
    pub async fn recent_public(&self, limit: usize) -> Result<Vec<(PublicId, PasteRecord)>, StoreError> {
        let database = Arc::clone(&self.database);

        let recent = tokio::task::spawn_blocking(move || -> Result<_, StoreError> {
            let mut pastes = Vec::new();
            for (id, StoredPaste { created, manifest }) in database.recent_public(limit)? {
                pastes.push((id, PasteRecord { created, manifest: serde_json::from_slice(&manifest)? }));
            }
            Ok(pastes)
        })
        .await??;

        Ok(recent)
    }
}
