/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The open lists a GEDCOM file's words go into (D53–D55): occupations,
//! religions, and so on.
//!
//! A word is known when one of the list's choices has it as its name,
//! label or spelling, compared as the server compares them. A word that
//! names a choice needing details of its own (an "Occupation" event, say,
//! which needs the occupation) can't stand alone, so it is kept as a note
//! instead, as is a value too long to be a list entry.

use super::fold;
use stemma_plugin_sdk::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct List {
    pub id: &'static str,
    pub ty: &'static str,
    pub under: Option<&'static str>,
    pub label: &'static str,
}

pub const LISTS: &[List] = &[
    List { id: "occupation", ty: "OccupationType", under: None, label: "Occupations" },
    List { id: "religion", ty: "ReligionType", under: None, label: "Religions" },
    List { id: "nationality", ty: "NationalityType", under: None, label: "Nationalities" },
    List { id: "caste", ty: "CasteType", under: None, label: "Castes and social ranks" },
    List { id: "cause", ty: "FactCauseType", under: None, label: "Causes, such as causes of death" },
    List { id: "position", ty: "OfficialPositionType", under: None, label: "Titles and positions" },
    List { id: "military", ty: "MilitaryServiceType", under: None, label: "Kinds of military service" },
    List { id: "personal", ty: "FactType", under: Some("PersonalFact"), label: "Kinds of events in a person's life" },
    List { id: "couple", ty: "FactType", under: Some("CoupleFact"), label: "Kinds of events in a couple's life" },
];

pub fn list(id: &str) -> &'static List {
    LISTS.iter().find(|l| l.id == id).expect("a list this module defines")
}

/// Whether `words` are short enough to be a list entry.
pub fn fits(words: &str) -> bool {
    let w = words.trim();
    !w.is_empty() && w.chars().count() <= 40 && w.split_whitespace().count() <= 5
}

/// The words with spaces put back, when a program ran them together
/// (Ancestry writes "NaturalizationOathofAllegiance"), so a new choice
/// reads naturally. `None` when there is nothing to change. A trailing
/// "of" is split off only when "oof" doesn't end the word, so "Proof"
/// stays whole, and a short start such as "Mc" isn't split off.
pub fn spaced(words: &str) -> Option<String> {
    let w = words.trim();
    if w.contains(char::is_whitespace) || !w.chars().any(char::is_lowercase) || !w.chars().skip(1).any(char::is_uppercase) {
        return None;
    }
    let chars: Vec<char> = w.chars().collect();
    let mut parts: Vec<String> = Vec::new();
    let mut part = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let prev = i.checked_sub(1).map(|j| chars[j]);
        let next = chars.get(i + 1).copied();
        let starts = c.is_uppercase()
            && prev.is_some_and(|p| (p.is_lowercase() && part.chars().count() > 2) || (p.is_uppercase() && next.is_some_and(char::is_lowercase)));
        if starts && !part.is_empty() {
            parts.push(std::mem::take(&mut part));
        }
        part.push(c);
    }
    parts.push(part);
    let last = parts.len() - 1;
    let mut out: Vec<String> = Vec::new();
    for (i, p) in parts.into_iter().enumerate() {
        let lower = p.to_lowercase();
        if i < last && lower.len() > 4 && lower.ends_with("of") && !lower.ends_with("oof") {
            out.push(p[..p.len() - 2].to_string());
            out.push("of".into());
        } else {
            out.push(p);
        }
    }
    let joined = out.join(" ");
    (joined != w).then_some(joined)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hit {
    /// A choice that can be used as it is.
    Plain(String),
    /// A choice that needs details of its own.
    Details(String),
    Miss,
}

fn walk(choices: &Value, folded: &str) -> Hit {
    for c in choices.as_array().map(Vec::as_slice).unwrap_or_default() {
        let name = c["name"].as_str().unwrap_or_default();
        let hit = fold(name) == folded
            || c["label"].as_str().is_some_and(|l| fold(l) == folded)
            || c["spellings"].as_array().is_some_and(|s| s.iter().any(|s| s.as_str().is_some_and(|s| fold(s) == folded)));
        if hit {
            return if c["details"].as_bool() == Some(true) { Hit::Details(name.to_string()) } else { Hit::Plain(name.to_string()) };
        }
        let inner = walk(&c["choices"], folded);
        if inner != Hit::Miss {
            return inner;
        }
    }
    Hit::Miss
}

