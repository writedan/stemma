/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Creating instances from a JSON payload.
//!
//! A payload names fields by their wire names. A scalar is its value, or
//! `{"$input": "..."}` for text a person typed. An owned entity is its own
//! payload (or `{"create": {...}}`). A ref is `{"_id": "..."}` (or a
//! `$label` from earlier in a batch), `{"identifier": "..."}`, or
//! `{"create": {...}}` for a new top-level record. A `via` field takes
//! `{"edge": {...}, "target": <ref>}`. A type field takes a choice's name,
//! or `{"variant": "...", "payload": {...}}` for a choice that carries data.
//!
//! A nested create takes the plugin and scheme its owning field is pinned
//! to. A scalar marked `generate` and left out is generated; a field marked
//! `auto` and left out is built with no data; a required type field left out
//! gets its type's default (N8).

use super::history::{self, Entry, Op};
use super::nodes::{self, NodeRec};
use super::{ident, BoxFuture, ObjId, WriteCtx, WriteError};
use crate::scalars::HostScalar;
use crate::schema::{self, FieldDef, FieldTarget, PluginId, WithinRef};
use query_builder::values::PropertyValue;
use query_builder::{query, quote_name};
use serde_json::{json, Map, Value as Json};
use crate::plugins::runtime::Session;
use std::borrow::Cow;
use std::sync::Arc;
use uuid::Uuid;

/// Creates a new top-level record of `plugin`'s `entity`, at the plugin's
/// current scheme.
pub async fn create_root(c: &mut WriteCtx, plugin: &PluginId, entity: &str, payload: &Json) -> Result<ObjId, WriteError> {
    let scheme = schema::current_version(plugin).map_err(|e| WriteError::NotFound(format!("{e:#}")))?;
    if !schema::entity_exists(plugin, entity, scheme)? {
        return Err(WriteError::NotFound(format!("'{entity}' isn't a kind of record that '{plugin}' knows about.")));
    }
    if !schema::is_identifiable(plugin, entity, scheme)? {
        return Err(WriteError::Invalid(format!(
            "A {entity} can't be created on its own. Add it to the record it belongs to instead."
        )));
    }
    let saved = std::mem::take(&mut c.ancestry);
    let made = create_node(c, plugin, entity, None, scheme, payload, true).await;
    c.ancestry = saved;
    let id = made?;
    ident::sync(c, id).await?;
    history::record(c, Entry::new(id, Op::Create)).await?;
    c.touched_roots.insert(id);
    Ok(id)
}

