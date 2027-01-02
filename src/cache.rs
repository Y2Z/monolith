use std::collections::HashMap;
use std::error::Error as StdError;
use std::fmt;
#[cfg(feature = "disk-cache")]
use std::fs::File;
#[cfg(feature = "disk-cache")]
use std::io::Write;
#[cfg(feature = "disk-cache")]
use std::path::Path;
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use chrono::{DateTime, Utc};
#[cfg(feature = "disk-cache")]
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};

/// Error returned when reading an entry from [`Cache`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CacheError {
    NotFound,
    Storage(String),
}

impl fmt::Display for CacheError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CacheError::NotFound => write!(f, "cache entry not found"),
            CacheError::Storage(msg) => write!(f, "cache storage error: {}", msg),
        }
    }
}

impl StdError for CacheError {}

/// Everything there is to know about getting a resource, the way it happened: what got asked for,
/// and what came back. Archives get made out of these.
#[derive(Clone, Debug, Default)]
pub struct Exchange {
    /// What came back, with transfer and content encodings already undone
    pub body: Vec<u8>,
    /// For what wasn't received over HTTP (see status); responses have it among their headers
    pub content_type: String,
    pub date: DateTime<Utc>,
    /// "HTTP/1.1", "HTTP/2"...
    pub http_version: String,
    pub method: String,
    pub request_headers: Vec<(String, String)>,
    pub response_headers: Vec<(String, String)>,
    /// None for what wasn't received over HTTP, such as local files, and assets of archives
    pub status: Option<u16>,
    pub status_text: String,
    pub url: String,
}

struct CacheMetadataItem {
    /// Asset's bytes when kept in RAM (small assets, or when no on-disk database is used)
    data: Option<Vec<u8>>,
    /// MIME type, such as "text/plain" or "image/png"
    media_type: String,
    /// Character encoding, such as "UTF-8" or "Shift_JIS"
    charset: String,
    /// Where requesting the URL ended up (after redirects)
    final_url: Option<String>,
}

/// What gets cached, along with where it's cached (see [`Cache`]).
struct CacheData {
    /// Only use the on-disk database for assets larger than this size (in bytes)
    #[cfg(feature = "disk-cache")]
    min_file_size: usize,
    metadata: HashMap<String, CacheMetadataItem>,
    /// Open on-disk database, or `None` when caching purely in memory
    #[cfg(feature = "disk-cache")]
    db: Option<Database>,
    #[cfg(feature = "disk-cache")]
    db_file_path: Option<String>,
    /// Content-Security-Policy headers documents have been received with (see csp.rs)
    policies: HashMap<String, String>,
}

#[cfg(feature = "disk-cache")]
const FILE_WRITE_BUF_LEN: usize = 1024 * 64;
#[cfg(feature = "disk-cache")]
static ZERO_BUF: [u8; FILE_WRITE_BUF_LEN] = [0; FILE_WRITE_BUF_LEN];
#[cfg(feature = "disk-cache")]
const TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("_");

#[cfg(feature = "disk-cache")]
fn write_to_db(db: &Database, key: &str, data: &[u8]) -> Result<(), redb::Error> {
    let mut write_txn = db.begin_write()?;
    let _ = write_txn.set_durability(redb::Durability::None);
    {
        let mut table = write_txn.open_table(TABLE)?;
        table.insert(key, data)?;
    }
    write_txn.commit()?;
    Ok(())
}

#[cfg(feature = "disk-cache")]
fn read_from_db(db: &Database, key: &str) -> Result<Option<Vec<u8>>, redb::Error> {
    let read_txn = db.begin_read()?;
    let table = read_txn.open_table(TABLE)?;
    let data = table.get(key)?;
    Ok(data.map(|bytes| bytes.value().to_vec()))
}

impl CacheData {
    #[cfg(feature = "disk-cache")]
    fn new(min_file_size: usize, db_file_path: Option<String>) -> CacheData {
        let db = db_file_path
            .as_deref()
            .and_then(|path| Database::create(Path::new(path)).ok());

        CacheData {
            min_file_size,
            metadata: HashMap::new(),
            db,
            db_file_path,
            policies: HashMap::new(),
        }
    }

    #[cfg(not(feature = "disk-cache"))]
    fn new(_min_file_size: usize, _db_file_path: Option<String>) -> CacheData {
        CacheData {
            metadata: HashMap::new(),
            policies: HashMap::new(),
        }
    }

    fn set(
        &mut self,
        key: &str,
        data: &[u8],
        media_type: String,
        charset: String,
        final_url: Option<String>,
    ) {
        // Large assets go into the on-disk database; any write failure falls back to RAM
        #[cfg(feature = "disk-cache")]
        let stored_data = match &self.db {
            Some(db) if data.len() > self.min_file_size && write_to_db(db, key, data).is_ok() => {
                None
            }
            _ => Some(data.to_vec()),
        };
        #[cfg(not(feature = "disk-cache"))]
        let stored_data = Some(data.to_vec());

        self.metadata.insert(
            key.to_string(),
            CacheMetadataItem {
                data: stored_data,
                media_type,
                charset,
                final_url,
            },
        );
    }

