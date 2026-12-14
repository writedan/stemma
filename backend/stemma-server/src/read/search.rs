/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Searching (3b, D3, D20) over the search keys the write path keeps (2j).
//!
//! A request is `{ filter?, sort?, limit?, cursor?, select? }`:
//!
//! * `filter` is a key condition, or `{ "and": [...] }`, `{ "or": [...] }`,
//!   `{ "not": ... }`. A key condition names one of the entity's search
//!   keys and one test:
//!   - `{ "key": "name", "eq": "Müller" }`, matching regardless of accents
//!     and case; with `"lang": "tr"`, matching by that language's own
//!     rules instead (against records that say they are in it);
//!   - `{ "key": "name", "prefix": "Mül" }`, the same but for the start;
//!   - `{ "key": "birth", "overlaps": { "from": "1850", "to": "1860" } }`,
//!     records with one date that overlaps that time (either end may be
//!     left out). `eq` on a date means "overlaps that date";
//!   - `{ "key": "death", "exists": true }`.
//!
//!   Values are what a person would type (`"c. 1855"`), or stored values.
//!   `eq` on a choice also matches the choices inside it, if it is a group.
//! * `sort` is `{ "key": "birth", "order": "asc" | "desc" }`. A record with
//!   several values sorts by its smallest going up and its largest going
//!   down; records without the key come last. Without a sort, records come
//!   in the order they were created.
//! * `limit` is at most 500 (default 50). `next`, in the response, is the
//!   cursor for the following page; paging is by `(sort value, _id)`, so
//!   records added or changed meanwhile never make a page repeat or skip
//!   records whose place in the order didn't change.
//!
//! The response is `{ items: [ { _id, summary, ...selected } ], next }`.

use super::render;
use super::summary::summaries;
use super::ReadCtx;
use crate::scalars::{HostScalar, KeyConfig};
use crate::schema::{self, FieldTarget, PluginId, Selection};
use crate::write::nodes::NodeRec;
use crate::write::{ObjId, WriteError};
use base64::Engine;
use query_builder::query;
use query_builder::values::{PropertyValue, RowValue};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value as Json};
use uuid::Uuid;

pub const MAX_LIMIT: i64 = 500;
pub const DEFAULT_LIMIT: i64 = 50;

/// Sorts after every key; records missing the sort key go last going up.
const LAST: &str = "\u{FFFF}";

fn invalid(m: impl Into<String>) -> WriteError {
    WriteError::Invalid(m.into())
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    #[serde(default)]
    pub filter: Option<Json>,
    #[serde(default)]
    pub sort: Option<Json>,
    #[serde(default)]
    pub limit: Option<i64>,
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub select: Selection,
}

/// What a search key holds, which decides the tests it allows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyKind {
    Host(HostScalar),
    Choice { plugin: PluginId, name: String, version: i64 },
    /// A plugin's own scalar, whose keys the plugin makes.
    Plugin { plugin: PluginId, name: String, version: i64 },
}

/// The keys a plugin made for the values a filter compares with, by
/// `(key, value as JSON, lang)`.
pub type PluginValues = std::collections::HashMap<(String, String, Option<String>), Vec<String>>;

fn filter_values<'a>(j: &'a Json, out: &mut Vec<(&'a str, &'a Json, Option<&'a str>)>) {
    let Some(obj) = j.as_object() else { return };
    for word in ["and", "or"] {
        if let Some(Json::Array(parts)) = obj.get(word) {
            for p in parts {
                filter_values(p, out);
            }
        }
    }
    if let Some(inner) = obj.get("not") {
        filter_values(inner, out);
    }
    let Some(key) = obj.get("key").and_then(Json::as_str) else { return };
    let lang = obj.get("lang").and_then(Json::as_str);
    for t in ["eq", "prefix"] {
        if let Some(v) = obj.get(t) {
            out.push((key, v, lang));
        }
    }
    if let Some(Json::Object(o)) = obj.get("overlaps") {
        for end in ["from", "to"] {
            if let Some(v) = o.get(end).filter(|v| !v.is_null()) {
                out.push((key, v, None));
            }
        }
    }
}