/// Creates one node and everything its payload nests inside it.
pub(crate) fn create_node<'a>(
    c: &'a mut WriteCtx,
    plugin: &'a PluginId,
    label: &'a str,
    ty: Option<&'a str>,
    scheme: i64,
    payload: &'a Json,
    root: bool,
) -> BoxFuture<'a, Result<ObjId, WriteError>> {
    Box::pin(async move {
        let fields = schema::node_fields(plugin, label, ty, scheme)?;
        let empty = Map::new();
        let obj = match payload {
            Json::Object(o) => o,
            Json::Null => &empty,
            _ => return Err(WriteError::Invalid(format!("The details for a {label} should be a set of fields."))),
        };
        check_keys(label, &fields, obj)?;
        if ty.is_none() {
            c.check_write(plugin, label)?;
            c.check_not_leaving(plugin)?;
        }

        let mut props: Vec<(String, PropertyValue)> = Vec::new();
        let mut later: Vec<(&FieldDef, Cow<'_, Json>)> = Vec::new();
        for f in fields.iter().filter(|f| f.derived.is_none()) {
            if f.is_scalar() {
                if let Some(v) = scalar_for_create(c, plugin, label, f, obj.get(&f.name)).await? {
                    props.push((f.name.clone(), v));
                }
                continue;
            }
            let Some(value) = field_value(f, obj.get(&f.name))? else { continue };
            if let FieldTarget::Type { plugin: tp, name: tn, version } = &f.target {
                let mut tags = Vec::new();
                let mut payloads = Vec::new();
                for item in as_items(&f.name, f.many, &value)? {
                    let (variant, body) = parse_type_value(&f.name, item)?;
                    let variant = schema::resolve_choice(tp, tn, &variant, *version)?;
                    match schema::type_variant_fields(tp, tn, &variant, *version)? {
                        None => tags.push(variant),
                        Some(_) => payloads.push(json!({ "variant": variant, "payload": body.cloned().unwrap_or(json!({})) })),
                    }
                }
                if !tags.is_empty() {
                    let v = if f.many { PropertyValue::StringArray(tags) } else { PropertyValue::String(tags.remove(0)) };
                    props.push((f.name.clone(), v));
                }
                if !payloads.is_empty() {
                    later.push((f, Cow::Owned(if f.many { Json::Array(payloads) } else { payloads.remove(0) })));
                }
                continue;
            }
            later.push((f, value));
        }

        let holds_files = props.iter().any(|(k, _)| fields.iter().any(|f| &f.name == k && is_blob_field(f)));
        let shown: std::collections::HashMap<String, PropertyValue> = props.iter().cloned().collect();
        let id = insert(c, plugin, label, ty, scheme, root, props).await?;
        if holds_files {
            c.blob_nodes.insert(id);
        }
        c.emit_create(&NodeRec {
            id,
            rev: 1,
            plugin: plugin.clone(),
            entity: label.to_string(),
            ty: ty.map(str::to_string),
            scheme,
            root,
            props: shown,
        });

        let (plain, within): (Vec<_>, Vec<_>) = later.into_iter().partition(|(f, _)| f.within.is_none());
        for (f, value) in plain.iter().chain(within.iter()) {
            for item in as_items(&f.name, f.many, value)? {
                add_item(c, id, f, item).await?;
            }
        }
        Ok(id)
    })
}

/// Adds one item to a non-scalar field of `owner`, creating what an owned
/// field calls for and linking what a ref field names. Returns the `_id`
/// of the node now in the field (the edge entity, for `via`).
pub(crate) async fn add_item(c: &mut WriteCtx, owner: ObjId, f: &FieldDef, item: &Json) -> Result<ObjId, WriteError> {
    let owners = match c.paths.get(&owner) {
        Some(p) => p.clone(),
        None => nodes::path_to_root(c, owner).await?.owners,
    };
    let saved = std::mem::replace(&mut c.ancestry, owners);
    c.ancestry.push((owner, f.name.clone()));
    let r = add_item_inner(c, owner, f, item).await;
    c.ancestry = saved;
    let added = r?;
    if f.is_owned() {
        c.emit_patch(owner, Some(&f.name), None, Some(history::id_json(added)), true).await?;
    }
    Ok(added)
}

