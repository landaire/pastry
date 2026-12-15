//! Copies of the SQLite database in object storage, so that losing the
//! server's disk loses at most the pastes since the last copy. Private
//! manifests in the copy are sealed like the files.

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;

use crate::blobs::BlobStore;
use crate::db::Database;
use crate::error::BackupError;
use crate::store::Store;

fn latest_path() -> object_store::path::Path {
    object_store::path::Path::from_iter(["backups", "latest.sqlite"])
}

/// One copy per day is kept besides the latest.
fn daily_path(now: Timestamp) -> object_store::path::Path {
    let day = now.strftime("%Y-%m-%d").to_string();

    object_store::path::Path::from_iter(["backups", "daily", &format!("{day}.sqlite")])
}

/// Downloads the latest copy when the database file does not exist.
/// Returns whether a copy was restored.
pub async fn restore_if_missing(database: &Path, blobs: &BlobStore) -> Result<bool, BackupError> {
    if tokio::fs::try_exists(database).await.map_err(|source| BackupError::File { path: database.to_owned(), source })? {
        return Ok(false);
    }

    let Some(bytes) = blobs.get_bytes(&latest_path()).await? else {
        return Ok(false);
    };

    // The copy is checked in a temporary file and only then moved into
    // place, so a failed restore leaves no database behind and the next
    // start tries again.
    let mut restoring = database.as_os_str().to_owned();
    restoring.push(".restoring");
    let restoring = PathBuf::from(restoring);
    let file_error = |source| BackupError::File { path: restoring.clone(), source };

    tokio::fs::write(&restoring, &bytes).await.map_err(file_error)?;
    let checked = restoring.clone();
    let check = tokio::task::spawn_blocking(move || Database::check(&checked)).await;
    if let Err(error) = check.map_err(BackupError::from).and_then(|result| result.map_err(BackupError::from)) {
        tokio::fs::remove_file(&restoring).await.map_err(file_error)?;
        return Err(error);
    }
    tokio::fs::rename(&restoring, database).await.map_err(file_error)?;

    Ok(true)
}

/// Every `interval`, uploads a snapshot if anything was written since the last one.
pub fn spawn(store: Arc<Store>, scratch: PathBuf, interval: Duration) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        let mut saved_writes = 0;
        loop {
            ticker.tick().await;

            let writes = store.database().write_count();
            if writes == saved_writes {
                continue;
            }

            match back_up(&store, &scratch).await {
                Ok(()) => {
                    saved_writes = writes;
                    tracing::info!("uploaded a database snapshot");
                }
                Err(error) => tracing::error!(%error, "could not upload a database snapshot"),
            }
        }
    })
}

async fn back_up(store: &Store, scratch: &Path) -> Result<(), BackupError> {
    let file_error = |source| BackupError::File { path: scratch.to_owned(), source };

    match tokio::fs::remove_file(scratch).await {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(file_error(error)),
        _ => {}
    }

    let database = Arc::clone(store.database());
    let target = scratch.to_owned();
    tokio::task::spawn_blocking(move || database.snapshot(&target)).await??;

    let bytes = tokio::fs::read(scratch).await.map_err(file_error)?;
    tokio::fs::remove_file(scratch).await.map_err(file_error)?;

    store.blobs().put_bytes(&daily_path(Timestamp::now()), bytes.clone()).await?;
    store.blobs().put_bytes(&latest_path(), bytes).await?;

    Ok(())
}
