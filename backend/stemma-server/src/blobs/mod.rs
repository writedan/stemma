/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The file store (3c, D12): photographs, scans and other files, kept
//! outside the database and named by the SHA-256 of their contents.
//!
//! The rule this module exists to keep: **the database never refers to a
//! file that isn't there.** Three things cooperate on it, all under the same
//! per-file lock ([`locks`]):
//!
//! * an upload stores the file before anyone can refer to it, and an
//!   upload of a file that is already stored only freshens its timestamp;
//! * a transaction that adds a reference checks the file exists while it
//!   holds the lock, and one that drops the last reference deletes the file
//!   after it commits, still holding the lock (`write::commit`);
//! * the hourly [`sweep`] deletes files nobody refers to, but only once
//!   they are a day old, so a file uploaded a moment ago survives until the
//!   record that will use it is saved.
//!
//! References are `(:BlobRef {hash})-[:USED_BY]->(obj)` and are kept by the
//! write path at commit (`write::blobs`). A plugin package is referenced the
//! same way by its `:PluginRelease` (4b). The sweep writes to the database
//! directly for one thing only: removing `BlobRef`s that no record uses any
//! more, which commits leave behind (see `write::blobs` for why). It does
//! that without holding any file's lock, and a reference added meanwhile
//! makes the removal fail rather than lose the reference.

pub mod fs;
pub mod locks;

use crate::write::Hash;
use anyhow::{Context, Result};
use axum::body::Bytes;
use futures::Stream;
use neo4rs::Graph;
use query_builder::neo4rs::execute;
use query_builder::query;
use query_builder::values::{PropertyValue, RowValue};
use serde::Serialize;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime};

pub use fs::FsStore;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type ByteStream = Pin<Box<dyn Stream<Item = std::io::Result<Bytes>> + Send>>;

/// How old an unreferenced file must be before the sweep removes it.
pub const ORPHAN_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// How often the sweep runs.
pub const SWEEP_EVERY: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, thiserror::Error)]
pub enum BlobError {
    #[error("There is no file {0}.")]
    NotFound(String),
    #[error("That part of the file doesn't exist.")]
    BadRange,
    #[error("\"{0}\" isn't a valid file reference.")]
    BadHash(String),
    #[error("The file couldn't be stored or read.")]
    Io(#[from] std::io::Error),
}

/// A stored file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Stored {
    pub hash: Hash,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub hash: Hash,
    pub size: u64,
    pub modified: SystemTime,
}

/// The bytes `start..start + len` of a file of `total` bytes.
pub struct Read {
    pub body: ByteStream,
    pub start: u64,
    pub len: u64,
    pub total: u64,
}

/// A byte range as asked for: `first..=last`, or from `first` to the end,
/// or (with `first` absent) the last `last` bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteRange {
    pub first: Option<u64>,
    pub last: Option<u64>,
}

impl ByteRange {
    /// The `(start, len)` this range covers in a file of `total` bytes.
    pub fn resolve(self, total: u64) -> Result<(u64, u64), BlobError> {
        let (start, end) = match (self.first, self.last) {
            (Some(f), Some(l)) if f <= l => (f, l.min(total.saturating_sub(1))),
            (Some(f), None) => (f, total.saturating_sub(1)),
            (None, Some(n)) if n > 0 => (total.saturating_sub(n), total.saturating_sub(1)),
            _ => return Err(BlobError::BadRange),
        };
        if total == 0 || start >= total {
            return Err(BlobError::BadRange);
        }
        Ok((start, end - start + 1))
    }

    /// Reads a `Range` header. Only one range is honoured; a header asking
    /// for several, or one that can't be read, is ignored and the whole
    /// file is sent, as HTTP allows.
    pub fn parse_header(h: &str) -> Option<ByteRange> {
        let spec = h.trim().strip_prefix("bytes=")?;
        if spec.contains(',') {
            return None;
        }
        let (a, b) = spec.split_once('-')?;
        let num = |s: &str| if s.trim().is_empty() { Ok(None) } else { s.trim().parse::<u64>().map(Some) };
        let (first, last) = (num(a).ok()?, num(b).ok()?);
        if first.is_none() && last.is_none() {
            return None;
        }
        Some(ByteRange { first, last })
    }
}

/// Where files are kept. The server has one, [`store`]; the filesystem
/// implementation is [`FsStore`].
pub trait BlobStore: Send + Sync {
    /// Stores the bytes of `body`, however many there are. A file that is
    /// already stored is kept, and its timestamp freshened.
    fn put(&self, body: ByteStream) -> BoxFuture<'_, Result<Stored, BlobError>>;

    /// Reads all of a file, or the range asked for.
    fn get<'a>(&'a self, hash: &'a str, range: Option<ByteRange>) -> BoxFuture<'a, Result<Read, BlobError>>;

    /// What is known about a file, if it is stored.
    fn stat<'a>(&'a self, hash: &'a str) -> BoxFuture<'a, Result<Option<Entry>, BlobError>>;

    /// Removes a file. Removing one that isn't there is not an error.
    fn delete<'a>(&'a self, hash: &'a str) -> BoxFuture<'a, Result<(), BlobError>>;

    /// Every stored file.
    fn list(&self) -> BoxFuture<'_, Result<Vec<Entry>, BlobError>>;

    /// Removes unfinished uploads older than `age`.
    fn clean_partial(&self, age: Duration) -> BoxFuture<'_, Result<usize, BlobError>>;
}

static STORE: OnceLock<Arc<dyn BlobStore>> = OnceLock::new();

