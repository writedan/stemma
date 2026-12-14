/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Who made or last changed a record, and when (the attribution hook).
//!
//! Runs after every change a person makes, directly or through a function,
//! with all of one operation's events at once. For each event it finds the
//! nearest *bearer*, a record kind that carries an `Attribution`:
//!
//! * a bearer created by the operation gets `created`, `creator`,
//!   `modified` and `contributor`;
//! * a bearer that already existed and was changed, or that holds the
//!   changed part, gets `modified` and `contributor`;
//! * deletions are ignored: the deleted parts are gone, and their owner's
//!   change is reported as its own event.
//!
//! Each bearer is written once per operation. The hook's own writes carry
//! this plugin in their chain, so they don't set it off again.
//!
//! The person is recorded as an `Agent`, found or made with an identifier
//! built from the server's address and the user's name, so every server
//! keeps its people apart and a user has one Agent on each.

use crate::host::{id_of, Host};
use std::collections::{BTreeSet, HashMap};
use stemma_plugin_sdk::{json, Event, Op, Result, Value};

/// Where a bearer keeps its `Attribution`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder {
    /// `subject.conclusion.attribution`
    Subject,
    /// `conclusion.attribution`
    Conclusion,
    /// `attribution`
    Own,
}

pub fn holder(entity: &str) -> Option<Holder> {
    match entity {
        "Person" | "Relationship" | "Event" | "Place" | "Group" => Some(Holder::Subject),
        "Name" | "Fact" | "EventRole" | "GroupRole" | "Jurisdiction" | "GroupReference" => Some(Holder::Conclusion),
        "Media" | "Artifact" | "Citation" | "Note" | "MediaReference" | "ArtifactReference" | "Source" | "Agent" => Some(Holder::Own),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bearer {
    pub id: String,
    pub entity: String,
    pub created: bool,
}

/// The bearers an operation's events touch, each once. `entity_of` names
/// the kind of a record the events don't describe (an owner further up),
/// or `None` if it isn't one of this plugin's.
pub fn bearers(events: &[Event], mut entity_of: impl FnMut(&str) -> Option<String>) -> Vec<Bearer> {
    let own = events.first().map(|e| e.plugin.clone()).unwrap_or_default();
    let mut known: HashMap<String, Option<String>> = HashMap::new();
    for e in events {
        known.insert(e.target.clone(), (e.plugin == own).then(|| e.entity.clone()));
    }
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for e in events.iter().filter(|e| e.op == Op::Create && holder(&e.entity).is_some()) {
        if seen.insert(e.target.clone()) {
            out.push(Bearer { id: e.target.clone(), entity: e.entity.clone(), created: true });
        }
    }
    for e in events.iter().filter(|e| e.op == Op::Patch) {
        let upward = std::iter::once(&e.target).chain(e.path.iter().rev());
        for id in upward {
            let entity = match known.get(id) {
                Some(k) => k.clone(),
                None => {
                    let k = entity_of(id);
                    known.insert(id.clone(), k.clone());
                    k
                }
            };
            let Some(entity) = entity else { continue };
            if holder(&entity).is_none() {
                continue;
            }
            if seen.insert(id.clone()) {
                out.push(Bearer { id: id.clone(), entity, created: false });
            }
            break;
        }
    }
    out
}

const ATTRIBUTION: &str = "attribution";

fn attribution_selection() -> Value {
    json!({ "field": ATTRIBUTION, "select": ["created", "modified", { "field": "creator", "select": [] }, { "field": "contributor", "select": [] }] })
}

fn selection(h: Holder) -> Value {
    let a = attribution_selection();
    match h {
        Holder::Subject => json!([{ "field": "subject", "select": [{ "field": "conclusion", "select": [a] }] }]),
        Holder::Conclusion => json!([{ "field": "conclusion", "select": [a] }]),
        Holder::Own => json!([a]),
    }
}

/// The node holding the attribution, from a bearer read with
/// [`selection`].
fn holding<'a>(h: Holder, v: &'a Value) -> &'a Value {
    match h {
        Holder::Subject => &v["subject"]["conclusion"],
        Holder::Conclusion => &v["conclusion"],
        Holder::Own => v,
    }
}

/// `urn:stemma:agent:<server>:<user>`, each part percent-encoded.
pub fn agent_identifier(server_url: &str, user: &str) -> String {
    format!("urn:stemma:agent:{}:{}", encode(server_url), encode(user))
}

fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The user's Agent, made if this is their first change.
pub fn agent(h: &mut dyn Host, server_url: &str, user: &str) -> Result<String> {
    let identifier = agent_identifier(server_url, user);
    if let Ok(found) = h.lookup("Agent", &identifier, &json!([])) {
        if let Some(id) = id_of(&found) {
            return Ok(id.to_string());
        }
    }
    h.create(
        "Agent",
        &json!({
            "identifiers": [ { "value": identifier } ],
            "names": [ { "value": user } ],
            "accounts": [ { "serviceHomepage": server_url, "accountName": user } ],
        }),
    )
}

fn same_ref(v: &Value, id: &str) -> bool {
    id_of(v) == Some(id)
}

/// Records `agent` and `now` on one bearer.
fn stamp(h: &mut dyn Host, b: &Bearer, agent: &str, now: i64) -> Result<()> {
    let Some(kind) = holder(&b.entity) else { return Ok(()) };
    let Ok(read) = h.query(&b.id, &selection(kind)) else { return Ok(()) };
    let node = holding(kind, &read);
    let Some(node_id) = id_of(node).map(str::to_string) else { return Ok(()) };
    let current = &node[ATTRIBUTION];
    let Some(attr) = id_of(current).map(str::to_string) else {
        let mut fresh = json!({ "modified": now, "contributor": { "_id": agent } });
        if b.created {
            fresh["created"] = json!(now);
            fresh["creator"] = json!({ "_id": agent });
        }
        return h.patch(&node_id, ATTRIBUTION, &json!({ "set": fresh }));
    };
    h.patch(&attr, "modified", &json!({ "set": now }))?;
    if !same_ref(&current["contributor"], agent) {
        h.patch(&attr, "contributor", &json!({ "set": { "_id": agent } }))?;
    }
    if b.created {
        h.patch(&attr, "created", &json!({ "set": now }))?;
        if !same_ref(&current["creator"], agent) {
            h.patch(&attr, "creator", &json!({ "set": { "_id": agent } }))?;
        }
    }
    Ok(())
}

