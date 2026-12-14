/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Reading a GEDCOM file's bytes as text.
//!
//! The `CHAR` line says what a file is written in, but programs get it
//! wrong, so the bytes decide: a byte-order mark, UTF-16's zero bytes, or
//! valid UTF-8 are believed over the header. Otherwise the header chooses
//! between ANSEL and Windows-1252, and anything else is read as
//! Windows-1252, which never fails. All text is put in Unicode's composed
//! form, so "é" from ANSEL (an accent, then "e") and "é" from UTF-8 are the
//! same text.

use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Charset {
    Utf8,
    Utf16Le,
    Utf16Be,
    Ansel,
    Windows1252,
}

impl Charset {
    pub fn name(self) -> &'static str {
        match self {
            Charset::Utf8 => "UTF-8",
            Charset::Utf16Le | Charset::Utf16Be => "UTF-16",
            Charset::Ansel => "ANSEL",
            Charset::Windows1252 => "Windows (ANSI)",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded {
    pub text: String,
    pub charset: Charset,
    /// What the file's `CHAR` line said, if anything.
    pub declared: Option<String>,
    /// The file said one thing and was another.
    pub mismatch: bool,
}

fn declared(bytes: &[u8]) -> Option<String> {
    let head = &bytes[..bytes.len().min(4096)];
    let text: String = head.iter().map(|b| if *b < 0x80 { *b as char } else { ' ' }).collect();
    text.lines().find_map(|l| {
        let mut parts = l.split_whitespace();
        match (parts.next(), parts.next(), parts.next()) {
            (Some("1"), Some("CHAR"), Some(v)) => Some(v.to_ascii_uppercase()),
            _ => None,
        }
    })
}

fn utf16(bytes: &[u8], little: bool) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| if little { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) })
        .collect();
    String::from_utf16_lossy(&units)
}

const CP1252: [u32; 32] = [
    0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x8D, 0x017D, 0x8F,
    0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
];

pub fn windows_1252(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| match b {
            0x80..=0x9F => char::from_u32(CP1252[(b - 0x80) as usize]).unwrap_or('\u{FFFD}'),
            _ => b as char,
        })
        .collect()
}

fn ansel_spacing(b: u8) -> Option<char> {
    let c = match b {
        0xA1 => '\u{0141}',
        0xA2 => '\u{00D8}',
        0xA3 => '\u{0110}',
        0xA4 => '\u{00DE}',
        0xA5 => '\u{00C6}',
        0xA6 => '\u{0152}',
        0xA7 => '\u{02B9}',
        0xA8 => '\u{00B7}',
        0xA9 => '\u{266D}',
        0xAA => '\u{00AE}',
        0xAB => '\u{00B1}',
        0xAC => '\u{01A0}',
        0xAD => '\u{01AF}',
        0xAE => '\u{02BC}',
        0xB0 => '\u{02BB}',
        0xB1 => '\u{0142}',
        0xB2 => '\u{00F8}',
        0xB3 => '\u{0111}',
        0xB4 => '\u{00FE}',
        0xB5 => '\u{00E6}',
        0xB6 => '\u{0153}',
        0xB7 => '\u{02BA}',
        0xB8 => '\u{0131}',
        0xB9 => '\u{00A3}',
        0xBA => '\u{00F0}',
        0xBC => '\u{01A1}',
        0xBD => '\u{01B0}',
        0xBE => '\u{25A1}',
        0xBF => '\u{25A0}',
        0xC0 => '\u{00B0}',
        0xC1 => '\u{2113}',
        0xC2 => '\u{2117}',
        0xC3 => '\u{00A9}',
        0xC4 => '\u{266F}',
        0xC5 => '\u{00BF}',
        0xC6 => '\u{00A1}',
        0xC7 | 0xCF => '\u{00DF}',
        0xC8 => '\u{20AC}',
        _ => return None,
    };
    Some(c)
}

fn ansel_combining(b: u8) -> Option<char> {
    let c = match b {
        0xE0 => '\u{0309}',
        0xE1 => '\u{0300}',
        0xE2 => '\u{0301}',
        0xE3 => '\u{0302}',
        0xE4 => '\u{0303}',
        0xE5 => '\u{0304}',
        0xE6 => '\u{0306}',
        0xE7 => '\u{0307}',
        0xE8 => '\u{0308}',
        0xE9 => '\u{030C}',
        0xEA => '\u{030A}',
        0xEB => '\u{FE20}',
        0xEC => '\u{FE21}',
        0xED => '\u{0315}',
        0xEE => '\u{030B}',
        0xEF => '\u{0310}',
        0xF0 => '\u{0327}',
        0xF1 => '\u{0328}',
        0xF2 => '\u{0323}',
        0xF3 => '\u{0324}',
        0xF4 => '\u{0325}',
        0xF5 => '\u{0333}',
        0xF6 => '\u{0332}',
        0xF7 => '\u{0326}',
        0xF8 => '\u{031C}',
        0xF9 => '\u{032E}',
        0xFA => '\u{FE22}',
        0xFB => '\u{FE23}',
        0xFE => '\u{0313}',
        _ => return None,
    };
    Some(c)
}