async fn add_item_inner(c: &mut WriteCtx, owner: ObjId, f: &FieldDef, item: &Json) -> Result<ObjId, WriteError> {
    match &f.target {
        FieldTarget::Scalar { .. } => Err(WriteError::Invalid(format!("'{}' holds plain values.", f.name))),
        FieldTarget::Type { plugin, name, version } => {
            let (variant, body) = parse_type_value(&f.name, item)?;
            let variant = schema::resolve_choice(plugin, name, &variant, *version)?;
            match schema::type_variant_fields(plugin, name, &variant, *version)? {
                None => Err(WriteError::Invalid(format!("'{variant}' carries no details."))),
                Some(_) => {
                    let body = body.cloned().unwrap_or(json!({}));
                    let v = create_node(c, plugin, &variant, Some(name), *version, &body, false).await?;
                    nodes::link(c, owner, &f.name, v).await?;
                    Ok(v)
                }
            }
        }
        FieldTarget::Entity { plugin, name, version } if f.via => {
            let Some(FieldTarget::Entity { plugin: ep, name: en, version: ev }) = &f.edge else {
                return Err(WriteError::Invalid(format!("'{}' isn't set up correctly in the schema.", f.name)));
            };
            let edge_body = item.get("edge").cloned().unwrap_or(json!({}));
            let target_body = item
                .get("target")
                .ok_or_else(|| WriteError::Invalid(format!("Each entry in '{}' needs a 'target'.", f.name)))?;
            let edge = create_node(c, ep, en, None, *ev, &edge_body, false).await?;
            nodes::link(c, owner, &f.name, edge).await?;
            let target = resolve_ref(c, plugin, name, *version, target_body).await?;
            nodes::link_target(c, edge, target).await?;
            Ok(edge)
        }
        FieldTarget::Entity { plugin, name, version } if f.is_ref => {
            let target = match &f.within {
                Some(_) => resolve_existing(c, plugin, name, item).await?,
                None => resolve_ref(c, plugin, name, *version, item).await?,
            };
            if let Some(w) = &f.within {
                let owner_rec = nodes::read(c, owner).await?;
                if !within_ok(c, &owner_rec, w, target).await? {
                    return Err(WriteError::Invalid(format!(
                        "'{}' can only point at something already in {}.{}.",
                        f.name, w.scope, w.list
                    )));
                }
            }
            nodes::link(c, owner, &f.name, target).await?;
            Ok(target)
        }
        FieldTarget::Entity { plugin, name, version } => {
            if item.get("identifier").is_some() || item.get("_id").is_some() {
                return Err(WriteError::Invalid(format!(
                    "'{}' holds its own {name}, so it can't point at an existing one. Give the details of a new one instead.",
                    f.name
                )));
            }
            let body = item.get("create").unwrap_or(item);
            let child = create_node(c, plugin, name, None, *version, body, false).await?;
            nodes::link(c, owner, &f.name, child).await?;
            Ok(child)
        }
    }
}

/// A ref's target: an existing record, or a new top-level one.
pub(crate) async fn resolve_ref(
    c: &mut WriteCtx,
    plugin: &PluginId,
    entity: &str,
    _version: i64,
    item: &Json,
) -> Result<ObjId, WriteError> {
    if let Some(body) = item.get("create") {
        return create_root(c, plugin, entity, body).await;
    }
    resolve_existing(c, plugin, entity, item).await
}

/// The existing record `item` names, locked and checked to be a `plugin`
/// `entity` (2c: linking a ref locks its target).
pub(crate) async fn resolve_existing(c: &mut WriteCtx, plugin: &PluginId, entity: &str, item: &Json) -> Result<ObjId, WriteError> {
    let id = match item {
        Json::String(s) => c.resolve_id(s)?,
        _ => match (item.get("_id").and_then(Json::as_str), item.get("identifier").and_then(Json::as_str)) {
            (Some(s), _) => c.resolve_id(s)?,
            (None, Some(v)) => ident::lookup(c, plugin, entity, v).await?,
            (None, None) => {
                return Err(WriteError::Invalid(format!(
                    "Say which {entity} you mean, with its \"_id\" or its \"identifier\"."
                )))
            }
        },
    };
    let rec = nodes::lock_read(c, id).await.map_err(|e| match e {
        WriteError::NotFound(_) => WriteError::Invalid(format!("There is no {entity} {id}.")),
        e => e,
    })?;
    check_kind(&rec, plugin, entity)?;
    c.check_read(&rec.plugin, &rec.entity)?;
    c.check_not_leaving(&rec.plugin)?;
    Ok(id)
}

pub(crate) fn check_kind(rec: &NodeRec, plugin: &PluginId, entity: &str) -> Result<(), WriteError> {
    if &rec.plugin != plugin || rec.entity != entity || rec.ty.is_some() {
        return Err(WriteError::Invalid(format!("{} is a {}, not a {entity}.", rec.id, rec.entity)));
    }
    Ok(())
}

