/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Files for plugins (D56): reading part of a stored file, and storing a
//! new one written in pieces, so files larger than a plugin's memory can
//! be made. A new file is collected in a temporary file and stored when it
//! is finished; one never finished is removed with its call's session.
//! Storing a file doesn't make anything use it: the database refers to it
//! only once a record does, and the hourly sweep removes it otherwise.

use crate::blobs::{self, ByteRange, ByteStream};
use crate::write::WriteError;
use futures::StreamExt;
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex};

/// The most a plugin may read at once.
pub const MAX_READ: u32 = 16 * 1024 * 1024;

struct Open {
    path: PathBuf,
    file: std::fs::File,
    written: u64,
}

static OPEN: LazyLock<Mutex<HashMap<u32, Open>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT: AtomicU32 = AtomicU32::new(1);

fn invalid(m: impl Into<String>) -> WriteError {
    WriteError::Invalid(m.into())
}

fn io(e: impl std::fmt::Display) -> WriteError {
    WriteError::Database(anyhow::anyhow!("a plugin's file couldn't be written: {e}"))
}

pub async fn read(hash: &str, offset: u64, length: u32) -> Result<Vec<u8>, WriteError> {
    if !blobs::valid_hash(hash) {
        return Err(invalid("That isn't the name of a stored file."));
    }
    let entry = blobs::store().stat(hash).await.map_err(io)?.ok_or_else(|| WriteError::NotFound("That file isn't stored.".into()))?;
    if offset >= entry.size || length == 0 {
        return Ok(Vec::new());
    }
    let last = (offset + length.min(MAX_READ) as u64 - 1).min(entry.size - 1);
    let mut r = blobs::store().get(hash, Some(ByteRange { first: Some(offset), last: Some(last) })).await.map_err(io)?;
    let mut out = Vec::new();
    while let Some(chunk) = r.body.next().await {
        out.extend_from_slice(&chunk.map_err(io)?);
    }
    Ok(out)
}

pub fn begin() -> Result<u32, WriteError> {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!("stemma-plugin-file-{}-{id}", std::process::id()));
    let file = std::fs::File::create(&path).map_err(io)?;
    OPEN.lock().unwrap_or_else(|e| e.into_inner()).insert(id, Open { path, file, written: 0 });
    Ok(id)
}

pub fn write(handle: u32, data: &[u8]) -> Result<(), WriteError> {
    let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    let f = open.get_mut(&handle).ok_or_else(|| invalid("That file isn't open."))?;
    f.written += data.len() as u64;
    f.file.write_all(data).map_err(io)
}

pub async fn finish(handle: u32) -> Result<String, WriteError> {
    let open = OPEN.lock().unwrap_or_else(|e| e.into_inner()).remove(&handle).ok_or_else(|| invalid("That file isn't open."))?;
    let Open { path, mut file, .. } = open;
    file.flush().map_err(io)?;
    drop(file);
    let f = tokio::fs::File::open(&path).await.map_err(io)?;
    let body: ByteStream = Box::pin(tokio_util::io::ReaderStream::new(f));
    let stored = blobs::store().put(body).await.map_err(io);
    let _ = tokio::fs::remove_file(&path).await;
    Ok(stored?.hash)
}

/// Forgets files left open, removing what was written.
pub fn abandon(handles: &[u32]) {
    let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    for h in handles {
        if let Some(o) = open.remove(h) {
            let _ = std::fs::remove_file(o.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn files_are_written_in_pieces_and_read_back_in_parts() {
        unsafe {
            std::env::set_var("STEMMA_BLOB_DIR", std::env::temp_dir().join(format!("stemma-plugin-files-{}", std::process::id())));
        }
        let h = begin().unwrap();
        write(h, b"hello ").unwrap();
        write(h, b"world").unwrap();
        let hash = finish(h).await.unwrap();
        assert_eq!(read(&hash, 0, 5).await.unwrap(), b"hello");
        assert_eq!(read(&hash, 6, 100).await.unwrap(), b"world");
        assert!(read(&hash, 50, 5).await.unwrap().is_empty());
        assert!(finish(h).await.is_err());
        let h2 = begin().unwrap();
        abandon(&[h2]);
        assert!(write(h2, b"x").is_err());
    }
}