/// ANSEL puts an accent before the letter it goes on; Unicode after.
pub fn ansel(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    let mut pending: Vec<char> = Vec::new();
    for &b in bytes {
        if let Some(mark) = ansel_combining(b) {
            pending.push(mark);
            continue;
        }
        let c = if b < 0x80 { b as char } else { ansel_spacing(b).unwrap_or('\u{FFFD}') };
        out.push(c);
        out.extend(pending.drain(..).rev());
    }
    out.extend(pending);
    out
}

fn composed(text: String) -> String {
    match unicode_normalization::is_nfc_quick(text.chars()) {
        unicode_normalization::IsNormalized::Yes => text,
        _ => text.nfc().collect(),
    }
}

/// Reads `bytes` as text, working out how they are written. The bytes are
/// taken, so that a large UTF-8 file isn't held twice.
pub fn decode(mut bytes: Vec<u8>) -> Decoded {
    let said = declared(&bytes);
    let said_is = |names: &[&str]| said.as_deref().is_some_and(|d| names.contains(&d));
    let plain = bytes.iter().all(|b| *b < 0x80);
    let (text, charset) = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        bytes.drain(..3);
        (String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()), Charset::Utf8)
    } else if bytes.starts_with(&[0xFF, 0xFE]) {
        (utf16(&bytes[2..], true), Charset::Utf16Le)
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        (utf16(&bytes[2..], false), Charset::Utf16Be)
    } else if bytes.len() >= 2 && bytes[0] == 0 && bytes[1] != 0 {
        (utf16(&bytes, false), Charset::Utf16Be)
    } else if bytes.len() >= 2 && bytes[0] != 0 && bytes[1] == 0 {
        (utf16(&bytes, true), Charset::Utf16Le)
    } else {
        match String::from_utf8(bytes) {
            Ok(s) => {
                let charset = if plain && said_is(&["ANSEL"]) { Charset::Ansel } else { Charset::Utf8 };
                (s, charset)
            }
            Err(e) if said_is(&["ANSEL"]) => (ansel(e.as_bytes()), Charset::Ansel),
            Err(e) => (windows_1252(e.as_bytes()), Charset::Windows1252),
        }
    };
    let said_charset = match said.as_deref() {
        Some("UTF-8" | "UTF8") => Some(Charset::Utf8),
        Some("UNICODE" | "UTF-16" | "UTF16") => Some(Charset::Utf16Le),
        Some("ANSEL") => Some(Charset::Ansel),
        Some("ANSI" | "WINDOWS" | "CP1252" | "WINDOWS-1252" | "ASCII" | "IBMPC" | "IBM WINDOWS" | "MACINTOSH" | "LATIN1") => Some(Charset::Windows1252),
        _ => None,
    };
    let same = |a: Charset, b: Charset| a.name() == b.name() || (b == Charset::Windows1252 && plain);
    let mismatch = said_charset.is_some_and(|s| !same(charset, s));
    Decoded { text: composed(text), charset, declared: said, mismatch }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "0 HEAD\n1 CHAR {}\n0 @I1@ INDI\n1 NAME ";

    fn file(charset: &str, name: &[u8]) -> Vec<u8> {
        let mut b = HEAD.replace("{}", charset).into_bytes();
        b.extend_from_slice(name);
        b.extend_from_slice(b"\n0 TRLR\n");
        b
    }

    fn name_of(d: &Decoded) -> String {
        d.text.lines().find_map(|l| l.strip_prefix("1 NAME ")).unwrap().to_string()
    }

    #[test]
    fn the_same_accents_from_every_character_set() {
        let utf8 = decode(file("UTF-8", "Jos\u{e9} M\u{fc}ller".as_bytes()));
        let ansel_bytes = decode(file("ANSEL", &[b'J', b'o', b's', 0xE2, b'e', b' ', b'M', 0xE8, b'u', b'l', b'l', b'e', b'r']));
        let cp = decode(file("ANSI", &[b'J', b'o', b's', 0xE9, b' ', b'M', 0xFC, b'l', b'l', b'e', b'r']));
        let wide: Vec<u8> = [0xFF, 0xFE].into_iter().chain(String::from_utf8(file("UNICODE", "Jos\u{e9} M\u{fc}ller".as_bytes())).unwrap().encode_utf16().flat_map(|u| u.to_le_bytes())).collect();
        let wide = decode(wide);
        for d in [&utf8, &ansel_bytes, &cp, &wide] {
            assert_eq!(name_of(d), "Jos\u{e9} M\u{fc}ller", "{:?}", d.charset);
            assert!(!d.mismatch, "{:?}", d.charset);
        }
        assert_eq!(ansel_bytes.charset, Charset::Ansel);
        assert_eq!(cp.charset, Charset::Windows1252);
        assert_eq!(wide.charset, Charset::Utf16Le);
    }

    #[test]
    fn the_bytes_win_over_the_header() {
        let d = decode(file("ANSEL", "M\u{fc}ller".as_bytes()));
        assert_eq!(d.charset, Charset::Utf8);
        assert!(d.mismatch);
        let d = decode(file("UTF-8", &[b'M', 0xFC, b'l']));
        assert_eq!(d.charset, Charset::Windows1252);
        assert!(d.mismatch);
    }

    #[test]
    fn ansel_specials() {
        assert_eq!(ansel(&[0xA1, b'o', b'd', 0xB8]), "\u{141}od\u{131}");
        assert_eq!(ansel(&[0xC3, b' ', 0xF0, b'c']).nfc().collect::<String>(), "\u{a9} \u{e7}");
    }
}