/// Whether `target` satisfies `referrer`'s `within scope.list`: `scope` is
/// an entity (any of whose `list` must hold the target) or a sibling field
/// of `referrer` (whose target's `list` must hold it).
pub(crate) async fn within_ok(c: &mut WriteCtx, referrer: &NodeRec, w: &WithinRef, target: ObjId) -> Result<bool, WriteError> {
    if schema::entity_exists(&referrer.plugin, &w.scope, referrer.scheme)? {
        let q = query!(
            "MATCH (o:Obj {_plugin: $p, _entity: $scope})-[:HAS_VALUE {name: $list}]->(t:Obj {_id: $t}) RETURN o._id AS id LIMIT 1"
        )
        .param("p", referrer.plugin.as_str())
        .param("scope", w.scope.clone())
        .param("list", w.list.clone())
        .param("t", target.to_string());
        return Ok(!c.read(q).await?.rows.is_empty());
    }
    let sibling = stemma_scheme::to_camel_case(&w.scope);
    for owner in nodes::targets(c, referrer.id, &sibling).await? {
        if nodes::targets(c, owner, &w.list).await?.contains(&target) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn check_keys(label: &str, fields: &[FieldDef], obj: &Map<String, Json>) -> Result<(), WriteError> {
    for k in obj.keys() {
        match fields.iter().find(|f| &f.name == k) {
            None => return Err(WriteError::Invalid(format!("A {label} has no field called '{k}'."))),
            Some(f) if f.derived.is_some() => {
                return Err(WriteError::Invalid(format!("'{k}' is worked out automatically and can't be set.")))
            }
            Some(_) => {}
        }
    }
    Ok(())
}

/// What to store for a scalar field on create, if anything.
async fn scalar_for_create(c: &mut WriteCtx, plugin: &PluginId, entity: &str, f: &FieldDef, v: Option<&Json>) -> Result<Option<PropertyValue>, WriteError> {
    match v {
        Some(Json::Null) | None => {
            if let Some(g) = &f.generate {
                return generate(c, plugin, entity, f, g).await.map(Some);
            }
            if f.optional || f.many {
                return Ok(None);
            }
            Err(WriteError::Invalid(format!("'{}' is required.", f.name)))
        }
        Some(v) => {
            let p = scalar_value(&c.session.clone(), f, v).await?;
            note_blobs(c, f, &p, true);
            Ok(Some(p))
        }
    }
}

/// Runs a field's generator: the host's, or one its plugin provides (4h).
/// A plugin generator reads through this transaction.
async fn generate(c: &mut WriteCtx, plugin: &PluginId, entity: &str, f: &FieldDef, name: &str) -> Result<PropertyValue, WriteError> {
    if crate::plugins::manifest::HOST_GENERATORS.contains(&name) {
        return run_generator(name);
    }
    let release = crate::plugins::registry::head(plugin)
        .filter(|r| r.manifest.generators.iter().any(|g| g == name))
        .ok_or_else(|| WriteError::Invalid(format!("There is no way to make up a value called '{name}'.")))?;
    let args = json!({ "plugin": plugin.as_str(), "entity": entity, "field": f.name }).to_string();
    let session = c.session.clone();
    let (src, shared) = c.lend()?;
    let made = crate::plugins::runtime::calls::generate(&release, &session, crate::plugins::runtime::Access::Read(src), name, args).await;
    c.take_back(shared).await?;
    let text = made?;
    let v: Json = serde_json::from_str(&text)
        .map_err(|_| WriteError::Invalid(format!("The plugin \"{}\" made up a value that isn't valid.", release.name())))?;
    scalar_value(&session, f, &v).await
}

pub(crate) fn is_blob_field(f: &FieldDef) -> bool {
    f.target.host_scalar() == Some(HostScalar::Blob)
}

/// Records the file hashes a blob field's value refers to as added (or
/// removed).
pub(crate) fn note_blobs(c: &mut WriteCtx, f: &FieldDef, p: &PropertyValue, added: bool) {
    if !is_blob_field(f) {
        return;
    }
    let hashes: Vec<String> = match p {
        PropertyValue::String(s) => vec![s.clone()],
        PropertyValue::StringArray(a) => a.clone(),
        _ => Vec::new(),
    };
    for h in hashes {
        if added {
            c.added_blobs.insert(h);
        } else {
            c.removed_blobs.insert(h);
        }
    }
}

/// Checks and converts a scalar field's value (a list, for a list field).
pub(crate) async fn scalar_value(session: &Arc<Session>, f: &FieldDef, v: &Json) -> Result<PropertyValue, WriteError> {
    if f.many {
        let items = v
            .as_array()
            .ok_or_else(|| WriteError::Invalid(format!("'{}' should be a list.", f.name)))?;
        let mut converted = Vec::with_capacity(items.len());
        for i in items {
            converted.push(one_scalar(session, f, i).await?);
        }
        return list_property(&f.name, converted);
    }
    one_scalar(session, f, v).await
}

pub(crate) async fn one_scalar(session: &Arc<Session>, f: &FieldDef, v: &Json) -> Result<PropertyValue, WriteError> {
    let bad = |m: String| WriteError::Invalid(format!("'{}': {m}", f.name));
    match (f.target.host_scalar(), v.get("$input").and_then(Json::as_str)) {
        (Some(h), Some(input)) => {
            let parsed = h.parse(input, "en").map_err(|e| bad(e.message))?;
            h.to_property(&parsed).map_err(|e| bad(e.message))
        }
        (Some(h), None) => h.to_property(v).map_err(|e| bad(e.message)),
        (None, Some(input)) => {
            let parsed = crate::plugins::scalars::parse(session, &f.target, input, "en").await?.map_err(|e| bad(e.message))?;
            plain_property(&parsed).map_err(bad)
        }
        (None, None) => plain_property(v).map_err(bad),
    }
}

/// Checks a value outside a transaction, as a create would.
pub fn check_scalar(f: &FieldDef, v: &Json) -> Result<PropertyValue, WriteError> {
    let bad = |m: String| WriteError::Invalid(format!("'{}': {m}", f.name));
    match f.target.host_scalar() {
        Some(h) => h.to_property(v).map_err(|e| bad(e.message)),
        None => plain_property(v).map_err(bad),
    }
}

fn plain_property(v: &Json) -> Result<PropertyValue, String> {
    Ok(match v {
        Json::String(s) => PropertyValue::String(s.clone()),
        Json::Number(n) if n.is_i64() => PropertyValue::Integer(n.as_i64().unwrap_or_default()),
        Json::Number(n) => PropertyValue::Float(n.as_f64().ok_or("this number is too large.")?),
        Json::Bool(b) => PropertyValue::Boolean(*b),
        _ => return Err("this should be a single value.".into()),
    })
}

pub(crate) fn list_property(field: &str, items: Vec<PropertyValue>) -> Result<PropertyValue, WriteError> {
    let mut strings = Vec::new();
    let mut ints = Vec::new();
    let mut floats = Vec::new();
    let mut bools = Vec::new();
    for i in &items {
        match i {
            PropertyValue::String(s) => strings.push(s.clone()),
            PropertyValue::Integer(n) => ints.push(*n),
            PropertyValue::Float(x) => floats.push(*x),
            PropertyValue::Boolean(b) => bools.push(*b),
            _ => {}
        }
    }
    Ok(match items.len() {
        n if n == strings.len() => PropertyValue::StringArray(strings),
        n if n == ints.len() => PropertyValue::IntegerArray(ints),
        n if n == floats.len() => PropertyValue::FloatArray(floats),
        n if n == bools.len() => PropertyValue::BooleanArray(bools),
        _ => return Err(WriteError::Invalid(format!("Every value in '{field}' should be the same kind."))),
    })
}

/// The host's generators (4h): `uuid` is a bare UUID, `uuidUrn` the same as
/// `urn:uuid:...`, and `now` the time in milliseconds since 1970 (UTC).
pub(crate) fn run_generator(name: &str) -> Result<PropertyValue, WriteError> {
    match name {
        "uuid" => Ok(PropertyValue::String(Uuid::new_v4().to_string())),
        "uuidUrn" => Ok(PropertyValue::String(format!("urn:uuid:{}", Uuid::new_v4()))),
        "now" => Ok(PropertyValue::Integer(chrono::Utc::now().timestamp_millis())),
        other => Err(WriteError::Invalid(format!("There is no way to make up a value called '{other}'."))),
    }
}

/// A non-scalar field's value on create, after `auto` and defaults.
fn field_value<'a>(f: &FieldDef, given: Option<&'a Json>) -> Result<Option<Cow<'a, Json>>, WriteError> {
    match given {
        Some(Json::Null) | None => {}
        Some(v) => return Ok(Some(Cow::Borrowed(v))),
    }
    let is_type = matches!(f.target, FieldTarget::Type { .. });
    if !(f.auto || (!f.optional && is_type)) {
        if f.optional {
            return Ok(None);
        }
        return Err(WriteError::Invalid(format!("'{}' is required.", f.name)));
    }
    if f.via {
        return Err(WriteError::Invalid(format!("'{}' can't be filled in automatically.", f.name)));
    }
    let one = match &f.target {
        FieldTarget::Type { plugin, name, version } => match schema::default_variant(plugin, name, *version)? {
            Some(d) => json!(d),
            None => return Err(WriteError::Invalid(format!("'{}' is required.", f.name))),
        },
        _ => json!({}),
    };
    Ok(Some(Cow::Owned(if f.many { json!([one]) } else { one })))
}

