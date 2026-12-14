/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! People who might be the same as a given person (`suggestMatches`), for
//! someone deciding what to merge.
//!
//! A candidate must share one of the person's names (ignoring accents and
//! capitals). Being born or dying at about the same time ranks it higher.
//! Each suggestion says, in plain words, why it was suggested.

use crate::host::{id_of, items, Host};
use std::collections::BTreeMap;
use stemma_plugin_sdk::{json, Result, Value};

const MOST: usize = 20;
const PER_SEARCH: i64 = 100;

fn read_selection() -> Value {
    json!([
        { "field": "names", "select": [ { "field": "nameForms", "select": ["fullText"] } ] },
        { "field": "facts", "select": ["type", { "field": "date", "select": ["value"] }] }
    ])
}

fn names(p: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in items(&p["names"]) {
        for f in items(&n["nameForms"]) {
            if let Some(t) = f["fullText"].as_str().map(str::trim).filter(|t| !t.is_empty()) {
                if !out.iter().any(|o| o.to_lowercase() == t.to_lowercase()) {
                    out.push(t.to_string());
                }
            }
        }
    }
    out
}

fn first_date(p: &Value, kind: &str) -> Option<String> {
    items(&p["facts"]).iter().filter(|f| f["type"].as_str() == Some(kind)).find_map(|f| f["date"]["value"].as_str().map(str::to_string))
}

#[derive(Debug, Default)]
struct Candidate {
    summary: String,
    score: u32,
    reasons: Vec<&'static str>,
}

fn found(h: &mut dyn Host, filter: Value) -> Result<Vec<(String, String)>> {
    let out = h.search("Person", &json!({ "filter": filter, "limit": PER_SEARCH }))?;
    Ok(items(&out["items"])
        .iter()
        .filter_map(|i| Some((id_of(i)?.to_string(), i["summary"].as_str().unwrap_or_default().to_string())))
        .collect())
}

/// Up to 20 people who might be `person`, best first, as
/// `{ _id, _entity, summary, reasons }`.
pub fn suggest(h: &mut dyn Host, person: &str) -> Result<Value> {
    let p = h.query(person, &read_selection())?;
    let names = names(&p);
    if names.is_empty() {
        return Ok(json!([]));
    }
    let any_name = json!({ "or": names.iter().map(|n| json!({ "key": "name", "eq": n })).collect::<Vec<_>>() });
    let mut found_by: BTreeMap<String, Candidate> = BTreeMap::new();
    for (id, summary) in found(h, any_name.clone())? {
        let c = found_by.entry(id).or_default();
        c.summary = summary;
        c.score += 3;
        c.reasons.push("Has the same name");
    }
    let dated = [("Birth", "birth", "Was born about the same time"), ("Death", "death", "Died about the same time")];
    for (fact, key, why) in dated {
        let Some(when) = first_date(&p, fact) else { continue };
        for (id, _) in found(h, json!({ "and": [any_name.clone(), { "key": key, "eq": when }] }))? {
            if let Some(c) = found_by.get_mut(&id) {
                c.score += 2;
                c.reasons.push(why);
            }
        }
    }
    found_by.remove(person);
    let mut ranked: Vec<(String, Candidate)> = found_by.into_iter().collect();
    ranked.sort_by(|(ia, a), (ib, b)| b.score.cmp(&a.score).then_with(|| a.summary.cmp(&b.summary)).then_with(|| ia.cmp(ib)));
    ranked.truncate(MOST);
    Ok(Value::Array(
        ranked.into_iter().map(|(id, c)| json!({ "_id": id, "_entity": "Person", "summary": c.summary, "reasons": c.reasons })).collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::fake::Fake;

    #[test]
    fn people_with_the_same_name_rank_by_dates() {
        let mut h = Fake::default().read(
            "p",
            json!({
                "names": [ { "nameForms": [ { "fullText": "John Smith" }, { "fullText": "john smith" } ] } ],
                "facts": [ { "type": "Birth", "date": { "value": "A+1855" } } ]
            }),
        );
        h.searches.push((
            "\"birth\"".into(),
            json!({ "items": [ { "_id": "q2", "summary": "John Smith" } ] }),
        ));
        h.searches.push((
            "\"name\"".into(),
            json!({ "items": [ { "_id": "p", "summary": "John Smith" }, { "_id": "q1", "summary": "John Smith" }, { "_id": "q2", "summary": "John Smith" } ] }),
        ));
        let out = suggest(&mut h, "p").unwrap();
        let got: Vec<&str> = out.as_array().unwrap().iter().map(|v| v["_id"].as_str().unwrap()).collect();
        assert_eq!(got, ["q2", "q1"]);
        assert_eq!(out[0]["reasons"], json!(["Has the same name", "Was born about the same time"]));
        assert_eq!(h.calls.iter().filter(|c| c.starts_with("search")).count(), 2);
    }

    #[test]
    fn a_person_without_a_name_has_no_matches() {
        let mut h = Fake::default().read("p", json!({ "names": [] }));
        assert_eq!(suggest(&mut h, "p").unwrap(), json!([]));
    }
}