/// Which choice of `shown` (as `GET /choices` shows a type) `words` name.
pub fn find(shown: &Value, words: &str) -> Hit {
    walk(&shown["choices"], &fold(words))
}

fn labels(choices: &Value, out: &mut Vec<(String, String)>) {
    for c in choices.as_array().map(Vec::as_slice).unwrap_or_default() {
        if c["details"].as_bool() != Some(true) {
            let name = c["name"].as_str().unwrap_or_default().to_string();
            out.push((name.clone(), fold(c["label"].as_str().unwrap_or(&name))));
            for s in c["spellings"].as_array().map(Vec::as_slice).unwrap_or_default() {
                out.push((name.clone(), fold(s.as_str().unwrap_or_default())));
            }
        }
        labels(&c["choices"], out);
    }
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let here = row[j + 1];
            row[j + 1] = (prev + usize::from(ca != *cb)).min(row[j] + 1).min(row[j + 1] + 1);
            prev = here;
        }
    }
    row[b.len()]
}

/// An existing choice that `words` probably mean: one whose label holds
/// them, or is held by them, as whole words ("Roman Catholic" and
/// "Catholic"), or that is spelt nearly the same.
pub fn suggest(shown: &Value, words: &str) -> Option<String> {
    let w = fold(words);
    let mut all = Vec::new();
    labels(&shown["choices"], &mut all);
    let whole = |long: &str, short: &str| !short.is_empty() && format!(" {long} ").contains(&format!(" {short} "));
    all.iter()
        .find(|(_, l)| whole(&w, l) || whole(l, &w))
        .or_else(|| all.iter().filter(|(_, l)| w.chars().count() >= 5 && distance(&w, l) <= 2).min_by_key(|(_, l)| distance(&w, l)))
        .map(|(n, _)| n.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use stemma_plugin_sdk::json;

    fn shown() -> Value {
        json!({ "choices": [
            { "name": "Catholic", "label": "Catholic", "spellings": ["RC"], "choices": [ { "name": "Latin", "label": "Latin Rite", "spellings": [] } ] },
            { "name": "Quaker", "label": "Society of Friends", "spellings": ["Quaker"] },
            { "name": "Occupation", "label": "Occupation", "spellings": [], "details": true }
        ] })
    }

    #[test]
    fn words_are_found_by_name_label_or_spelling() {
        assert_eq!(find(&shown(), "catholic"), Hit::Plain("Catholic".into()));
        assert_eq!(find(&shown(), " rc "), Hit::Plain("Catholic".into()));
        assert_eq!(find(&shown(), "Latin  Rite"), Hit::Plain("Latin".into()));
        assert_eq!(find(&shown(), "society of friends"), Hit::Plain("Quaker".into()));
        assert_eq!(find(&shown(), "Occupation"), Hit::Details("Occupation".into()));
        assert_eq!(find(&shown(), "Methodist"), Hit::Miss);
    }

    #[test]
    fn close_words_are_suggested() {
        assert_eq!(suggest(&shown(), "Roman Catholic").as_deref(), Some("Catholic"));
        assert_eq!(suggest(&shown(), "Quacker").as_deref(), Some("Quaker"));
        assert_eq!(suggest(&shown(), "Methodist"), None);
        assert_eq!(suggest(&shown(), "Cat"), None);
    }

    #[test]
    fn words_run_together_are_spaced() {
        assert_eq!(spaced("NaturalizationOathofAllegiance").as_deref(), Some("Naturalization Oath of Allegiance"));
        assert_eq!(spaced("NaturalizationPetition").as_deref(), Some("Naturalization Petition"));
        assert_eq!(spaced("USCensus").as_deref(), Some("US Census"));
        assert_eq!(spaced("ProofofAge").as_deref(), Some("Proof of Age"));
        assert_eq!(spaced("RoofRepair").as_deref(), Some("Roof Repair"));
        assert_eq!(spaced("Arrival"), None);
        assert_eq!(spaced("Coal miner"), None);
        assert_eq!(spaced("USA"), None);
        assert_eq!(spaced("McDonald"), None);
    }

    #[test]
    fn long_values_are_not_list_entries() {
        assert!(fits("Coal miner"));
        assert!(!fits("worked as a carpenter at the mill 1880 to 1890"));
        assert!(!fits(" "));
    }
}
