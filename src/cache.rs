use std::collections::HashMap;
use std::error::Error as StdError;
use std::fmt;
#[cfg(feature = "disk-cache")]
use std::fs::File;
#[cfg(feature = "disk-cache")]
use std::io::{BufWriter, Write};
#[cfg(feature = "disk-cache")]
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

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

pub struct CacheMetadataItem {
    data: Option<Vec<u8>>, // Asset's blob; used for caching small files or if on-disk database isn't utilized
    media_type: Option<String>, // MIME-type, things like "text/plain", "image/png"...
    charset: Option<String>, // "UTF-8", "UTF-16"...
    final_url: Option<String>, // Where requesting the URL ended up (after redirects)
}

/// What gets cached, along with where it's cached (see Cache).
struct CacheData {
    #[cfg(feature = "disk-cache")]
    min_file_size: usize, // Only use database for assets larger than this size (in bytes), otherwise keep them in RAM
    metadata: HashMap<String, CacheMetadataItem>, // Dictionary of metadata (and occasionally data [mostly for very small files])
    #[cfg(feature = "disk-cache")]
    db: Option<Database>, // Pointer to database instance; None if not yet initialized or if failed to initialize
    #[cfg(feature = "disk-cache")]
    db_ok: Option<bool>, // None by default, Some(true) if was able to initialize database, Some (false) if an error occurred
    #[cfg(feature = "disk-cache")]
    db_file_path: Option<String>, // Filesystem path to file used for storing database
    exchanges: Vec<(Exchange, bool)>, // Network exchanges, along with whether their bodies are in the database
    policies: HashMap<String, String>, // Content-Security-Policy headers documents have been received with (see csp.rs)
}

#[cfg(feature = "disk-cache")]
const FILE_WRITE_BUF_LEN: usize = 1024 * 100; // On-disk cache file write buffer size (in bytes)
#[cfg(feature = "disk-cache")]
const TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("_");
#[cfg(feature = "disk-cache")]
const EXCHANGES_TABLE: TableDefinition<u64, &[u8]> = TableDefinition::new("exchanges");

impl CacheData {
    #[cfg(feature = "disk-cache")]
    fn new(min_file_size: usize, db_file_path: Option<String>) -> CacheData {
        let mut cache = CacheData {
            min_file_size,
            metadata: HashMap::new(),
            db: None,
            db_ok: None,
            db_file_path: db_file_path.clone(),
            exchanges: vec![],
            policies: HashMap::new(),
        };

        if let Some(db_file_path) = &db_file_path {
            // Attempt to initialize on-disk database
            match Database::create(Path::new(db_file_path)) {
                Ok(db) => {
                    cache.db = Some(db);
                    cache.db_ok = Some(true);
                    cache
                }
                Err(..) => {
                    cache.db_ok = Some(false);
                    cache
                }
            }
        } else {
            cache.db_ok = Some(false);
            cache
        }
    }

    #[cfg(not(feature = "disk-cache"))]
    fn new(_min_file_size: usize, _db_file_path: Option<String>) -> CacheData {
        CacheData {
            metadata: HashMap::new(),
            exchanges: vec![],
            policies: HashMap::new(),
        }
    }

    fn set(
        &mut self,
        key: &str,
        data: &Vec<u8>,
        media_type: String,
        charset: String,
        final_url: Option<String>,
    ) {
        #[cfg(feature = "disk-cache")]
        let cache_metadata_item = {
            let mut item: CacheMetadataItem = CacheMetadataItem {
                data: if self.db_ok.is_some() && self.db_ok.unwrap() {
                    None
                } else {
                    Some(data.to_owned().to_vec())
                },
                media_type: Some(media_type.to_owned()),
                charset: Some(charset),
                final_url,
            };

            if (self.db_ok.is_none() || !self.db_ok.unwrap()) || data.len() <= self.min_file_size {
                item.data = Some(data.to_owned().to_vec());
            } else {
                match self.db.as_ref().unwrap().begin_write() {
                    Ok(mut write_txn) => {
                        {
                            let _ = write_txn.set_durability(redb::Durability::None);
                            let mut table = write_txn.open_table(TABLE).unwrap();
                            table.insert(key, &*data.to_owned()).unwrap();
                        }
                        write_txn.commit().unwrap();
                    }
                    Err(..) => {
                        // Fall back to caching everything in memory
                        item.data = Some(data.to_owned().to_vec());
                    }
                }
            }
            item
        };

        #[cfg(not(feature = "disk-cache"))]
        let cache_metadata_item = CacheMetadataItem {
            data: Some(data.to_owned()),
            media_type: Some(media_type),
            charset: Some(charset),
            final_url,
        };

        self.metadata
            .insert((*key).to_string(), cache_metadata_item);
    }