/// The hook: stamps every bearer the events touch.
pub fn run(h: &mut dyn Host, events: &[Event]) -> Result<()> {
    let own = events.first().map(|e| e.plugin.clone()).unwrap_or_default();
    let found = {
        let mut entity_of = |id: &str| -> Option<String> {
            let v = h.query(id, &json!([])).ok()?;
            (v["_plugin"].as_str() == Some(own.as_str())).then(|| v["_entity"].as_str().map(str::to_string)).flatten()
        };
        bearers(events, &mut entity_of)
    };
    if found.is_empty() {
        return Ok(());
    }
    let first = &events[0];
    let agent = agent(h, &first.ctx.server_url, &first.user)?;
    let now = first.ctx.now_ms;
    for b in &found {
        stamp(h, b, &agent, now)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::fake::Fake;
    use stemma_plugin_sdk::{CallContext, Origin};

    const SD: &str = "github.com/writedan/stemma-default";

    fn evt(op: Op, target: &str, entity: &str, path: &[&str], field: Option<&str>) -> Event {
        Event {
            op,
            origin: Origin::User,
            user: "local".into(),
            acting_plugin: None,
            ctx: CallContext { now_ms: 1000, server_url: "http://localhost:3000".into(), seed: 1 },
            target: target.into(),
            plugin: SD.into(),
            entity: entity.into(),
            scheme: 1,
            root: path.first().copied().unwrap_or(target).into(),
            path: path.iter().map(|p| p.to_string()).collect(),
            owner_field: None,
            field: field.map(str::to_string),
            old: None,
            new: None,
        }
    }

    fn kinds(m: &[(&str, &str)]) -> impl FnMut(&str) -> Option<String> {
        let m: HashMap<String, String> = m.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        move |id: &str| m.get(id).cloned()
    }

    fn ids(b: &[Bearer]) -> Vec<(&str, bool)> {
        b.iter().map(|b| (b.id.as_str(), b.created)).collect()
    }

    #[test]
    fn a_name_form_edit_is_the_names() {
        let e = evt(Op::Patch, "form", "NameForm", &["person", "name"], Some("fullText"));
        let found = bearers(&[e], kinds(&[("person", "Person"), ("name", "Name")]));
        assert_eq!(ids(&found), [("name", false)]);
    }

    #[test]
    fn adding_a_name_is_the_persons_and_creates_the_names() {
        let events = [
            evt(Op::Create, "name", "Name", &["person"], None),
            evt(Op::Create, "concl", "Conclusion", &["person", "name"], None),
            evt(Op::Patch, "name", "Name", &["person"], Some("conclusion")),
            evt(Op::Patch, "person", "Person", &[], Some("names")),
        ];
        let found = bearers(&events, kinds(&[]));
        assert_eq!(ids(&found), [("name", true), ("person", false)]);
    }

    #[test]
    fn a_new_person_with_three_names_stamps_each_once() {
        let mut events = vec![evt(Op::Create, "p", "Person", &[], None), evt(Op::Create, "s", "Subject", &["p"], None)];
        for n in ["n1", "n2", "n3"] {
            events.push(evt(Op::Create, n, "Name", &["p"], None));
            events.push(evt(Op::Patch, "p", "Person", &[], Some("names")));
            events.push(evt(Op::Patch, n, "Name", &["p"], Some("conclusion")));
        }
        events.push(evt(Op::Patch, "s", "Subject", &["p"], Some("conclusion")));
        let found = bearers(&events, kinds(&[]));
        assert_eq!(ids(&found), [("p", true), ("n1", true), ("n2", true), ("n3", true)]);
    }

    #[test]
    fn deleting_a_fact_is_the_persons() {
        let events = [evt(Op::Patch, "p", "Person", &[], Some("facts")), evt(Op::Delete, "f", "Fact", &["p"], None)];
        assert_eq!(ids(&bearers(&events, kinds(&[]))), [("p", false)]);
    }

    #[test]
    fn an_event_role_edit_is_the_roles() {
        let e = evt(Op::Patch, "tv", "TextValue", &["p", "role"], Some("value"));
        let found = bearers(&[e], kinds(&[("p", "Person"), ("role", "EventRole")]));
        assert_eq!(ids(&found), [("role", false)]);
    }

    #[test]
    fn owners_of_other_plugins_are_passed_over() {
        let e = evt(Op::Patch, "form", "NameForm", &["memo", "name"], Some("fullText"));
        let found = bearers(&[e], kinds(&[("name", "Name")]));
        assert_eq!(ids(&found), [("name", false)]);
        let e = evt(Op::Patch, "tag", "Tag", &["memo"], Some("label"));
        assert!(bearers(&[e], kinds(&[])).is_empty());
    }

    #[test]
    fn agent_identifiers_are_encoded() {
        assert_eq!(agent_identifier("http://localhost:3000", "Dan W"), "urn:stemma:agent:http%3A%2F%2Flocalhost%3A3000:Dan%20W");
    }

    #[test]
    fn a_new_bearer_gets_a_whole_attribution_and_a_new_agent() {
        let mut h = Fake::default().read("p", json!({ "_id": "p", "subject": { "_id": "s", "conclusion": { "_id": "c", "attribution": null } } }));
        run(&mut h, &[evt(Op::Create, "p", "Person", &[], None)]).unwrap();
        let w = h.writes();
        assert!(w[0].starts_with("create Agent"), "{w:?}");
        assert!(w[0].contains("\"accountName\":\"local\""), "{w:?}");
        assert_eq!(w[1], r#"patch c attribution {"set":{"contributor":{"_id":"new-1"},"created":1000,"creator":{"_id":"new-1"},"modified":1000}}"#);
        assert_eq!(w.len(), 2);
    }

    #[test]
    fn a_changed_bearer_keeps_an_unchanged_contributor() {
        let mut h = Fake::default().read(
            "n",
            json!({ "_id": "n", "conclusion": { "_id": "c", "attribution": { "_id": "a", "contributor": { "_id": "agent" }, "creator": { "_id": "someone" } } } }),
        );
        h.lookups.push(("urn:stemma:agent:http%3A%2F%2Flocalhost%3A3000:local".into(), json!({ "_id": "agent" })));
        run(&mut h, &[evt(Op::Patch, "n", "Name", &["p"], Some("type"))]).unwrap();
        assert_eq!(h.writes(), [r#"patch a modified {"set":1000}"#]);
    }

    #[test]
    fn nothing_to_stamp_makes_no_agent() {
        let mut h = Fake::default();
        run(&mut h, &[evt(Op::Delete, "f", "Fact", &["p"], None)]).unwrap();
        assert!(h.calls.is_empty());
    }
}
