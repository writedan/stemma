/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! One-line labels for records, as lists and collapsed fields show them.
//!
//! The host reads each record with the selection in `manifest.toml`
//! (`[[summaries]]`) and passes it here. Values arrive as stored, or as
//! `{ value, display }` when the reader asked for display; both are
//! handled. When there is nothing to show, an error tells the host to fall
//! back to the record's first identifier.

use stemma_date::{words, DateRepr};
use stemma_plugin_sdk::{Error, Result, Value};

pub fn summarize(entity: &str, obj: &Value) -> Result<String> {
    let label = match entity {
        "Person" => person(obj),
        "Place" | "Agent" | "Group" => first_text(&obj["names"]),
        "Source" => first_text(&obj["titles"]),
        "Event" => event(obj),
        _ => None,
    };
    label.filter(|l| !l.trim().is_empty()).ok_or_else(|| Error::new("nothing to show"))
}

fn list(v: &Value) -> Vec<&Value> {
    match v {
        Value::Array(a) => a.iter().collect(),
        Value::Null => Vec::new(),
        other => vec![other],
    }
}

/// A plain value as text: stored, or the display form when there is one.
fn text(v: &Value) -> Option<String> {
    let s = match v {
        Value::String(s) => s.clone(),
        Value::Object(o) => match (o.get("display"), o.get("value")) {
            (Some(Value::String(d)), _) => d.clone(),
            (_, Some(Value::String(s))) => s.clone(),
            _ => return None,
        },
        _ => return None,
    };
    let s = s.trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn first_text(values: &Value) -> Option<String> {
    list(values).into_iter().find_map(|v| text(&v["value"]))
}

fn person(obj: &Value) -> Option<String> {
    let forms: Vec<&Value> = list(&obj["names"]).into_iter().flat_map(|n| list(&n["nameForms"])).collect();
    forms.iter().find_map(|f| text(&f["fullText"])).or_else(|| forms.iter().find_map(|f| from_parts(&f["parts"])))
}

fn from_parts(parts: &Value) -> Option<String> {
    let words: Vec<String> = list(parts).into_iter().filter_map(|p| text(&p["value"])).collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// "Birth, 21 March 1900, Boston".
fn event(obj: &Value) -> Option<String> {
    let parts: Vec<String> = [choice(&obj["type"]), date(&obj["date"]["value"]), place(&obj["place"])].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

fn place(v: &Value) -> Option<String> {
    v.get("summary").and_then(Value::as_str).map(str::to_string).or_else(|| first_text(&v["names"]))
}

/// A stored date in words; text that isn't a stored date is shown as is.
pub fn date(v: &Value) -> Option<String> {
    if let Some(d) = v.get("display").and_then(Value::as_str) {
        return Some(d.to_string());
    }
    let raw = text(v)?;
    Some(DateRepr::decode_verified(&raw).map(|d| words::format(&d)).unwrap_or(raw))
}

/// A choice by its name, written as words: `FirstCommunion` → "First
/// Communion".
pub fn choice(v: &Value) -> Option<String> {
    let name = match v {
        Value::String(s) => s.clone(),
        Value::Object(o) => {
            if let Some(Value::String(d)) = o.get("display") {
                return Some(d.clone());
            }
            o.get("variant").or_else(|| o.get("value")).and_then(Value::as_str)?.to_string()
        }
        _ => return None,
    };
    Some(spaced(&name))
}

pub fn spaced(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if i > 0 && c.is_uppercase() {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use stemma_plugin_sdk::json;

    #[test]
    fn a_person_is_his_first_full_name() {
        let p = json!({ "names": [ { "nameForms": [ { "fullText": "" }, { "fullText": "John Smith" } ] }, { "nameForms": [ { "fullText": "Jack" } ] } ] });
        assert_eq!(summarize("Person", &p).unwrap(), "John Smith");
    }

    #[test]
    fn a_person_without_a_full_name_uses_its_parts() {
        let p = json!({ "names": [ { "nameForms": [ { "parts": [ { "type": "Given", "value": "Mary" }, { "type": "Surname", "value": "Jones" } ] } ] } ] });
        assert_eq!(summarize("Person", &p).unwrap(), "Mary Jones");
    }

    #[test]
    fn nothing_to_show_falls_back() {
        assert!(summarize("Person", &json!({ "names": [] })).is_err());
        assert!(summarize("Source", &json!({})).is_err());
        assert!(summarize("Name", &json!({})).is_err());
    }

    #[test]
    fn named_records_use_their_first_name() {
        let v = json!({ "names": [ { "value": "Boston" }, { "value": "Boston, Massachusetts" } ] });
        assert_eq!(summarize("Place", &v).unwrap(), "Boston");
        assert_eq!(summarize("Agent", &v).unwrap(), "Boston");
        assert_eq!(summarize("Group", &v).unwrap(), "Boston");
        assert_eq!(summarize("Source", &json!({ "titles": [ { "value": "1900 Census" } ] })).unwrap(), "1900 Census");
    }

    #[test]
    fn display_values_are_used_when_given() {
        let v = json!({ "names": [ { "value": { "value": "Koln", "display": "Köln" } } ] });
        assert_eq!(summarize("Place", &v).unwrap(), "Köln");
    }

    #[test]
    fn an_event_shows_its_type_date_and_place() {
        let e = json!({ "type": "FirstCommunion", "date": { "value": "+1900-03-21" }, "place": { "_id": "p", "summary": "Boston" } });
        assert_eq!(summarize("Event", &e).unwrap(), "First Communion, 21 March 1900, Boston");
        let e = json!({ "date": { "value": "A+1855" } });
        assert_eq!(summarize("Event", &e).unwrap(), "about 1855");
        assert!(summarize("Event", &json!({ "type": null, "date": null, "place": null })).is_err());
    }
}