    #[cfg(feature = "disk-cache")]
    fn read_from_db(&self, key: &str) -> Result<Option<Vec<u8>>, redb::Error> {
        let read_txn = self.db.as_ref().unwrap().begin_read()?;
        let table = read_txn.open_table(TABLE)?;
        let data = table.get(key)?;
        Ok(data.map(|bytes| bytes.value().to_vec()))
    }

    fn get(&self, key: &str) -> Result<(Vec<u8>, String, String, Option<String>), CacheError> {
        if let Some(metadata_item) = self.metadata.get(key) {
            if let Some(data) = &metadata_item.data {
                return Ok((
                    data.to_vec(),
                    metadata_item.media_type.as_ref().expect("").to_string(),
                    metadata_item.charset.as_ref().expect("").to_string(),
                    metadata_item.final_url.clone(),
                ));
            }
            #[cfg(feature = "disk-cache")]
            if self.db_ok == Some(true) {
                let bytes = self
                    .read_from_db(key)
                    .map_err(|error| CacheError::Storage(error.to_string()))?
                    .ok_or(CacheError::NotFound)?;

                return Ok((
                    bytes,
                    metadata_item.media_type.as_ref().expect("").to_string(),
                    metadata_item.charset.as_ref().expect("").to_string(),
                    metadata_item.final_url.clone(),
                ));
            }
        }

        Err(CacheError::NotFound)
    }

    /// Keeps a record of a network exchange, bodies that are large enough go into the database.
    fn add_exchange(&mut self, exchange: Exchange) {
        #[cfg(feature = "disk-cache")]
        {
            let mut exchange = exchange;
            let index = self.exchanges.len() as u64;
            let mut is_on_disk = false;

            if self.db_ok == Some(true)
                && exchange.body.len() > self.min_file_size
                && let Ok(mut write_txn) = self.db.as_ref().unwrap().begin_write()
            {
                let _ = write_txn.set_durability(redb::Durability::None);
                let stored = write_txn
                    .open_table(EXCHANGES_TABLE)
                    .and_then(|mut table| {
                        table.insert(index, exchange.body.as_slice())?;
                        Ok(())
                    })
                    .is_ok();
                if stored && write_txn.commit().is_ok() {
                    exchange.body = vec![];
                    is_on_disk = true;
                }
            }

            self.exchanges.push((exchange, is_on_disk));
        }
        #[cfg(not(feature = "disk-cache"))]
        {
            self.exchanges.push((exchange, false));
        }
    }

    fn exchange_count(&self) -> usize {
        self.exchanges.len()
    }

    /// Provides a recorded exchange, with its body.
    fn exchange(&self, index: usize) -> Option<Exchange> {
        let (exchange, _is_on_disk) = self.exchanges.get(index)?;
        #[cfg(feature = "disk-cache")]
        let mut exchange = exchange.clone();
        #[cfg(not(feature = "disk-cache"))]
        let exchange = exchange.clone();

        #[cfg(feature = "disk-cache")]
        if *_is_on_disk {
            let read_txn = self.db.as_ref()?.begin_read().ok()?;
            let table = read_txn.open_table(EXCHANGES_TABLE).ok()?;
            exchange.body = table.get(index as u64).ok()??.value().to_vec();
        }

        Some(exchange)
    }

    /// Forgets recorded exchanges, those that come after start over from the first index.
    fn clear_exchanges(&mut self) {
        self.exchanges.clear();
    }