pub(crate) fn as_items<'a>(field: &str, many: bool, value: &'a Json) -> Result<Vec<&'a Json>, WriteError> {
    if many {
        Ok(value
            .as_array()
            .ok_or_else(|| WriteError::Invalid(format!("'{field}' should be a list.")))?
            .iter()
            .collect())
    } else {
        Ok(vec![value])
    }
}

pub(crate) fn parse_type_value<'a>(field: &str, item: &'a Json) -> Result<(String, Option<&'a Json>), WriteError> {
    match item {
        Json::String(s) => Ok((s.clone(), None)),
        Json::Object(o) => Ok((
            o.get("variant")
                .and_then(Json::as_str)
                .ok_or_else(|| WriteError::Invalid(format!("'{field}' needs a 'variant'.")))?
                .to_string(),
            o.get("payload"),
        )),
        _ => Err(WriteError::Invalid(format!("'{field}' should be the name of a choice."))),
    }
}

/// The `CREATE` statement for one node. Every name is quoted; every value
/// is a parameter.
pub(crate) fn insert_cypher(plugin: &PluginId, label: &str, field_names: &[String], ty: bool, root: bool, import: bool) -> String {
    let mut parts = vec![
        "_id: $id".to_string(),
        "_rev: 1".to_string(),
        "_plugin: $plugin".to_string(),
        "_entity: $entity".to_string(),
        "_scheme: $scheme".to_string(),
    ];
    if ty {
        parts.push("_type: $type".into());
    }
    if root {
        parts.push("_root: true".into());
    }
    if import {
        parts.push("_import: $import".into());
    }
    for (i, name) in field_names.iter().enumerate() {
        parts.push(format!("{}: $p{i}", quote_name(name)));
    }
    format!("CREATE (n:Obj:{} {{{}}})", quote_name(&format!("{plugin}::{label}")), parts.join(", "))
}

