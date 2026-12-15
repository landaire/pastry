use std::num::NonZeroU64;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use jiff::Timestamp;
use pastry_core::PublicId;
use rusqlite::Connection;
use rusqlite::OptionalExtension;
use rusqlite::params;

use crate::crypto::LookupKey;
use crate::devices::Device;
use crate::devices::DeviceId;
use crate::devices::DeviceName;
use crate::devices::DeviceTokenHash;
use crate::error::DatabaseError;

/// Paste metadata in SQLite. A public paste's manifest is JSON. A private
/// paste's manifest is sealed with a key only its URL can produce, and its
/// row is found by a hash of the URL's secret.
pub struct Database {
    connection: Mutex<Connection>,

    /// Count of writes since the process started, which tells the backup
    /// task whether a new snapshot is needed.
    writes: AtomicU64,
}

/// A row as stored. `manifest` is JSON for public pastes and sealed JSON for
/// private ones.
pub struct StoredPaste {
    pub created: Timestamp,
    pub manifest: Vec<u8>,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self, DatabaseError> {
        let connection = Connection::open(path)?;
        connection.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;

            -- AUTOINCREMENT keeps a deleted paste's number from being reused.
            CREATE TABLE IF NOT EXISTS public_pastes (
                number INTEGER PRIMARY KEY AUTOINCREMENT,
                created INTEGER NOT NULL,
                manifest BLOB NOT NULL
            );

            CREATE TABLE IF NOT EXISTS private_pastes (
                lookup BLOB PRIMARY KEY,
                created INTEGER NOT NULL,
                manifest BLOB NOT NULL
            ) WITHOUT ROWID;

            -- Devices allowed to upload, found by the hash of their token.
            CREATE TABLE IF NOT EXISTS devices (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                token_hash BLOB NOT NULL UNIQUE,
                created INTEGER NOT NULL,
                last_used INTEGER
            );
            ",
        )?;

        Ok(Self { connection: Mutex::new(connection), writes: AtomicU64::new(0) })
    }

    /// Fails unless `path` is a SQLite database that passes an integrity check.
    pub fn check(path: &Path) -> Result<(), DatabaseError> {
        let connection = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let result: String = connection.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
        if result != "ok" {
            return Err(DatabaseError::Integrity { result });
        }

        Ok(())
    }

    pub fn insert_public(&self, created: Timestamp, manifest: &[u8]) -> Result<PublicId, DatabaseError> {
        let connection = self.lock()?;
        connection.execute("INSERT INTO public_pastes (created, manifest) VALUES (?1, ?2)", params![created.as_second(), manifest])?;
        let number = connection.last_insert_rowid();
        self.writes.fetch_add(1, Ordering::Relaxed);

        let number = u64::try_from(number).ok().and_then(NonZeroU64::new).ok_or(DatabaseError::RowNumber { number })?;

        Ok(PublicId::new(number))
    }

    pub fn insert_private(&self, lookup: LookupKey, created: Timestamp, manifest: &[u8]) -> Result<(), DatabaseError> {
        let connection = self.lock()?;
        connection.execute(
            "INSERT INTO private_pastes (lookup, created, manifest) VALUES (?1, ?2, ?3)",
            params![lookup.as_bytes().as_slice(), created.as_second(), manifest],
        )?;
        self.writes.fetch_add(1, Ordering::Relaxed);

        Ok(())
    }

    pub fn public(&self, id: PublicId) -> Result<Option<StoredPaste>, DatabaseError> {
        // Row numbers are positive i64 values, so a larger number names no paste.
        let Ok(number) = i64::try_from(id.number().get()) else {
            return Ok(None);
        };

        let connection = self.lock()?;
        let row = connection
            .query_row("SELECT created, manifest FROM public_pastes WHERE number = ?1", params![number], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?))
            })
            .optional()?;

        row.map(|(created, manifest)| stored(created, manifest)).transpose()
    }

    pub fn private(&self, lookup: LookupKey) -> Result<Option<StoredPaste>, DatabaseError> {
        let connection = self.lock()?;
        let row = connection
            .query_row(
                "SELECT created, manifest FROM private_pastes WHERE lookup = ?1",
                params![lookup.as_bytes().as_slice()],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?)),
            )
            .optional()?;

        row.map(|(created, manifest)| stored(created, manifest)).transpose()
    }

    /// The newest public pastes, newest first.
    pub fn recent_public(&self, limit: usize) -> Result<Vec<(PublicId, StoredPaste)>, DatabaseError> {
        let connection = self.lock()?;
        let mut statement = connection.prepare("SELECT number, created, manifest FROM public_pastes ORDER BY number DESC LIMIT ?1")?;
        let rows = statement.query_map(params![limit as i64], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get::<_, Vec<u8>>(2)?))
        })?;

        let mut pastes = Vec::with_capacity(limit);
        for row in rows {
            let (number, created, manifest) = row?;
            let id = u64::try_from(number).ok().and_then(NonZeroU64::new).ok_or(DatabaseError::RowNumber { number })?;
            pastes.push((PublicId::new(id), stored(created, manifest)?));
        }

        Ok(pastes)
    }

    pub fn insert_device(&self, name: &DeviceName, token: DeviceTokenHash, created: Timestamp) -> Result<DeviceId, DatabaseError> {
        let connection = self.lock()?;
        connection.execute(
            "INSERT INTO devices (name, token_hash, created) VALUES (?1, ?2, ?3)",
            params![name.as_str(), token.as_bytes().as_slice(), created.as_second()],
        )?;
        let id = connection.last_insert_rowid();
        self.writes.fetch_add(1, Ordering::Relaxed);

        Ok(DeviceId::new(id))
    }

    /// The device whose token hashes to `token`, recording that it was used.
    pub fn use_device(&self, token: DeviceTokenHash, now: Timestamp) -> Result<Option<DeviceId>, DatabaseError> {
        let connection = self.lock()?;
        let id = connection
            .query_row("SELECT id FROM devices WHERE token_hash = ?1", params![token.as_bytes().as_slice()], |row| row.get::<_, i64>(0))
            .optional()?;
        let Some(id) = id else {
            return Ok(None);
        };

        connection.execute("UPDATE devices SET last_used = ?1 WHERE id = ?2", params![now.as_second(), id])?;
        self.writes.fetch_add(1, Ordering::Relaxed);

        Ok(Some(DeviceId::new(id)))
    }

    pub fn devices(&self) -> Result<Vec<Device>, DatabaseError> {
        let connection = self.lock()?;
        let mut statement = connection.prepare("SELECT id, name, created, last_used FROM devices ORDER BY id")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?, row.get::<_, Option<i64>>(3)?))
        })?;

        let mut devices = Vec::new();
        for row in rows {
            let (id, name, created, last_used) = row?;
            let timestamp = |seconds: i64| Timestamp::from_second(seconds).map_err(|_| DatabaseError::Timestamp { seconds });
            devices.push(Device {
                id: DeviceId::new(id),
                name: DeviceName::from_stored(name),
                created: timestamp(created)?,
                last_used: last_used.map(timestamp).transpose()?,
            });
        }

        Ok(devices)
    }

    /// Removes a device, so its token stops working. Returns whether it existed.
    pub fn delete_device(&self, id: DeviceId) -> Result<bool, DatabaseError> {
        let connection = self.lock()?;
        let deleted = connection.execute("DELETE FROM devices WHERE id = ?1", params![id.get()])?;
        self.writes.fetch_add(1, Ordering::Relaxed);

        Ok(deleted > 0)
    }

    pub fn write_count(&self) -> u64 {
        self.writes.load(Ordering::Relaxed)
    }

    /// Writes a consistent copy of the database to `path`, which must not exist.
    pub fn snapshot(&self, path: &Path) -> Result<(), DatabaseError> {
        let connection = self.lock()?;
        connection.execute("VACUUM INTO ?1", params![path.to_string_lossy()])?;

        Ok(())
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>, DatabaseError> {
        self.connection.lock().map_err(|_| DatabaseError::Poisoned)
    }
}