/// The server's file store: files under `STEMMA_BLOB_DIR` (default
/// `blobs`, next to where the server runs).
pub fn store() -> Arc<dyn BlobStore> {
    STORE
        .get_or_init(|| {
            let dir = std::env::var("STEMMA_BLOB_DIR").ok().filter(|d| !d.trim().is_empty()).unwrap_or_else(|| "blobs".into());
            Arc::new(FsStore::new(dir))
        })
        .clone()
}

/// Stores `bytes`, as an upload would.
pub async fn put_bytes(bytes: Vec<u8>) -> Result<Stored, BlobError> {
    let body: ByteStream = Box::pin(futures::stream::once(async move { Ok(Bytes::from(bytes)) }));
    store().put(body).await
}

pub fn valid_hash(h: &str) -> bool {
    h.len() == 64 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Whether the database still refers to `hash`, from a record or a plugin
/// release (its package, 4b).
async fn referenced(graph: &Graph, hash: &str) -> Result<bool> {
    let q = query!("MATCH (b:BlobRef {hash: $h})-[:USED_BY]->() RETURN b.hash AS hash LIMIT 1").param("h", hash);
    Ok(!execute(graph, &q).await.context("couldn't check whether a file is still used")?.rows.is_empty())
}

/// Removes files nobody refers to that are at least `age` old, each under
/// its lock. Returns how many were removed.
pub async fn sweep(graph: &Graph, store: &dyn BlobStore, age: Duration) -> Result<usize> {
    let now = SystemTime::now();
    let old = |e: &Entry| now.duration_since(e.modified).unwrap_or_default() >= age;
    let mut removed = 0;
    for e in store.list().await?.into_iter().filter(|e| old(e)) {
        let _held = locks::lock([e.hash.clone()].into()).await;
        let Some(now_e) = store.stat(&e.hash).await? else { continue };
        if !old(&now_e) || referenced(graph, &e.hash).await? {
            continue;
        }
        store.delete(&e.hash).await?;
        removed += 1;
    }
    store.clean_partial(age).await?;
    forget_unused_refs(graph).await;
    Ok(removed)
}

/// Removes `BlobRef`s with no `USED_BY`, a thousand at a time. A plain
/// `DELETE`, not `DETACH DELETE`, so one that gained a reference since it
/// was found is refused by the database instead of losing the reference;
/// the next sweep tries again.
async fn forget_unused_refs(graph: &Graph) {
    let unused = query!("MATCH (b:BlobRef) WHERE NOT EXISTS { MATCH (b)-[:USED_BY]->() } RETURN count(b) AS c");
    let forget = query!("MATCH (b:BlobRef) WHERE NOT EXISTS { MATCH (b)-[:USED_BY]->() } WITH b LIMIT 1000 DELETE b");
    for _ in 0..1000 {
        let left = match execute(graph, &unused).await {
            Ok(r) => r.rows.first().and_then(|row| match row.columns.get("c") {
                Some(RowValue::Scalar(PropertyValue::Integer(i))) => Some(*i),
                _ => None,
            }),
            Err(_) => None,
        };
        if left.unwrap_or(0) == 0 || execute(graph, &forget).await.is_err() {
            return;
        }
    }
}

/// Runs [`sweep`] every hour, for as long as the server runs.
pub async fn run_sweeper(graph: Graph) {
    let mut every = tokio::time::interval(SWEEP_EVERY);
    loop {
        every.tick().await;
        match sweep(&graph, &*store(), ORPHAN_AGE).await {
            Ok(0) => {}
            Ok(n) => println!("Removed {n} files that no record uses"),
            Err(e) => eprintln!("couldn't tidy the file store: {e:#}"),
        }
    }
}

#[cfg(test)]
pub(crate) fn use_temp_store() -> Arc<dyn BlobStore> {
    static DIR: OnceLock<std::path::PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let d = std::env::temp_dir().join(format!("stemma-unit-blobs-{}", std::process::id()));
        unsafe {
            std::env::set_var("STEMMA_BLOB_DIR", &d);
        }
        d
    });
    store()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_resolve_against_the_file_size() {
        let r = |a, b| ByteRange { first: a, last: b };
        assert_eq!(r(Some(0), Some(9)).resolve(100).unwrap(), (0, 10));
        assert_eq!(r(Some(90), None).resolve(100).unwrap(), (90, 10));
        assert_eq!(r(None, Some(5)).resolve(100).unwrap(), (95, 5));
        assert_eq!(r(Some(50), Some(500)).resolve(100).unwrap(), (50, 50));
        assert!(r(Some(100), None).resolve(100).is_err());
        assert!(r(Some(9), Some(3)).resolve(100).is_err());
        assert!(r(Some(0), None).resolve(0).is_err());
    }

    #[test]
    fn range_headers_are_read() {
        assert_eq!(ByteRange::parse_header("bytes=0-499"), Some(ByteRange { first: Some(0), last: Some(499) }));
        assert_eq!(ByteRange::parse_header("bytes=500-"), Some(ByteRange { first: Some(500), last: None }));
        assert_eq!(ByteRange::parse_header("bytes=-20"), Some(ByteRange { first: None, last: Some(20) }));
        assert_eq!(ByteRange::parse_header("bytes=0-1,5-6"), None);
        assert_eq!(ByteRange::parse_header("items=0-1"), None);
        assert_eq!(ByteRange::parse_header("bytes=-"), None);
    }

    #[test]
    fn hashes_are_checked() {
        assert!(valid_hash(&"a".repeat(64)));
        assert!(!valid_hash(&"A".repeat(64)));
        assert!(!valid_hash("../etc/passwd"));
        assert!(!valid_hash(&"a".repeat(63)));
    }
}