async fn insert(
    c: &mut WriteCtx,
    plugin: &PluginId,
    label: &str,
    ty: Option<&str>,
    scheme: i64,
    root: bool,
    props: Vec<(String, PropertyValue)>,
) -> Result<ObjId, WriteError> {
    let id = match root {
        true => c.next_root_id.take().unwrap_or_else(Uuid::now_v7),
        false => Uuid::now_v7(),
    };
    let names: Vec<String> = props.iter().map(|(k, _)| k.clone()).collect();
    let cy = insert_cypher(plugin, label, &names, ty.is_some(), root, c.import.is_some());
    let mut q = query!(cy)
        .param("id", id.to_string())
        .param("plugin", plugin.as_str())
        .param("entity", label)
        .param("scheme", scheme);
    if let Some(t) = ty {
        q = q.param("type", t);
    }
    if let Some(i) = c.import {
        q = q.param("import", i.to_string());
    }
    for (i, (_, v)) in props.into_iter().enumerate() {
        q = q.param(&format!("p{i}"), v);
    }
    c.write(q).await?;
    c.created.insert(id);
    c.locked.insert(id);
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generators_follow_4h() {
        let PropertyValue::String(bare) = run_generator("uuid").unwrap() else { panic!() };
        assert!(Uuid::parse_str(&bare).is_ok() && !bare.starts_with("urn:"));
        let PropertyValue::String(urn) = run_generator("uuidUrn").unwrap() else { panic!() };
        assert!(urn.starts_with("urn:uuid:") && Uuid::parse_str(&urn[9..]).is_ok());
        assert!(matches!(run_generator("now").unwrap(), PropertyValue::Integer(ms) if ms > 1_700_000_000_000));
        assert!(run_generator("nope").is_err());
    }

    fn host_field(name: &str, scalar: &str, many: bool) -> FieldDef {
        FieldDef {
            name: name.into(),
            target: FieldTarget::Scalar { plugin: PluginId::host(), name: scalar.into(), version: 0, format: scalar.into() },
            many,
            optional: true,
            via: false,
            edge: None,
            identify: false,
            auto: false,
            kind: false,
            is_ref: false,
            within: None,
            generate: None,
            derived: None,
        }
    }

    #[test]
    fn host_scalars_are_checked_before_storing() {
        let date = host_field("date", "date", false);
        let site = host_field("site", "uri", false);
        let n = host_field("n", "int", false);
        assert_eq!(check_scalar(&date, &json!("A+1855")).unwrap(), PropertyValue::String("A+1855".into()));
        assert_eq!(
            check_scalar(&site, &json!("HTTPS://Example.com")).unwrap(),
            PropertyValue::String("https://example.com".into())
        );
        assert_eq!(check_scalar(&n, &json!(3)).unwrap(), PropertyValue::Integer(3));
        assert!(check_scalar(&date, &json!("21 March 1900")).is_err());
        assert!(check_scalar(&site, &json!("example.com")).is_err());
        assert!(check_scalar(&n, &json!("3")).is_err());
    }

    #[tokio::test]
    async fn typed_input_is_parsed() {
        let s = Session::new();
        let date = host_field("date", "date", false);
        let PropertyValue::String(v) = scalar_value(&s, &date, &json!({ "$input": "about 1855" })).await.unwrap() else { panic!() };
        assert!(v.starts_with('A'), "{v}");
        assert!(scalar_value(&s, &date, &json!({ "$input": "next Tuesday-ish" })).await.is_err());
    }

    #[tokio::test]
    async fn list_fields_store_lists() {
        let s = Session::new();
        let emails = host_field("emails", "uri", true);
        assert_eq!(
            scalar_value(&s, &emails, &json!(["mailto:a@b.c", "MAILTO:d@e.f"])).await.unwrap(),
            PropertyValue::StringArray(vec!["mailto:a@b.c".into(), "mailto:d@e.f".into()])
        );
        assert!(scalar_value(&s, &emails, &json!("mailto:a@b.c")).await.is_err());
    }

    #[test]
    fn insert_statements_parse() {
        let p = PluginId::new("github.com/x/y");
        for (ty, root, import) in [(false, false, false), (true, false, true), (false, true, false)] {
            let cy = insert_cypher(&p, "Person", &["full text".into(), "lang".into()], ty, root, import);
            query_builder::Query::parse(&cy).unwrap_or_else(|e| panic!("{cy}: {e}"));
            assert!(cy.starts_with("CREATE (n:Obj:`github.com/x/y::Person` {"), "{cy}");
        }
    }
}