    fn get(&self, key: &str) -> Result<(Vec<u8>, String, String, Option<String>), CacheError> {
        let Some(item) = self.metadata.get(key) else {
            return Err(CacheError::NotFound);
        };

        if let Some(data) = &item.data {
            return Ok((
                data.clone(),
                item.media_type.clone(),
                item.charset.clone(),
                item.final_url.clone(),
            ));
        }

        #[cfg(feature = "disk-cache")]
        if let Some(db) = &self.db {
            let bytes = read_from_db(db, key)
                .map_err(|error| CacheError::Storage(error.to_string()))?
                .ok_or(CacheError::NotFound)?;

            return Ok((
                bytes,
                item.media_type.clone(),
                item.charset.clone(),
                item.final_url.clone(),
            ));
        }

        Err(CacheError::NotFound)
    }

    fn contains_key(&self, key: &str) -> bool {
        self.metadata.contains_key(key)
    }

    #[cfg(feature = "disk-cache")]
    fn destroy_database_file(&mut self) {
        // Close database instance first so no handle remains open when overwriting/unlinking
        let had_db = self.db.take().is_some();
        self.metadata.clear();
        self.policies.clear();

        if !had_db {
            return;
        }

        // Overwrite the database file with zeroes so cached assets don't linger on disk
        let Some(db_file_path) = self.db_file_path.as_deref() else {
            return;
        };
        let Ok(mut file) = File::options().write(true).open(db_file_path) else {
            return;
        };
        let Ok(metadata) = file.metadata() else {
            return;
        };

        let mut remaining: u64 = metadata.len();
        while remaining > 0 {
            let chunk = remaining.min(ZERO_BUF.len() as u64) as usize;
            if file.write_all(&ZERO_BUF[..chunk]).is_err() {
                break;
            }
            remaining -= chunk as u64;
        }
        let _ = file.flush();
    }

    #[cfg(not(feature = "disk-cache"))]
    fn destroy_database_file(&mut self) {
        self.metadata.clear();
        self.policies.clear();
    }
}

/// Assets kept in memory or in a database on disk (for the large ones).
/// Clones share what's in it: what one session has obtained, others don't have to obtain again.
#[derive(Clone)]
pub struct Cache {
    data: Arc<RwLock<CacheData>>,
}

impl Cache {
    pub fn new(min_file_size: usize, db_file_path: Option<String>) -> Cache {
        Cache {
            data: Arc::new(RwLock::new(CacheData::new(min_file_size, db_file_path))),
        }
    }

    fn read(&self) -> RwLockReadGuard<'_, CacheData> {
        // Nothing in there is left half-done by a panic, it's fine to keep using it
        self.data.read().unwrap_or_else(|error| error.into_inner())
    }

    fn write(&self) -> RwLockWriteGuard<'_, CacheData> {
        self.data.write().unwrap_or_else(|error| error.into_inner())
    }

    pub fn set(&mut self, key: &str, data: &[u8], media_type: String, charset: String) {
        self.set_with_final_url(key, data, media_type, charset, None)
    }

    /// Same as set(), remembering where requesting the given URL ended up (after redirects).
    pub fn set_with_final_url(
        &mut self,
        key: &str,
        data: &[u8],
        media_type: String,
        charset: String,
        final_url: Option<String>,
    ) {
        self.write().set(key, data, media_type, charset, final_url)
    }

    pub fn get(&self, key: &str) -> Result<(Vec<u8>, String, String), CacheError> {
        self.get_with_final_url(key)
            .map(|(data, media_type, charset, _)| (data, media_type, charset))
    }

    /// Same as get(), providing where requesting the given URL ended up (if it was recorded).
    pub fn get_with_final_url(
        &self,
        key: &str,
    ) -> Result<(Vec<u8>, String, String, Option<String>), CacheError> {
        self.read().get(key)
    }

    /// Keeps what Content-Security-Policy headers say for what's been cached under given key.
    pub fn set_policy(&mut self, key: &str, policy: Option<String>) {
        let mut data = self.write();
        match policy {
            Some(policy) => {
                data.policies.insert(key.to_string(), policy);
            }
            None => {
                data.policies.remove(key);
            }
        }
    }

    /// What Content-Security-Policy headers said for what's been cached under given key.
    pub fn policy(&self, key: &str) -> Option<String> {
        self.read().policies.get(key).cloned()
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.read().contains_key(key)
    }

    pub fn destroy_database_file(&mut self) {
        self.write().destroy_database_file()
    }
}
