/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Merging two people who turn out to be the same (D27).
//!
//! Everything recorded about `b` moves to `a`, keeping its `_id`s and
//! history: names, facts, the events and groups b took part in, the media
//! about b, and the citations, notes and analyses behind b. Where both have
//! a single value (a language, a confidence), a's is kept. b's identifiers
//! move to a marked `Deprecated`, so anything that found b by one of them
//! now finds a. Then every record pointing at b is pointed at a, and b is
//! deleted.
//!
//! An identifier list may not be left empty, so b is given a throwaway
//! identifier before its own are moved; it goes when b is deleted.
//!
//! Merging people held in containers (D39) arrives with containers, in
//! phase 6.

use crate::host::{id_of, items, Host};
use stemma_plugin_sdk::{json, Error, Result, Value};

fn read_selection() -> Value {
    json!([
        { "field": "names", "select": [] },
        { "field": "facts", "select": [] },
        { "field": "events", "select": [], "edge": [] },
        { "field": "roles", "select": [], "edge": [] },
        { "field": "subject", "select": [
            { "field": "identifiers", "select": ["type"] },
            { "field": "artifacts", "select": [] },
            { "field": "conclusion", "select": [
                "lang",
                "confidence",
                { "field": "sources", "select": [] },
                { "field": "notes", "select": [] },
                { "field": "analyses", "select": [] }
            ] }
        ] }
    ])
}

fn need<'a>(v: &'a Value, what: &str) -> Result<&'a str> {
    id_of(v).ok_or_else(|| Error::new(format!("This person's record is missing its {what}.")))
}

fn ids(v: &Value) -> Vec<String> {
    items(v).iter().filter_map(id_of).map(str::to_string).collect()
}

fn edge_ids(v: &Value) -> Vec<String> {
    items(v).iter().filter_map(|i| id_of(&i["edge"])).map(str::to_string).collect()
}

/// Merges `b` into `a`, returning `a`.
pub fn merge(h: &mut dyn Host, a: &str, b: &str) -> Result<String> {
    if a == b {
        return Err(Error::new("These are the same person, so there is nothing to merge."));
    }
    let (first, second) = if a < b { (a, b) } else { (b, a) };
    h.lock(first)?;
    h.lock(second)?;
    let ra = h.query(a, &read_selection())?;
    let rb = h.query(b, &read_selection())?;
    let a_subject = need(&ra["subject"], "details")?.to_string();
    let a_conclusion = need(&ra["subject"]["conclusion"], "details")?.to_string();
    let b_subject = need(&rb["subject"], "details")?.to_string();

    for n in ids(&rb["names"]) {
        h.move_to(&n, a, "names")?;
    }
    for f in ids(&rb["facts"]) {
        h.move_to(&f, a, "facts")?;
    }
    for e in edge_ids(&rb["events"]) {
        h.move_to(&e, a, "events")?;
    }
    for r in edge_ids(&rb["roles"]) {
        h.move_to(&r, a, "roles")?;
    }
    for m in ids(&rb["subject"]["artifacts"]) {
        h.move_to(&m, &a_subject, "artifacts")?;
    }

    let bc = &rb["subject"]["conclusion"];
    let ac = &ra["subject"]["conclusion"];
    for c in ids(&bc["sources"]) {
        h.move_to(&c, &a_conclusion, "sources")?;
    }
    for n in ids(&bc["notes"]) {
        h.move_to(&n, &a_conclusion, "notes")?;
    }
    let have = ids(&ac["analyses"]);
    for x in ids(&bc["analyses"]).into_iter().filter(|x| !have.contains(x)) {
        h.patch(&a_conclusion, "analyses", &json!({ "add": [ { "_id": x } ] }))?;
    }
    for field in ["lang", "confidence"] {
        if ac[field].is_null() && !bc[field].is_null() {
            h.patch(&a_conclusion, field, &json!({ "set": bc[field] }))?;
        }
    }

    let identifiers: Vec<(String, bool)> = items(&rb["subject"]["identifiers"])
        .iter()
        .filter_map(|i| Some((id_of(i)?.to_string(), i["type"].as_str() == Some("Deprecated"))))
        .collect();
    if !identifiers.is_empty() {
        h.patch(&b_subject, "identifiers", &json!({ "add": [ {} ] }))?;
    }
    for (i, deprecated) in &identifiers {
        h.move_to(i, &a_subject, "identifiers")?;
        if !deprecated {
            h.patch(i, "type", &json!({ "set": "Deprecated" }))?;
        }
    }

    h.relink(b, a)?;
    h.delete(b)?;
    Ok(a.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::fake::Fake;

    fn person_b() -> Value {
        json!({
            "_id": "b",
            "names": [ { "_id": "bn1" }, { "_id": "bn2" } ],
            "facts": [ { "_id": "bf" } ],
            "events": [ { "edge": { "_id": "ber" }, "target": { "_id": "ev" } } ],
            "roles": [ { "edge": { "_id": "bgr" }, "target": { "_id": "grp" } } ],
            "subject": {
                "_id": "bs",
                "identifiers": [ { "_id": "bi1", "type": "Primary" }, { "_id": "bi2", "type": "Deprecated" } ],
                "artifacts": [ { "_id": "bm" } ],
                "conclusion": {
                    "_id": "bc",
                    "lang": "en",
                    "confidence": "High",
                    "sources": [ { "_id": "bcit" } ],
                    "notes": [ { "_id": "bnote" } ],
                    "analyses": [ { "_id": "art1" }, { "_id": "art2" } ]
                }
            }
        })
    }

    fn person_a() -> Value {
        json!({
            "_id": "a",
            "names": [ { "_id": "an" } ],
            "subject": {
                "_id": "as",
                "identifiers": [ { "_id": "ai", "type": "Primary" } ],
                "conclusion": { "_id": "ac", "lang": null, "confidence": "Low", "analyses": [ { "_id": "art1" } ] }
            }
        })
    }

    #[test]
    fn everything_moves_to_a_then_b_goes() {
        let mut h = Fake::default().read("a", person_a()).read("b", person_b());
        assert_eq!(merge(&mut h, "a", "b").unwrap(), "a");
        assert_eq!(
            h.writes(),
            [
                "lock a",
                "lock b",
                "move bn1 a names",
                "move bn2 a names",
                "move bf a facts",
                "move ber a events",
                "move bgr a roles",
                "move bm as artifacts",
                "move bcit ac sources",
                "move bnote ac notes",
                r#"patch ac analyses {"add":[{"_id":"art2"}]}"#,
                r#"patch ac lang {"set":"en"}"#,
                r#"patch bs identifiers {"add":[{}]}"#,
                "move bi1 as identifiers",
                r#"patch bi1 type {"set":"Deprecated"}"#,
                "move bi2 as identifiers",
                "relink b a",
                "delete b",
            ]
        );
    }

    #[test]
    fn a_person_cant_be_merged_with_himself() {
        let mut h = Fake::default();
        assert!(merge(&mut h, "a", "a").is_err());
        assert!(h.calls.is_empty());
    }

    #[test]
    fn a_failed_step_stops_the_merge() {
        let mut h = Fake::default().read("a", person_a()).read("b", person_b());
        h.refuse.push("relink".into());
        assert!(merge(&mut h, "a", "b").is_err());
        assert!(!h.writes().contains(&"delete b"));
    }
}
