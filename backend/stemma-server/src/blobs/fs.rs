/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Files on disk: `<root>/<first 2 hex digits>/<sha256>`, with unfinished
//! uploads in `<root>/tmp`.
//!
//! An upload is written to a temporary file while it is hashed, flushed to
//! disk, and only then put in place, under the file's lock, without ever
//! replacing a file already there (a hard link, which fails if the name is
//! taken). So a stored file is always complete, and a half-finished upload
//! is never visible under its hash.

use super::{locks, BlobError, BlobStore, BoxFuture, ByteRange, ByteStream, Entry, Read, Stored};
use futures::StreamExt;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio_util::io::ReaderStream;

pub struct FsStore {
    root: PathBuf,
}

impl FsStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn path(&self, hash: &str) -> Result<PathBuf, BlobError> {
        if !super::valid_hash(hash) {
            return Err(BlobError::BadHash(hash.to_string()));
        }
        Ok(self.root.join(&hash[..2]).join(hash))
    }

    fn tmp(&self) -> PathBuf {
        self.root.join("tmp")
    }

    async fn write_temp(&self, mut body: ByteStream) -> Result<(PathBuf, Stored), BlobError> {
        tokio::fs::create_dir_all(self.tmp()).await?;
        let path = self.tmp().join(uuid::Uuid::new_v4().to_string());
        let mut file = tokio::fs::File::create(&path).await?;
        let mut hasher = Sha256::new();
        let mut size: u64 = 0;
        let result = async {
            while let Some(chunk) = body.next().await {
                let chunk = chunk?;
                size += chunk.len() as u64;
                hasher.update(&chunk);
                file.write_all(&chunk).await?;
            }
            file.sync_all().await?;
            Ok(())
        }
        .await;
        drop(file);
        if let Err(e) = result {
            let _ = tokio::fs::remove_file(&path).await;
            return Err(e);
        }
        let hash = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
        Ok((path, Stored { hash, size }))
    }

    async fn place(&self, temp: &Path, hash: &str) -> Result<(), BlobError> {
        let dest = self.path(hash)?;
        let dir = dest.parent().expect("a stored file has a folder").to_path_buf();
        tokio::fs::create_dir_all(&dir).await?;
        match tokio::fs::hard_link(temp, &dest).await {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => touch(&dest).await?,
            Err(_) if !tokio::fs::try_exists(&dest).await? => tokio::fs::rename(temp, &dest).await?,
            Err(_) => touch(&dest).await?,
        }
        let _ = tokio::fs::remove_file(temp).await;
        sync_dir(&dir).await;
        Ok(())
    }
}

async fn touch(path: &Path) -> Result<(), BlobError> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || std::fs::File::options().append(true).open(&path)?.set_modified(SystemTime::now()))
        .await
        .map_err(std::io::Error::other)??;
    Ok(())
}

async fn sync_dir(dir: &Path) {
    let dir = dir.to_path_buf();
    let _ = tokio::task::spawn_blocking(move || std::fs::File::open(&dir).and_then(|f| f.sync_all())).await;
}

fn entry(hash: String, meta: &std::fs::Metadata) -> Entry {
    Entry { hash, size: meta.len(), modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH) }
}

