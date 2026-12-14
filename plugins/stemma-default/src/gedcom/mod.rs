/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Classic GEDCOM (5.5.1 and 5.5.5): reading files into stemma-default's
//! records ([`import`]), and writing them back out ([`export`]). What
//! becomes what is set out in `MAPPING-GEDCOM.md`.

pub mod charset;
pub mod date;
pub mod export;
pub mod import;
pub mod lines;
pub mod map;
pub mod vocab;
pub mod zip;

#[cfg(test)]
mod check;
#[cfg(test)]
mod tests;

/// This plugin's id, which the person's answers about words name.
pub const PLUGIN: &str = "github.com/writedan/stemma-default";

/// A short, stable fingerprint of some text (64-bit FNV-1a, in hex).
pub fn fnv(s: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// `s` made safe to put inside a URN.
pub fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.trim().bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Text compared the way the server compares a person's words with a
/// list's labels and spellings: spacing and capitals don't count.
pub fn fold(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// The name of a file without the folders it was in on the old computer.
pub fn base_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).trim().to_lowercase()
}

#[cfg(test)]
mod helpers {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(fnv(""), "cbf29ce484222325");
        assert_eq!(enc("I 1@x"), "I%201%40x");
        assert_eq!(fold("  Roman   Catholic "), "roman catholic");
        assert_eq!(base_name("C:\\My Pictures\\Grandpa.JPG"), "grandpa.jpg");
        assert_eq!(base_name("photos/a.png"), "a.png");
    }
}