fn stored(created: i64, manifest: Vec<u8>) -> Result<StoredPaste, DatabaseError> {
    let created = Timestamp::from_second(created).map_err(|_| DatabaseError::Timestamp { seconds: created })?;

    Ok(StoredPaste { created, manifest })
}

#[cfg(test)]
mod tests {
    use pastry_core::PasteSecret;

    use super::*;
    use crate::crypto::PasteKeys;

    fn open() -> Database {
        Database::open(Path::new(":memory:")).unwrap()
    }

    #[test]
    fn numbers_public_pastes_in_order() {
        let database = open();

        let first = database.insert_public(Timestamp::UNIX_EPOCH, b"{}").unwrap();
        let second = database.insert_public(Timestamp::UNIX_EPOCH, b"{}").unwrap();
        let recent: Vec<String> = database.recent_public(10).unwrap().iter().map(|(id, _)| id.to_string()).collect();

        assert_eq!((first.to_string(), second.to_string()), ("P1".to_owned(), "P2".to_owned()));
        assert_eq!(recent, ["P2", "P1"]);
    }

    #[test]
    fn device_tokens_work_until_the_device_is_deleted() {
        let database = open();
        let name = DeviceName::parse("laptop").unwrap();
        let token = DeviceTokenHash::of("pd_token");
        let now = Timestamp::from_second(5000).unwrap();

        let id = database.insert_device(&name, token, Timestamp::UNIX_EPOCH).unwrap();

        assert_eq!(database.use_device(token, now).unwrap(), Some(id));
        assert_eq!(database.use_device(DeviceTokenHash::of("pd_other"), now).unwrap(), None);
        assert_eq!(database.devices().unwrap()[0].last_used, Some(now));
        assert!(database.delete_device(id).unwrap());
        assert_eq!(database.use_device(token, now).unwrap(), None);
    }

    #[test]
    fn private_pastes_are_found_only_by_their_lookup_key() {
        let database = open();
        let keys = PasteKeys::derive(&PasteSecret::from_bytes([1; PasteSecret::BYTES]));
        let other = PasteKeys::derive(&PasteSecret::from_bytes([2; PasteSecret::BYTES]));

        database.insert_private(keys.lookup(), Timestamp::UNIX_EPOCH, b"sealed").unwrap();

        assert_eq!(database.private(keys.lookup()).unwrap().unwrap().manifest, b"sealed");
        assert!(database.private(other.lookup()).unwrap().is_none());
        assert!(database.recent_public(10).unwrap().is_empty());
    }
}