/// Asks plugins for the keys of every value `filter` compares with a
/// plugin's scalar. Typed input is read by the plugin first.
pub async fn plugin_values(filter: Option<&Json>, keys: &[(String, KeyKind)], session: &std::sync::Arc<crate::plugins::runtime::Session>) -> Result<PluginValues, WriteError> {
    let mut out = PluginValues::new();
    let Some(f) = filter else { return Ok(out) };
    let mut wanted = Vec::new();
    filter_values(f, &mut wanted);
    for (key, v, lang) in wanted {
        let Some((_, KeyKind::Plugin { plugin, name, version })) = keys.iter().find(|(k, _)| k == key) else { continue };
        let stored = match v {
            Json::String(text) => match crate::plugins::scalars::parse_named(session, plugin, name, *version, text, "en").await? {
                Ok(parsed) => parsed,
                Err(_) => v.clone(),
            },
            other => other.clone(),
        };
        let ks = crate::plugins::scalars::index_keys(session, plugin, name, *version, &[stored], lang).await?;
        out.insert((key.to_string(), v.to_string(), lang.map(str::to_string)), ks.into_iter().next().unwrap_or_default());
    }
    Ok(out)
}

/// The search keys `plugin` declares on `entity` at `scheme`, with what
/// each holds.
pub fn keys(plugin: &PluginId, entity: &str, scheme: i64) -> Result<Vec<(String, KeyKind)>, WriteError> {
    let mut out = Vec::new();
    for k in schema::searches(plugin, entity, scheme)? {
        let (mut p, mut e, mut v) = (plugin.clone(), entity.to_string(), scheme);
        let mut kind = None;
        for (i, hop) in k.path.iter().enumerate() {
            let def = schema::entity_fields(&p, &e, v)?
                .into_iter()
                .find(|f| f.name == hop.field)
                .ok_or_else(|| WriteError::Database(anyhow::anyhow!("search key {} names a missing field", k.name)))?;
            let last = i + 1 == k.path.len();
            match (def.target, last) {
                (FieldTarget::Entity { plugin, name, version }, false) => (p, e, v) = (plugin, name, version),
                (t @ FieldTarget::Scalar { .. }, true) => {
                    kind = Some(match (t.host_scalar(), &t) {
                        (Some(h), _) => KeyKind::Host(h),
                        (None, FieldTarget::Scalar { plugin, name, version, .. }) => {
                            KeyKind::Plugin { plugin: plugin.clone(), name: name.clone(), version: *version }
                        }
                        _ => unreachable!(),
                    });
                }
                (FieldTarget::Type { plugin, name, version }, true) => kind = Some(KeyKind::Choice { plugin, name, version }),
                _ => return Err(WriteError::Database(anyhow::anyhow!("search key {} has a path that can't be followed", k.name))),
            }
        }
        if let Some(kind) = kind {
            out.push((k.name, kind));
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Test {
    Eq { value: String, lang: bool },
    In(Vec<String>),
    Prefix { value: String, lang: bool },
    Overlaps { from: Option<String>, to: Option<String> },
    Exists(bool),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Filter {
    Key { key: String, test: Test },
    And(Vec<Filter>),
    Or(Vec<Filter>),
    Not(Box<Filter>),
}

/// Reads and checks a filter, turning every value into the key it is
/// compared with.
pub fn parse_filter(j: &Json, keys: &[(String, KeyKind)], entity: &str, config: &KeyConfig) -> Result<Filter, WriteError> {
    parse_filter_with(j, keys, entity, config, &PluginValues::new())
}

/// As [`parse_filter`], with the keys plugins made for its values.
pub fn parse_filter_with(j: &Json, keys: &[(String, KeyKind)], entity: &str, config: &KeyConfig, pv: &PluginValues) -> Result<Filter, WriteError> {
    let obj = j.as_object().ok_or_else(|| invalid("Each part of a search should be a set of fields, like {\"key\": \"name\", \"eq\": \"Smith\"}."))?;
    for (word, make) in [("and", Filter::And as fn(Vec<Filter>) -> Filter), ("or", Filter::Or)] {
        if let Some(parts) = obj.get(word) {
            if obj.len() != 1 {
                return Err(invalid(format!("\"{word}\" should be on its own, with a list of conditions.")));
            }
            let parts = parts.as_array().filter(|a| !a.is_empty()).ok_or_else(|| invalid(format!("\"{word}\" needs a list of at least one condition.")))?;
            return Ok(make(parts.iter().map(|p| parse_filter_with(p, keys, entity, config, pv)).collect::<Result<_, _>>()?));
        }
    }
    if let Some(inner) = obj.get("not") {
        if obj.len() != 1 {
            return Err(invalid("\"not\" should be on its own, with one condition."));
        }
        return Ok(Filter::Not(Box::new(parse_filter_with(inner, keys, entity, config, pv)?)));
    }
    let key = obj
        .get("key")
        .and_then(Json::as_str)
        .ok_or_else(|| invalid("Each condition needs a \"key\" saying what to search by, or \"and\", \"or\" or \"not\"."))?;
    let kind = keys.iter().find(|(k, _)| k == key).map(|(_, kind)| kind.clone()).ok_or_else(|| {
        let names: Vec<&str> = keys.iter().map(|(k, _)| k.as_str()).collect();
        invalid(format!("A {entity} can't be searched by \"{key}\". It can be searched by: {}.", names.join(", ")))
    })?;
    let lang = obj.get("lang").map(|l| l.as_str().map(str::to_string).ok_or_else(|| invalid("\"lang\" should be a language code, like \"de\".")));
    let lang = lang.transpose()?;
    let tests: Vec<&str> = ["eq", "prefix", "overlaps", "exists"].into_iter().filter(|t| obj.contains_key(*t)).collect();
    let [test] = tests.as_slice() else {
        return Err(invalid(format!(
            "The condition on \"{key}\" needs exactly one of \"eq\", \"prefix\", \"overlaps\" or \"exists\"."
        )));
    };
    for k in obj.keys() {
        if !["key", "lang", test].contains(&k.as_str()) {
            return Err(invalid(format!("The condition on \"{key}\" has \"{k}\", which isn't understood here.")));
        }
    }
    let arg = &obj[*test];
    let test = match &kind {
        KeyKind::Plugin { .. } => plugin_test(test, arg, lang.as_deref(), key, pv)?,
        _ => make_test(test, arg, &kind, lang.as_deref(), key, config)?,
    };
    Ok(Filter::Key { key: key.to_string(), test })
}

fn plugin_test(test: &str, arg: &Json, lang: Option<&str>, key: &str, pv: &PluginValues) -> Result<Test, WriteError> {
    let keys_of = |v: &Json, lang: Option<&str>| -> Result<&Vec<String>, WriteError> {
        pv.get(&(key.to_string(), v.to_string(), lang.map(str::to_string)))
            .filter(|k| !k.is_empty())
            .ok_or_else(|| invalid(format!("\"{key}\": that value can't be searched for.")))
    };
    match test {
        "exists" => arg.as_bool().map(Test::Exists).ok_or_else(|| invalid("\"exists\" should be true or false.")),
        "eq" | "prefix" => {
            let ks = keys_of(arg, lang)?;
            let value = match (lang, ks.as_slice()) {
                (Some(_), [_, language]) => language.clone(),
                (None, [start, end]) if test == "eq" => return Ok(Test::Overlaps { from: Some(start.clone()), to: Some(end.clone()) }),
                (_, [first, ..]) => first.clone(),
                _ => return Err(invalid(format!("\"{key}\": that value can't be searched for."))),
            };
            let lang = lang.is_some();
            Ok(if test == "eq" { Test::Eq { value, lang } } else { Test::Prefix { value, lang } })
        }
        "overlaps" => {
            let Json::Object(o) = arg else {
                return Err(invalid("\"overlaps\" should be like {\"from\": \"1850\", \"to\": \"1860\"}."));
            };
            let from = match o.get("from").filter(|v| !v.is_null()) {
                Some(v) => keys_of(v, None)?.first().cloned(),
                None => None,
            };
            let to = match o.get("to").filter(|v| !v.is_null()) {
                Some(v) => keys_of(v, None)?.last().cloned(),
                None => None,
            };
            Ok(Test::Overlaps { from, to })
        }
        _ => unreachable!(),
    }
}

fn typed(h: HostScalar, v: &Json) -> Result<Json, String> {
    match v {
        Json::String(s) => match h.parse(s, "en") {
            Ok(p) => Ok(p),
            Err(e) => h.validate(v).map_err(|_| e.message),
        },
        other => h.validate(other).map_err(|e| e.message),
    }
}

fn host_keys(h: HostScalar, v: &Json, lang: Option<&str>, key: &str, config: &KeyConfig) -> Result<Vec<String>, WriteError> {
    let bad = |m: String| invalid(format!("\"{key}\": {m}"));
    let value = typed(h, v).map_err(bad)?;
    h.index_key(&value, lang, config).map_err(|e| bad(e.message))
}

fn date_span(v: &Json, key: &str, config: &KeyConfig) -> Result<(String, String), WriteError> {
    match host_keys(HostScalar::Date, v, None, key, config)?.as_slice() {
        [start, end] => Ok((start.clone(), end.clone())),
        _ => Err(invalid(format!("\"{key}\": a date that is completely unknown can't be searched for."))),
    }
}

fn make_test(test: &str, arg: &Json, kind: &KeyKind, lang: Option<&str>, key: &str, config: &KeyConfig) -> Result<Test, WriteError> {
    let h = match kind {
        KeyKind::Plugin { .. } => return Err(invalid(format!("\"{key}\" can't be searched this way."))),
        KeyKind::Choice { plugin, name, version } => {
            return match (test, arg) {
                ("eq", Json::String(v)) if lang.is_none() => Ok(Test::In(schema::variant_names_under(plugin, name, v, *version)?)),
                ("exists", Json::Bool(b)) => Ok(Test::Exists(*b)),
                ("eq", _) => Err(invalid(format!("\"{key}\" is a choice; give its name, like \"Birth\"."))),
                _ => Err(invalid(format!("\"{key}\" is a choice, so it can only be matched with \"eq\" or \"exists\"."))),
            };
        }
        KeyKind::Host(h) => *h,
    };
    if lang.is_some() && h != HostScalar::String {
        return Err(invalid(format!("\"lang\" only applies to text, and \"{key}\" isn't text.")));
    }
    match test {
        "exists" => arg.as_bool().map(Test::Exists).ok_or_else(|| invalid("\"exists\" should be true or false.")),
        "overlaps" | "eq" if h == HostScalar::Date => {
            let (from, to) = match (test, arg) {
                ("eq", v) => {
                    let (s, e) = date_span(v, key, config)?;
                    (Some(s), Some(e))
                }
                (_, Json::Object(o)) => {
                    if let Some(k) = o.keys().find(|k| *k != "from" && *k != "to") {
                        return Err(invalid(format!("\"overlaps\" takes \"from\" and \"to\", not \"{k}\".")));
                    }
                    let end = |k: &str, start: bool| -> Result<Option<String>, WriteError> {
                        match o.get(k) {
                            None | Some(Json::Null) => Ok(None),
                            Some(v) => date_span(v, key, config).map(|(s, e)| Some(if start { s } else { e })),
                        }
                    };
                    (end("from", true)?, end("to", false)?)
                }
                _ => return Err(invalid("\"overlaps\" should be like {\"from\": \"1850\", \"to\": \"1860\"}.")),
            };
            if let (Some(f), Some(t)) = (&from, &to)
                && f > t
            {
                return Err(invalid(format!("\"{key}\": the start of that time comes after its end.")));
            }
            Ok(Test::Overlaps { from, to })
        }
        "overlaps" => Err(invalid(format!("\"overlaps\" is for dates, and \"{key}\" isn't a date."))),
        "prefix" if h == HostScalar::Date => Err(invalid(format!("\"{key}\" is a date; use \"overlaps\" to search a time."))),
        "eq" | "prefix" => {
            let ks = host_keys(h, arg, lang, key, config)?;
            let value = match (lang, ks.as_slice()) {
                (Some(_), [_, language]) => language.clone(),
                (_, [neutral, ..]) => neutral.clone(),
                _ => return Err(invalid(format!("\"{key}\": that value can't be searched for."))),
            };
            let lang = lang.is_some();
            Ok(if test == "eq" { Test::Eq { value, lang } } else { Test::Prefix { value, lang } })
        }
        _ => unreachable!(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Asc,
    Desc,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sort {
    pub key: String,
    pub order: Order,
    pub date: bool,
}

pub fn parse_sort(j: &Json, keys: &[(String, KeyKind)], entity: &str) -> Result<Sort, WriteError> {
    let (key, order) = match j {
        Json::String(k) => (k.as_str(), "asc"),
        Json::Object(o) => {
            if let Some(k) = o.keys().find(|k| *k != "key" && *k != "order") {
                return Err(invalid(format!("\"sort\" takes \"key\" and \"order\", not \"{k}\".")));
            }
            let key = o.get("key").and_then(Json::as_str).ok_or_else(|| invalid("\"sort\" needs a \"key\"."))?;
            (key, o.get("order").and_then(Json::as_str).unwrap_or("asc"))
        }
        _ => return Err(invalid("\"sort\" should be like {\"key\": \"birth\", \"order\": \"asc\"}.")),
    };
    let order = match order {
        "asc" => Order::Asc,
        "desc" => Order::Desc,
        other => return Err(invalid(format!("\"{other}\" isn't an order; use \"asc\" or \"desc\"."))),
    };
    let kind = keys.iter().find(|(k, _)| k == key).map(|(_, kind)| kind).ok_or_else(|| {
        let names: Vec<&str> = keys.iter().map(|(k, _)| k.as_str()).collect();
        invalid(format!("A {entity} can't be sorted by \"{key}\". It can be sorted by: {}.", names.join(", ")))
    })?;
    Ok(Sort { key: key.to_string(), order, date: *kind == KeyKind::Host(HostScalar::Date) })
}

/// Where a page ends: the last record's sort value and `_id`, and the sort
/// it belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    #[serde(rename = "k")]
    pub key: Option<String>,
    #[serde(rename = "d")]
    pub desc: bool,
    #[serde(rename = "v")]
    pub value: Option<String>,
    pub id: Uuid,
}

impl Cursor {
    pub fn encode(&self) -> String {
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(serde_json::to_vec(self).unwrap_or_default())
    }

    pub fn decode(s: &str) -> Result<Cursor, WriteError> {
        let bad = || invalid("That page marker isn't valid. Start the search again from the first page.");
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s.trim()).map_err(|_| bad())?;
        serde_json::from_slice(&bytes).map_err(|_| bad())
    }
}

/// A search, compiled to one statement.
#[derive(Debug, Clone)]
pub struct Plan {
    pub cypher: String,
    pub params: Vec<(String, PropertyValue)>,
    pub sorted: bool,
}

struct Builder {
    params: Vec<(String, PropertyValue)>,
    n: usize,
}

impl Builder {
    fn param(&mut self, v: PropertyValue) -> String {
        let name = format!("p{}", self.params.len());
        self.params.push((name.clone(), v));
        format!("${name}")
    }

    fn cond(&mut self, s: &str, test: &Test) -> String {
        let prop = |lang: bool| if lang { "vl" } else { "v" };
        match test {
            Test::Eq { value, lang } => format!("{s}.{} = {}", prop(*lang), self.param(value.as_str().into())),
            Test::Prefix { value, lang } => format!("{s}.{} STARTS WITH {}", prop(*lang), self.param(value.as_str().into())),
            Test::In(names) => format!("{s}.v IN {}", self.param(PropertyValue::StringArray(names.clone()))),
            Test::Overlaps { from, to } => {
                let mut parts = Vec::new();
                if let Some(t) = to {
                    parts.push(format!("{s}.v <= {}", self.param(t.as_str().into())));
                }
                if let Some(f) = from {
                    parts.push(format!("{s}.v2 >= {}", self.param(f.as_str().into())));
                }
                if parts.is_empty() {
                    parts.push(format!("{s}.v2 IS NOT NULL"));
                }
                parts.join(" AND ")
            }
            Test::Exists(_) => String::new(),
        }
    }

    fn key_node(&mut self, var: &str, key: &str) -> String {
        format!("({var}:SearchKey {{_plugin: $plugin, _entity: $entity, key: {}}})", self.param(key.into()))
    }

    fn filter(&mut self, f: &Filter) -> String {
        match f {
            Filter::And(parts) => format!("({})", parts.iter().map(|p| self.filter(p)).collect::<Vec<_>>().join(" AND ")),
            Filter::Or(parts) => format!("({})", parts.iter().map(|p| self.filter(p)).collect::<Vec<_>>().join(" OR ")),
            Filter::Not(inner) => format!("NOT ({})", self.filter(inner)),
            Filter::Key { key, test } => {
                let var = format!("s{}", self.n);
                self.n += 1;
                let node = self.key_node(&var, key);
                let cond = self.cond(&var, test);
                let body = if cond.is_empty() {
                    format!("EXISTS {{ MATCH {node}-[:OF]->(n) }}")
                } else {
                    format!("EXISTS {{ MATCH {node}-[:OF]->(n) WHERE {cond} }}")
                };
                match test {
                    Test::Exists(false) => format!("NOT {body}"),
                    _ => body,
                }
            }
        }
    }
}

/// A condition every match must meet, that can find the matches by itself
/// through the search-key index.
fn driver(f: &Filter) -> Option<(&str, &Test)> {
    match f {
        Filter::Key { key, test } if !matches!(test, Test::Exists(_)) => Some((key, test)),
        Filter::And(parts) => parts.iter().find_map(driver),
        _ => None,
    }
}

/// Builds the statement for a search. `limit` rows are fetched; callers
/// ask for one more than a page to learn whether there is another.
pub fn plan(filter: Option<&Filter>, sort: Option<&Sort>, cursor: Option<&Cursor>, limit: i64) -> Plan {
    let mut b = Builder { params: Vec::new(), n: 0 };
    let mut cy = String::new();
    let mut wheres: Vec<String> = Vec::new();
    match filter.and_then(driver) {
        Some((key, test)) => {
            let node = b.key_node("d", key);
            let cond = b.cond("d", test);
            cy.push_str(&format!("MATCH {node} WHERE {cond} MATCH (d)-[:OF]->(n:Obj {{_root: true}}) WITH DISTINCT n"));
        }
        None => cy.push_str("MATCH (n:Obj {_plugin: $plugin, _entity: $entity, _root: true})"),
    }
    if let Some(f) = filter {
        wheres.push(b.filter(f));
    }
    let sorted = sort.is_some();
    match sort {
        None => {
            if let Some(c) = cursor {
                wheres.push(format!("n._id > {}", b.param(c.id.to_string().into())));
            }
            if !wheres.is_empty() {
                cy.push_str(&format!(" WHERE {}", wheres.join(" AND ")));
            }
            cy.push_str(&format!(" RETURN n ORDER BY n._id LIMIT {}", b.param(limit.into())));
        }
        Some(s) => {
            if !wheres.is_empty() {
                cy.push_str(&format!(" WHERE {}", wheres.join(" AND ")));
            }
            let (agg, prop, missing, cmp, dir) = match (s.order, s.date) {
                (Order::Asc, _) => ("min", "v", LAST, ">", ""),
                (Order::Desc, true) => ("max", "v2", "", "<", " DESC"),
                (Order::Desc, false) => ("max", "v", "", "<", " DESC"),
            };
            let node = b.key_node("t", &s.key);
            let missing = b.param(missing.into());
            cy.push_str(&format!(
                " OPTIONAL MATCH {node}-[:OF]->(n) WITH n, {agg}(t.{prop}) AS m WITH n, coalesce(m, {missing}) AS sv"
            ));
            if let Some(c) = cursor {
                let cv = b.param(c.value.clone().unwrap_or_default().into());
                let cid = b.param(c.id.to_string().into());
                cy.push_str(&format!(" WHERE sv {cmp} {cv} OR (sv = {cv} AND n._id {cmp} {cid})"));
            }
            cy.push_str(&format!(" RETURN n, sv ORDER BY sv{dir}, n._id{dir} LIMIT {}", b.param(limit.into())));
        }
    }
    Plan { cypher: cy, params: b.params, sorted }
}

/// Runs a search for `plugin`'s `entity`.
pub async fn search(rc: &mut ReadCtx, plugin: &PluginId, entity: &str, req: &Request) -> Result<Json, WriteError> {
    let scheme = schema::current_version(plugin).map_err(|e| WriteError::NotFound(format!("{e:#}")))?;
    if !schema::entity_exists(plugin, entity, scheme)? {
        return Err(WriteError::NotFound(format!("'{entity}' isn't a kind of record that '{plugin}' knows about.")));
    }
    if !schema::is_identifiable(plugin, entity, scheme)? {
        return Err(invalid(format!("A {entity} is part of another record, so it can't be searched for on its own.")));
    }
    let limit = req.limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(invalid(format!("A page can hold between 1 and {MAX_LIMIT} records.")));
    }
    if schema::selection_depth(&req.select) > super::MAX_DEPTH {
        return Err(invalid(format!("That selection goes more than {} levels deep.", super::MAX_DEPTH)));
    }
    schema::check_selection(plugin, entity, None, scheme, &req.select).map_err(|e| invalid(format!("{e:#}")))?;
    let keys = keys(plugin, entity, scheme)?;
    let config = KeyConfig::from_env();
    let session = rc.session.clone();
    let pv = plugin_values(req.filter.as_ref(), &keys, &session).await?;
    let filter = req.filter.as_ref().map(|f| parse_filter_with(f, &keys, entity, &config, &pv)).transpose()?;
    let sort = req.sort.as_ref().map(|s| parse_sort(s, &keys, entity)).transpose()?;
    let cursor = req.cursor.as_deref().map(Cursor::decode).transpose()?;
    if let Some(c) = &cursor {
        let same = c.key == sort.as_ref().map(|s| s.key.clone()) && c.desc == sort.as_ref().is_some_and(|s| s.order == Order::Desc);
        if !same {
            return Err(invalid("That page marker belongs to a search sorted differently. Start again from the first page."));
        }
    }

    let p = plan(filter.as_ref(), sort.as_ref(), cursor.as_ref(), limit + 1);
    let mut q = query!(p.cypher.clone()).param("plugin", plugin.as_str()).param("entity", entity);
    for (k, v) in p.params {
        q = q.param(&k, v);
    }
    let rows = rc.read(q).await?.rows;
    let mut found: Vec<(NodeRec, Option<String>)> = Vec::new();
    for row in &rows {
        let Some(RowValue::Node(n)) = row.columns.get("n") else { continue };
        let sv = match row.columns.get("sv") {
            Some(RowValue::Scalar(PropertyValue::String(s))) => Some(s.clone()),
            _ => None,
        };
        found.push((NodeRec::from_node(n)?, sv));
    }
    let more = found.len() as i64 > limit;
    found.truncate(limit as usize);
    let next = match (more, found.last()) {
        (true, Some((n, sv))) => Some(
            Cursor {
                key: sort.as_ref().map(|s| s.key.clone()),
                desc: sort.as_ref().is_some_and(|s| s.order == Order::Desc),
                value: if p.sorted { sv.clone() } else { None },
                id: n.id,
            }
            .encode(),
        ),
        _ => None,
    };

    let nodes: Vec<NodeRec> = found.into_iter().map(|(n, _)| n).collect();
    let refs: Vec<&NodeRec> = nodes.iter().collect();
    let labels = summaries(rc, &refs).await?;
    let rendered = render::render(rc, &nodes, &req.select).await?;
    let items: Vec<Json> = nodes
        .iter()
        .zip(rendered)
        .map(|(n, r)| {
            let mut m: Map<String, Json> = match r {
                Json::Object(m) => m,
                _ => Map::new(),
            };
            m.insert("summary".into(), json!(labels.get(&n.id).cloned().unwrap_or_else(|| n.id.to_string())));
            Json::Object(m)
        })
        .collect();
    Ok(json!({ "items": items, "next": next }))
}

/// The `_id`s a search returned, in order, for tests and callers that only
/// need those.
pub fn ids_of(page: &Json) -> Vec<ObjId> {
    page["items"]
        .as_array()
        .map(|a| a.iter().filter_map(|i| i["_id"].as_str().and_then(|s| Uuid::parse_str(s).ok())).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::write::search::tests::load_default;

    fn person_keys() -> Vec<(String, KeyKind)> {
        let gx = load_default();
        keys(&gx, "Person", 1).unwrap()
    }

    fn parse(j: Json) -> Result<Filter, WriteError> {
        parse_filter(&j, &person_keys(), "Person", &KeyConfig::default())
    }

    fn span(input: &str) -> (String, String) {
        let v = HostScalar::Date.parse(input, "en").unwrap();
        let k = HostScalar::Date.index_key(&v, None, &KeyConfig::default()).unwrap();
        (k[0].clone(), k[1].clone())
    }

    #[test]
    fn keys_know_what_they_hold() {
        let k = person_keys();
        assert_eq!(k[0], ("name".to_string(), KeyKind::Host(HostScalar::String)));
        assert_eq!(k[1], ("birth".to_string(), KeyKind::Host(HostScalar::Date)));
        let gx = load_default();
        let ev = keys(&gx, "Event", 1).unwrap();
        assert!(matches!(&ev.iter().find(|(n, _)| n == "type").unwrap().1, KeyKind::Choice { name, .. } if name == "EventType"));
    }

    #[test]
    fn text_is_matched_without_accents_or_case() {
        assert_eq!(parse(json!({ "key": "name", "eq": "Müller" })).unwrap(), Filter::Key {
            key: "name".into(),
            test: Test::Eq { value: "muller".into(), lang: false }
        });
        assert_eq!(parse(json!({ "key": "name", "eq": "İstanbul" })).unwrap(), parse(json!({ "key": "name", "eq": "istanbul" })).unwrap());
        let Filter::Key { test: Test::Eq { value, lang: true }, .. } = parse(json!({ "key": "name", "eq": "istanbul", "lang": "tr" })).unwrap() else {
            panic!()
        };
        assert_eq!(value, crate::scalars::text::language_key("İstanbul", "tr"));
        assert!(matches!(parse(json!({ "key": "name", "prefix": "MÜL" })).unwrap(), Filter::Key { test: Test::Prefix { ref value, .. }, .. } if value == "mul"));
    }

    #[test]
    fn dates_are_spans() {
        let Filter::Key { test: Test::Overlaps { from, to }, .. } =
            parse(json!({ "key": "birth", "overlaps": { "from": "1850", "to": "1860" } })).unwrap()
        else {
            panic!()
        };
        assert_eq!(from, Some(span("1850").0));
        assert_eq!(to, Some(span("1860").1));
        let Filter::Key { test: Test::Overlaps { from, to }, .. } = parse(json!({ "key": "birth", "eq": "c. 1855" })).unwrap() else { panic!() };
        assert_eq!((from.unwrap(), to.unwrap()), span("about 1855"));
        let Filter::Key { test: Test::Overlaps { from, to: None }, .. } = parse(json!({ "key": "birth", "overlaps": { "from": "1900" } })).unwrap() else {
            panic!()
        };
        assert_eq!(from, Some(span("1900").0));
    }

    #[test]
    fn the_overlap_rule_matches_the_acceptance_cases() {
        let overlaps = |stored: &str, from: &str, to: &str| {
            let (v, v2) = span(stored);
            v <= span(to).1 && v2 >= span(from).0
        };
        assert!(overlaps("c. 1855", "1850", "1860"));
        assert!(overlaps("c. 1855", "1840", "1850"));
        assert!(!overlaps("c. 1855", "1880", "1890"));
        assert!(!overlaps("1850", "1870", "1880"));
        assert!(!overlaps("1900", "1870", "1880"));
        assert!(overlaps("1900 to ?", "1950", "1960"));
        assert!(span("100 BC").0 < span("1850").0, "BCE sorts first");
    }

    #[test]
    fn choices_match_their_groups() {
        let gx = load_default();
        let ev = keys(&gx, "Event", 1).unwrap();
        let f = parse_filter(&json!({ "key": "type", "eq": "Birth" }), &ev, "Event", &KeyConfig::default()).unwrap();
        assert!(matches!(f, Filter::Key { test: Test::In(ref n), .. } if n == &vec!["Birth".to_string()]));
        assert!(parse_filter(&json!({ "key": "type", "prefix": "Bi" }), &ev, "Event", &KeyConfig::default()).is_err());
    }

    #[test]
    fn mistakes_are_explained() {
        let msg = |j: Json| match parse(j) {
            Err(WriteError::Invalid(m)) => m,
            other => panic!("{other:?}"),
        };
        assert!(msg(json!({ "key": "nickname", "eq": "x" })).contains("can be searched by: name, birth, death"));
        assert!(msg(json!({ "key": "name" })).contains("exactly one of"));
        assert!(msg(json!({ "key": "name", "eq": "a", "prefix": "b" })).contains("exactly one of"));
        assert!(msg(json!({ "key": "birth", "eq": "next Tuesday-ish" })).starts_with("\"birth\":"));
        assert!(msg(json!({ "key": "birth", "prefix": "18" })).contains("overlaps"));
        assert!(msg(json!({ "key": "name", "overlaps": {} })).contains("for dates"));
        assert!(msg(json!({ "and": [] })).contains("at least one"));
        assert!(msg(json!({ "key": "birth", "overlaps": { "from": "1900", "to": "1800" } })).contains("after its end"));
    }

    fn statements(filter: Option<Json>, sort: Option<Json>, cursor: bool) -> Plan {
        let keys = person_keys();
        let f = filter.map(|f| parse_filter(&f, &keys, "Person", &KeyConfig::default()).unwrap());
        let s = sort.map(|s| parse_sort(&s, &keys, "Person").unwrap());
        let c = cursor.then(|| Cursor { key: s.as_ref().map(|s| s.key.clone()), desc: false, value: Some("x".into()), id: Uuid::nil() });
        plan(f.as_ref(), s.as_ref(), c.as_ref(), 51)
    }

    #[test]
    fn every_plan_parses_and_only_reads() {
        let filters = [
            None,
            Some(json!({ "key": "name", "eq": "Smith" })),
            Some(json!({ "key": "death", "exists": false })),
            Some(json!({ "and": [ { "key": "death", "exists": true }, { "key": "birth", "overlaps": { "to": "1900" } } ] })),
            Some(json!({ "or": [ { "key": "name", "prefix": "Sm" }, { "not": { "key": "name", "eq": "x", "lang": "de" } } ] })),
        ];
        let sorts = [None, Some(json!("name")), Some(json!({ "key": "birth", "order": "desc" }))];
        for f in &filters {
            for s in &sorts {
                for c in [false, true] {
                    let p = statements(f.clone(), s.clone(), c);
                    let q = query_builder::Query::parse(&p.cypher).unwrap_or_else(|e| panic!("{}\n{e}", p.cypher));
                    assert!(q.is_read_only(), "{}", p.cypher);
                }
            }
        }
    }

    #[test]
    fn a_selective_condition_drives_the_search() {
        let p = statements(Some(json!({ "and": [ { "key": "death", "exists": true }, { "key": "name", "eq": "Smith" } ] })), None, false);
        assert!(p.cypher.starts_with("MATCH (d:SearchKey"), "{}", p.cypher);
        let p = statements(Some(json!({ "or": [ { "key": "name", "eq": "a" }, { "key": "name", "eq": "b" } ] })), None, false);
        assert!(p.cypher.starts_with("MATCH (n:Obj"), "{}", p.cypher);
    }

    #[test]
    fn cursors_round_trip_and_reject_garbage() {
        let c = Cursor { key: Some("birth".into()), desc: true, value: Some("D1001850-01-01".into()), id: Uuid::now_v7() };
        assert_eq!(Cursor::decode(&c.encode()).unwrap(), c);
        assert!(Cursor::decode("not a cursor").is_err());
    }

    #[test]
    fn sorts_are_checked() {
        let keys = person_keys();
        assert_eq!(parse_sort(&json!("name"), &keys, "Person").unwrap(), Sort { key: "name".into(), order: Order::Asc, date: false });
        assert!(parse_sort(&json!({ "key": "birth", "order": "desc" }), &keys, "Person").unwrap().date);
        assert!(parse_sort(&json!({ "key": "birth", "order": "sideways" }), &keys, "Person").is_err());
        assert!(parse_sort(&json!("height"), &keys, "Person").is_err());
    }
}