    /// Whether anything has been recorded for given URL.
    fn has_exchange(&self, url: &str) -> bool {
        self.exchanges
            .iter()
            .any(|(exchange, _)| exchange.url == url)
    }

    fn contains_key(&self, key: &str) -> bool {
        self.metadata.contains_key(key)
    }

    #[cfg(feature = "disk-cache")]
    fn destroy_database_file(&mut self) {
        if self.db_ok.is_none() || !self.db_ok.unwrap() {
            return;
        }

        // Destroy database instance (prevents writes into file)
        self.db = None;
        self.db_ok = Some(false);

        // Wipe database file
        if let Some(db_file_path) = self.db_file_path.to_owned() {
            // Overwrite file with zeroes
            if let Ok(temp_file) = File::options()
                .read(true)
                .write(true)
                .open(db_file_path.clone())
            {
                let mut buffer = [0; FILE_WRITE_BUF_LEN];
                let mut remaining_size: usize = temp_file.metadata().unwrap().len() as usize;
                let mut writer = BufWriter::new(temp_file);

                while remaining_size > 0 {
                    let bytes_to_write: usize = if remaining_size < FILE_WRITE_BUF_LEN {
                        remaining_size
                    } else {
                        FILE_WRITE_BUF_LEN
                    };
                    let buffer = &mut buffer[..bytes_to_write];
                    // All of it has to get overwritten, nothing of what's been saved is to remain
                    if writer.write_all(buffer).is_err() {
                        break;
                    }

                    remaining_size -= bytes_to_write;
                }
                let _ = writer.flush();
            }
        }
    }

    #[cfg(not(feature = "disk-cache"))]
    fn destroy_database_file(&mut self) {}
}

/// Assets and exchanges, kept in memory or in a database on disk (for the large ones).
/// Clones share what's in it: what one session has obtained, others don't have to obtain again.
#[derive(Clone)]
pub struct Cache {
    data: Arc<Mutex<CacheData>>,
}

impl Cache {
    pub fn new(min_file_size: usize, db_file_path: Option<String>) -> Cache {
        Cache {
            data: Arc::new(Mutex::new(CacheData::new(min_file_size, db_file_path))),
        }
    }

    fn data(&self) -> MutexGuard<'_, CacheData> {
        // Nothing in there is left half-done by a panic, it's fine to keep using it
        self.data.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub fn set(&mut self, key: &str, data: &Vec<u8>, media_type: String, charset: String) {
        self.set_with_final_url(key, data, media_type, charset, None)
    }

    /// Same as set(), remembering where requesting the given URL ended up (after redirects).
    pub fn set_with_final_url(
        &mut self,
        key: &str,
        data: &Vec<u8>,
        media_type: String,
        charset: String,
        final_url: Option<String>,
    ) {
        self.data().set(key, data, media_type, charset, final_url)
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
        self.data().get(key)
    }

    /// Keeps a record of a network exchange, bodies that are large enough go into the database.
    /// Keeps what Content-Security-Policy headers say for what's been cached under given key.
    pub fn set_policy(&mut self, key: &str, policy: Option<String>) {
        if let Some(policy) = policy {
            self.data().policies.insert(key.to_string(), policy);
        }
    }

    /// What Content-Security-Policy headers said for what's been cached under given key.
    pub fn policy(&self, key: &str) -> Option<String> {
        self.data().policies.get(key).cloned()
    }

    pub fn add_exchange(&mut self, exchange: Exchange) {
        self.data().add_exchange(exchange)
    }

    pub fn exchange_count(&self) -> usize {
        self.data().exchange_count()
    }

    /// Provides a recorded exchange, with its body.
    pub fn exchange(&self, index: usize) -> Option<Exchange> {
        self.data().exchange(index)
    }

    /// Forgets recorded exchanges, those that come after start over from the first index.
    pub fn clear_exchanges(&mut self) {
        self.data().clear_exchanges()
    }

    /// Whether anything has been recorded for given URL.
    pub fn has_exchange(&self, url: &str) -> bool {
        self.data().has_exchange(url)
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.data().contains_key(key)
    }

    pub fn destroy_database_file(&mut self) {
        self.data().destroy_database_file()
    }
}