impl BlobStore for FsStore {
    fn put(&self, body: ByteStream) -> BoxFuture<'_, Result<Stored, BlobError>> {
        Box::pin(async move {
            let (temp, stored) = self.write_temp(body).await?;
            let _held = locks::lock([stored.hash.clone()].into()).await;
            let placed = self.place(&temp, &stored.hash).await;
            if placed.is_err() {
                let _ = tokio::fs::remove_file(&temp).await;
            }
            placed.map(|_| stored)
        })
    }

    fn get<'a>(&'a self, hash: &'a str, range: Option<ByteRange>) -> BoxFuture<'a, Result<Read, BlobError>> {
        Box::pin(async move {
            let path = self.path(hash)?;
            let mut file = match tokio::fs::File::open(&path).await {
                Ok(f) => f,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(BlobError::NotFound(hash.to_string())),
                Err(e) => return Err(e.into()),
            };
            let total = file.metadata().await?.len();
            let (start, len) = match range {
                Some(r) => r.resolve(total)?,
                None => (0, total),
            };
            file.seek(std::io::SeekFrom::Start(start)).await?;
            let body: ByteStream = Box::pin(ReaderStream::new(file.take(len)));
            Ok(Read { body, start, len, total })
        })
    }

    fn stat<'a>(&'a self, hash: &'a str) -> BoxFuture<'a, Result<Option<Entry>, BlobError>> {
        Box::pin(async move {
            match tokio::fs::metadata(self.path(hash)?).await {
                Ok(m) => Ok(Some(entry(hash.to_string(), &m))),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e.into()),
            }
        })
    }

    fn delete<'a>(&'a self, hash: &'a str) -> BoxFuture<'a, Result<(), BlobError>> {
        Box::pin(async move {
            match tokio::fs::remove_file(self.path(hash)?).await {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e.into()),
            }
        })
    }

    fn list(&self) -> BoxFuture<'_, Result<Vec<Entry>, BlobError>> {
        Box::pin(async move {
            let mut out = Vec::new();
            let mut top = match tokio::fs::read_dir(&self.root).await {
                Ok(d) => d,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
                Err(e) => return Err(e.into()),
            };
            while let Some(dir) = top.next_entry().await? {
                let prefix = dir.file_name().to_string_lossy().to_string();
                if prefix.len() != 2 || !dir.file_type().await?.is_dir() {
                    continue;
                }
                let mut files = tokio::fs::read_dir(dir.path()).await?;
                while let Some(f) = files.next_entry().await? {
                    let name = f.file_name().to_string_lossy().to_string();
                    if super::valid_hash(&name) && name.starts_with(&prefix) {
                        out.push(entry(name, &f.metadata().await?));
                    }
                }
            }
            out.sort_by(|a, b| a.hash.cmp(&b.hash));
            Ok(out)
        })
    }

    fn clean_partial(&self, age: Duration) -> BoxFuture<'_, Result<usize, BlobError>> {
        Box::pin(async move {
            let mut dir = match tokio::fs::read_dir(self.tmp()).await {
                Ok(d) => d,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
                Err(e) => return Err(e.into()),
            };
            let now = SystemTime::now();
            let mut removed = 0;
            while let Some(f) = dir.next_entry().await? {
                let modified = f.metadata().await?.modified().unwrap_or(now);
                if now.duration_since(modified).unwrap_or_default() >= age {
                    let _ = tokio::fs::remove_file(f.path()).await;
                    removed += 1;
                }
            }
            Ok(removed)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Bytes;

    fn body(parts: &[&'static [u8]]) -> ByteStream {
        let items: Vec<std::io::Result<Bytes>> = parts.iter().map(|p| Ok(Bytes::from_static(p))).collect();
        Box::pin(futures::stream::iter(items))
    }

    async fn read_all(r: Read) -> Vec<u8> {
        let mut out = Vec::new();
        let mut s = r.body;
        while let Some(c) = s.next().await {
            out.extend_from_slice(&c.unwrap());
        }
        out
    }

    const HELLO: &str = "185f8db32271fe25f561a6fc938b2e264306ec304eda518007d1764826381969";

    #[tokio::test]
    async fn files_are_stored_by_their_hash_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let s = FsStore::new(dir.path());
        let stored = s.put(body(&[b"Hel", b"lo"])).await.unwrap();
        assert_eq!(stored, Stored { hash: HELLO.into(), size: 5 });
        assert!(dir.path().join("18").join(HELLO).exists());
        assert_eq!(read_all(s.get(HELLO, None).await.unwrap()).await, b"Hello");
        let part = s.get(HELLO, Some(ByteRange { first: Some(1), last: Some(3) })).await.unwrap();
        assert_eq!((part.start, part.len, part.total), (1, 3, 5));
        assert_eq!(read_all(part).await, b"ell");
        assert_eq!(s.list().await.unwrap().len(), 1);
        assert_eq!(std::fs::read_dir(dir.path().join("tmp")).unwrap().count(), 0, "no upload is left half-done");
    }

    #[tokio::test]
    async fn uploading_again_keeps_the_file_and_freshens_it() {
        let dir = tempfile::tempdir().unwrap();
        let s = FsStore::new(dir.path());
        s.put(body(&[b"Hello"])).await.unwrap();
        let path = dir.path().join("18").join(HELLO);
        let old = SystemTime::now() - Duration::from_secs(3 * 24 * 60 * 60);
        std::fs::File::options().append(true).open(&path).unwrap().set_modified(old).unwrap();
        s.put(body(&[b"Hello"])).await.unwrap();
        let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert!(modified > old + Duration::from_secs(24 * 60 * 60));
        assert_eq!(s.list().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_failed_upload_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let s = FsStore::new(dir.path());
        let items: Vec<std::io::Result<Bytes>> = vec![Ok(Bytes::from_static(b"12345")), Err(std::io::Error::other("connection dropped"))];
        let r = s.put(Box::pin(futures::stream::iter(items))).await;
        assert!(matches!(r, Err(BlobError::Io(_))));
        assert!(s.list().await.unwrap().is_empty());
        assert_eq!(std::fs::read_dir(dir.path().join("tmp")).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn missing_files_and_bad_names_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let s = FsStore::new(dir.path());
        assert!(matches!(s.get(&"0".repeat(64), None).await, Err(BlobError::NotFound(_))));
        assert!(matches!(s.get("../../etc/passwd", None).await, Err(BlobError::BadHash(_))));
        assert!(s.stat(&"0".repeat(64)).await.unwrap().is_none());
        s.delete(&"0".repeat(64)).await.unwrap();
    }

    #[tokio::test]
    async fn old_partial_uploads_are_cleaned() {
        let dir = tempfile::tempdir().unwrap();
        let s = FsStore::new(dir.path());
        std::fs::create_dir_all(dir.path().join("tmp")).unwrap();
        std::fs::write(dir.path().join("tmp").join("x"), b"half").unwrap();
        assert_eq!(s.clean_partial(Duration::from_secs(3600)).await.unwrap(), 0);
        assert_eq!(s.clean_partial(Duration::ZERO).await.unwrap(), 1);
    }
}
