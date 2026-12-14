/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! ZIP files: reading the one a person uploads (their `.ged` with its
//! photos, or a GEDZIP), and writing an export with its photos.
//!
//! Only what those need: entries stored or deflated, read through the
//! central directory; written stored (photos are compressed already).

use stemma_plugin_sdk::{Error, Result};

pub fn is_zip(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04")
}

fn u16_at(b: &[u8], i: usize) -> Option<usize> {
    b.get(i..i + 2).map(|s| u16::from_le_bytes([s[0], s[1]]) as usize)
}

fn u32_at(b: &[u8], i: usize) -> Option<usize> {
    b.get(i..i + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize)
}

fn broken() -> Error {
    Error::new("The ZIP file is damaged, so it can't be read. Try making it again.")
}

/// One file inside a ZIP.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    pub name: String,
    pub method: u16,
    pub packed: u64,
    pub size: u64,
    pub local: u64,
}

/// Reads `length` bytes of the ZIP from `offset`.
pub type Fetch<'a> = dyn FnMut(u64, u32) -> Result<Vec<u8>> + 'a;

/// The files a ZIP of `total` bytes holds (folders skipped), read from its
/// directory at the end, without reading the files themselves.
pub fn directory(fetch: &mut Fetch, total: u64) -> Result<Vec<Entry>> {
    let tail_len = total.min(65_557);
    let tail = fetch(total - tail_len, tail_len as u32)?;
    let end = (0..tail.len().saturating_sub(21)).rev().find(|&i| tail[i..].starts_with(b"PK\x05\x06")).ok_or_else(broken)?;
    let count = u16_at(&tail, end + 10).ok_or_else(broken)?;
    let size = u32_at(&tail, end + 12).ok_or_else(broken)?;
    let start = u32_at(&tail, end + 16).ok_or_else(broken)?;
    let dir = fetch(start as u64, size as u32)?;
    let mut at = 0;
    let mut out = Vec::new();
    for _ in 0..count {
        if !dir.get(at..).is_some_and(|b| b.starts_with(b"PK\x01\x02")) {
            return Err(broken());
        }
        let method = u16_at(&dir, at + 10).ok_or_else(broken)? as u16;
        let packed = u32_at(&dir, at + 20).ok_or_else(broken)? as u64;
        let unpacked = u32_at(&dir, at + 24).ok_or_else(broken)? as u64;
        let name_len = u16_at(&dir, at + 28).ok_or_else(broken)?;
        let extra = u16_at(&dir, at + 30).ok_or_else(broken)?;
        let comment = u16_at(&dir, at + 32).ok_or_else(broken)?;
        let local = u32_at(&dir, at + 42).ok_or_else(broken)? as u64;
        let name = String::from_utf8_lossy(dir.get(at + 46..at + 46 + name_len).ok_or_else(broken)?).into_owned();
        at += 46 + name_len + extra + comment;
        if !name.ends_with('/') {
            out.push(Entry { name, method, packed, size: unpacked, local });
        }
    }
    Ok(out)
}

/// The contents of one file in the ZIP.
pub fn extract(fetch: &mut Fetch, e: &Entry) -> Result<Vec<u8>> {
    let head = fetch(e.local, 30)?;
    if !head.starts_with(b"PK\x03\x04") {
        return Err(broken());
    }
    let name_len = u16_at(&head, 26).ok_or_else(broken)? as u64;
    let extra = u16_at(&head, 28).ok_or_else(broken)? as u64;
    let data = fetch(e.local + 30 + name_len + extra, e.packed as u32)?;
    if data.len() as u64 != e.packed {
        return Err(broken());
    }
    match e.method {
        0 => Ok(data),
        8 => miniz_oxide::inflate::decompress_to_vec(&data).map_err(|_| broken()),
        _ => Err(Error::new(format!("\"{}\" in the ZIP file is packed in a way Stemma can't read. Try making the ZIP again with ordinary settings.", e.name))),
    }
}

