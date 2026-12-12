/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Search keys for text (D20, D37).
//!
//! Every text value gets a *neutral* key that ignores accents and case, so
//! "Müller" is found by "muller" and "İstanbul" by "istanbul" whatever
//! language the record or the searcher uses. A value whose record says
//! which language it is in also gets a *language* key, which keeps accents
//! and folds case the way that language does (Turkish dotted and dotless
//! I, for example).

use unicode_general_category::{get_general_category, GeneralCategory};
use unicode_normalization::UnicodeNormalization;

/// NFKD, drop combining marks (`Mn`), Unicode default case fold, NFC.
pub fn neutral_key(s: &str) -> String {
    let stripped: String = s
        .nfkd()
        .filter(|c| get_general_category(*c) != GeneralCategory::NonspacingMark)
        .collect();
    caseless::default_case_fold_str(&stripped).nfc().collect()
}

/// Case-folds `s` by the rules of `lang` (a BCP 47 tag), keeping accents.
/// Only Turkish and Azerbaijani differ from the Unicode default today.
pub fn language_key(s: &str, lang: &str) -> String {
    let primary = lang.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
    let composed: String = s.nfc().collect();
    let folded = if primary == "tr" || primary == "az" {
        let mut out = String::with_capacity(composed.len());
        for c in composed.chars() {
            match c {
                'I' => out.push('ı'),
                'İ' => out.push('i'),
                c => out.push_str(&caseless::default_case_fold_str(c.encode_utf8(&mut [0; 4]))),
            }
        }
        out
    } else {
        caseless::default_case_fold_str(&composed)
    };
    folded.nfc().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_keys_ignore_accents_and_case() {
        assert_eq!(neutral_key("Müller"), neutral_key("Muller"));
        assert_eq!(neutral_key("Müller"), "muller");
        assert_eq!(neutral_key("İstanbul"), neutral_key("Istanbul"));
        assert_eq!(neutral_key("İstanbul"), neutral_key("istanbul"));
        assert_eq!(neutral_key("Straße"), "strasse");
        assert_eq!(neutral_key("Ångström"), "angstrom");
        assert_eq!(neutral_key("ﬁnn"), "finn");
        assert_ne!(neutral_key("Smith"), neutral_key("Smyth"));
    }

    #[test]
    fn language_keys_keep_accents_and_follow_the_language() {
        assert_eq!(language_key("İstanbul", "tr"), "istanbul");
        assert_eq!(language_key("ISPARTA", "tr"), "ısparta");
        assert_eq!(language_key("ISPARTA", "en"), "isparta");
        assert_eq!(language_key("Müller", "de"), "müller");
        assert_ne!(language_key("Müller", "de"), language_key("Muller", "de"));
        assert_eq!(language_key("Mu\u{0308}ller", "de"), "müller");
    }
}