/// Every file in a ZIP held in memory, with its name.
pub fn read(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    let mut fetch = |off: u64, len: u32| -> Result<Vec<u8>> {
        let s = (off as usize).min(bytes.len());
        Ok(bytes[s..(s + len as usize).min(bytes.len())].to_vec())
    };
    let entries = directory(&mut fetch, bytes.len() as u64)?;
    entries.iter().map(|e| Ok((e.name.clone(), extract(&mut fetch, e)?))).collect()
}

fn table() -> &'static [u32; 256] {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, slot) in t.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 == 1 { (c >> 1) ^ 0xEDB88320 } else { c >> 1 };
            }
            *slot = c;
        }
        t
    })
}

/// A running CRC-32, for files read in pieces.
pub fn crc32_update(crc: u32, data: &[u8]) -> u32 {
    let t = table();
    let mut c = !crc;
    for &b in data {
        c = t[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    !c
}

pub fn crc32(data: &[u8]) -> u32 {
    crc32_update(0, data)
}

/// Writes a ZIP a file at a time, files stored without compression: each
/// file's header is asked for before its bytes are written, and the
/// directory at the end.
#[derive(Default)]
pub struct Writer {
    offset: u64,
    central: Vec<u8>,
    count: u16,
}

impl Writer {
    fn header(sig: &[u8], central: bool, name: &str, crc: u32, size: u32, offset: u32) -> Vec<u8> {
        let mut h = Vec::new();
        h.extend_from_slice(sig);
        if central {
            h.extend_from_slice(&20u16.to_le_bytes());
        }
        h.extend_from_slice(&20u16.to_le_bytes());
        h.extend_from_slice(&0x0800u16.to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes());
        h.extend_from_slice(&0x21u16.to_le_bytes());
        h.extend_from_slice(&crc.to_le_bytes());
        h.extend_from_slice(&size.to_le_bytes());
        h.extend_from_slice(&size.to_le_bytes());
        h.extend_from_slice(&(name.len() as u16).to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes());
        if central {
            h.extend_from_slice(&[0; 6]);
            h.extend_from_slice(&0u32.to_le_bytes());
            h.extend_from_slice(&offset.to_le_bytes());
        }
        h.extend_from_slice(name.as_bytes());
        h
    }

    /// The bytes to write before a file of `size` bytes with this CRC.
    pub fn start(&mut self, name: &str, crc: u32, size: u64) -> Vec<u8> {
        let head = Self::header(b"PK\x03\x04", false, name, crc, size as u32, 0);
        self.central.extend(Self::header(b"PK\x01\x02", true, name, crc, size as u32, self.offset as u32));
        self.offset += head.len() as u64 + size;
        self.count += 1;
        head
    }

    /// The directory, written after the last file.
    pub fn finish(self) -> Vec<u8> {
        let mut out = self.central.clone();
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&self.count.to_le_bytes());
        out.extend_from_slice(&self.count.to_le_bytes());
        out.extend_from_slice(&(self.central.len() as u32).to_le_bytes());
        out.extend_from_slice(&(self.offset as u32).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }
}

/// A ZIP holding `files`, stored without compression.
pub fn write(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut w = Writer::default();
    let mut out = Vec::new();
    for (name, data) in files {
        out.extend(w.start(name, crc32(data), data.len() as u64));
        out.extend_from_slice(data);
    }
    out.extend(w.finish());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_reads_back() {
        let files = vec![("tree.ged".to_string(), b"0 HEAD\n0 TRLR\n".to_vec()), ("photos/a.jpg".to_string(), vec![1, 2, 3])];
        let z = write(&files);
        assert!(is_zip(&z));
        assert_eq!(read(&z).unwrap(), files);
        assert_eq!(crc32(b"123456789"), 0xCBF43926);
    }

    #[test]
    fn deflated_entries_are_read() {
        let data = b"hello hello hello hello".to_vec();
        let packed = miniz_oxide::deflate::compress_to_vec(&data, 6);
        let mut z = write(&[("a.txt".to_string(), packed.clone())]);
        z[8] = 8;
        let central = z.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        z[central + 10] = 8;
        assert_eq!(read(&z).unwrap(), vec![("a.txt".to_string(), data)]);
    }
}
