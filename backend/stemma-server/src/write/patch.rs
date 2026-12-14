/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Patching one field (2e).
//!
//! A patch is `{ "set"?, "add": [...], "remove": [...], "update": [...] }`,
//! applied in that order: `set` replaces the whole value (`null` clears an
//! optional field), `remove` takes items out, `add` puts items in, and
//! `update` edits items already there (`{ "_id", "expectRev"?, ...fields }`,
//! for their scalar and single choice fields). Afterwards a required field
//! must still have a value.
//!
//! What `remove` names depends on the field: an owned item or `via` edge by
//! its `_id` (and it is deleted, with everything it owns); a ref by `_id`
//! or `identifier` (only the link goes); a list of plain values by the
//! value; a choice by its name, or by `_id` for one that carries details.

use super::create::{self, add_item, as_items, note_blobs, one_scalar, parse_type_value, scalar_value};
use super::history::{self, id_json, Entry, Op};
use super::nodes::{self, NodeRec};
use super::{delete, ident, BoxFuture, ObjId, WriteCtx, WriteError};
use crate::convert::property_to_json;
use crate::schema::{self, FieldDef, FieldTarget};
use query_builder::values::PropertyValue;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value as Json};

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FieldPatch {
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub set: Option<Json>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add: Vec<Json>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<Json>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub update: Vec<Json>,
}

fn present<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Json>, D::Error> {
    Json::deserialize(d).map(Some)
}

pub async fn patch(c: &mut WriteCtx, id: ObjId, field: &str, expect_rev: Option<i64>, p: &FieldPatch) -> Result<(), WriteError> {
    let path = nodes::lock_root(c, id).await?;
    let rec = nodes::read(c, id).await?;
    nodes::check_rev(c, &rec, expect_rev)?;
    if rec.ty.is_none() {
        c.check_write(&rec.plugin, &rec.entity)?;
    }
    let def = rec.field(field)?;
    if def.derived.is_some() {
        return Err(WriteError::Invalid(format!("'{field}' is worked out automatically and can't be changed.")));
    }
    match &def.target {
        FieldTarget::Scalar { .. } => patch_scalar(c, &rec, &def, p).await?,
        FieldTarget::Type { .. } => patch_type(c, &rec, &def, p).await?,
        FieldTarget::Entity { .. } => patch_entity(c, &rec, &def, p).await?,
    }
    check_required(c, id, &def).await?;
    ident::sync(c, path.root).await?;
    c.touched_roots.insert(path.root);
    Ok(())
}

async fn check_required(c: &mut WriteCtx, id: ObjId, def: &FieldDef) -> Result<(), WriteError> {
    if def.optional {
        return Ok(());
    }
    let rec = nodes::read(c, id).await?;
    let has_prop = rec.props.get(&def.name).is_some_and(|v| match v {
        PropertyValue::StringArray(a) => !a.is_empty(),
        PropertyValue::Null => false,
        _ => true,
    });
    let filled = match def.target {
        FieldTarget::Scalar { .. } => has_prop || def.many,
        FieldTarget::Type { .. } => has_prop || !nodes::targets(c, id, &def.name).await?.is_empty(),
        FieldTarget::Entity { .. } => !nodes::targets(c, id, &def.name).await?.is_empty(),
    };
    if filled {
        Ok(())
    } else {
        Err(WriteError::Invalid(format!("'{}' is required, so it can't be left empty.", def.name)))
    }
}

async fn patch_scalar(c: &mut WriteCtx, rec: &NodeRec, def: &FieldDef, p: &FieldPatch) -> Result<(), WriteError> {
    if !p.update.is_empty() {
        return Err(WriteError::Invalid(format!("'{}' holds plain values; use \"set\" to change it.", def.name)));
    }
    let old = rec.props.get(&def.name).cloned();
    let session = c.session.clone();
    let mut new = match &p.set {
        Some(Json::Null) => None,
        Some(v) => Some(scalar_value(&session, def, v).await?),
        None => old.clone(),
    };
    if !def.many && (!p.add.is_empty() || !p.remove.is_empty()) {
        return Err(WriteError::Invalid(format!("'{}' holds one value; use \"set\" to change it.", def.name)));
    }
    if def.many && (!p.add.is_empty() || !p.remove.is_empty()) {
        let mut items = list_items(new.as_ref());
        for r in &p.remove {
            let r = one_scalar(&session, def, r).await?;
            let before = items.len();
            items.retain(|i| i != &r);
            if items.len() == before {
                return Err(WriteError::Invalid(format!("'{}' doesn't contain {}.", def.name, property_to_json(r))));
            }
        }
        for a in &p.add {
            items.push(one_scalar(&session, def, a).await?);
        }
        new = if items.is_empty() { None } else { Some(create::list_property(&def.name, items)?) };
    }
    if new == old {
        return Ok(());
    }
    if new.is_none() && !def.optional && !def.many {
        return Err(WriteError::Invalid(format!("'{}' is required, so it can't be left empty.", def.name)));
    }
    if let Some(o) = &old {
        note_blobs(c, def, o, false);
    }
    if let Some(n) = &new {
        note_blobs(c, def, n, true);
    }
    if create::is_blob_field(def) {
        c.blob_nodes.insert(rec.id);
    }
    nodes::set_prop(c, rec.id, &def.name, new.clone().unwrap_or(PropertyValue::Null)).await?;
    c.emit_patch(rec.id, Some(&def.name), old.clone().map(property_to_json), new.clone().map(property_to_json), false).await?;
    let mut e = Entry::new(rec.id, Op::Patch).field(&def.name);
    if let Some(o) = old {
        e = e.old(property_to_json(o));
    }
    if let Some(n) = new {
        e = e.new_value(property_to_json(n));
    }
    history::record(c, e).await?;
    c.mark_written(rec.id);
    Ok(())
}

fn list_items(v: Option<&PropertyValue>) -> Vec<PropertyValue> {
    match v {
        Some(PropertyValue::StringArray(a)) => a.iter().cloned().map(PropertyValue::String).collect(),
        Some(PropertyValue::IntegerArray(a)) => a.iter().copied().map(PropertyValue::Integer).collect(),
        Some(PropertyValue::FloatArray(a)) => a.iter().copied().map(PropertyValue::Float).collect(),
        Some(PropertyValue::BooleanArray(a)) => a.iter().copied().map(PropertyValue::Boolean).collect(),
        Some(PropertyValue::Null) | None => Vec::new(),
        Some(other) => vec![other.clone()],
    }
}

fn tags(rec: &NodeRec, field: &str) -> Vec<String> {
    match rec.props.get(field) {
        Some(PropertyValue::String(s)) => vec![s.clone()],
        Some(PropertyValue::StringArray(a)) => a.clone(),
        _ => Vec::new(),
    }
}

async fn patch_type(c: &mut WriteCtx, rec: &NodeRec, def: &FieldDef, p: &FieldPatch) -> Result<(), WriteError> {
    let FieldTarget::Type { plugin, name, version } = &def.target else { unreachable!() };
    if !def.many && (!p.add.is_empty() || !p.remove.is_empty()) {
        return Err(WriteError::Invalid(format!("'{}' holds one choice; use \"set\" to change it.", def.name)));
    }
    if let Some(v) = &p.set {
        clear_type(c, rec, def).await?;
        let items: Vec<Json> = match v {
            Json::Null => Vec::new(),
            v if def.many => as_items(&def.name, true, v)?.into_iter().cloned().collect(),
            v => vec![v.clone()],
        };
        for item in &items {
            add_choice(c, rec.id, def, item).await?;
        }
    }
    for r in &p.remove {
        match r {
            Json::String(variant) => {
                let cur = nodes::read(c, rec.id).await?;
                let mut t = tags(&cur, &def.name);
                let before = t.len();
                t.retain(|x| x != variant);
                if t.len() == before {
                    return Err(WriteError::Invalid(format!("'{}' doesn't include {variant}.", def.name)));
                }
                let v = if t.is_empty() { PropertyValue::Null } else { PropertyValue::StringArray(t) };
                nodes::set_prop(c, rec.id, &def.name, v).await?;
                c.emit_patch(rec.id, Some(&def.name), Some(Json::String(variant.clone())), None, true).await?;
                history::record(c, Entry::new(rec.id, Op::Patch).field(&def.name).old(Json::String(variant.clone()))).await?;
            }
            other => {
                let child = item_id(c, other)?;
                remove_owned(c, rec, def, child).await?;
            }
        }
        c.mark_written(rec.id);
    }
    for a in &p.add {
        add_choice(c, rec.id, def, a).await?;
    }
    for u in &p.update {
        let child = item_id(c, u)?;
        if !nodes::targets(c, rec.id, &def.name).await?.contains(&child) {
            return Err(WriteError::Invalid(format!("{child} isn't in '{}'.", def.name)));
        }
        let child_rec = nodes::lock_read(c, child).await?;
        nodes::check_rev(c, &child_rec, expect_rev_of(u))?;
        if child_rec.ty.as_deref() != Some(name.as_str()) || &child_rec.plugin != plugin || child_rec.scheme != *version {
            return Err(needs_migration(&child_rec));
        }
        note_child_path(c, rec.id, &def.name, child);
        update_fields(c, &child_rec, u).await?;
    }
    Ok(())
}

/// Removes every choice in a type field: its tag and any value nodes.
async fn clear_type(c: &mut WriteCtx, rec: &NodeRec, def: &FieldDef) -> Result<(), WriteError> {
    let cur = nodes::read(c, rec.id).await?;
    for t in tags(&cur, &def.name) {
        c.emit_patch(rec.id, Some(&def.name), Some(Json::String(t.clone())), None, true).await?;
        history::record(c, Entry::new(rec.id, Op::Patch).field(&def.name).old(Json::String(t))).await?;
    }
    if cur.props.contains_key(&def.name) {
        nodes::set_prop(c, rec.id, &def.name, PropertyValue::Null).await?;
        c.mark_written(rec.id);
    }
    for child in nodes::targets(c, rec.id, &def.name).await? {
        remove_owned(c, rec, def, child).await?;
    }
    Ok(())
}

async fn add_choice(c: &mut WriteCtx, owner: ObjId, def: &FieldDef, item: &Json) -> Result<(), WriteError> {
    let FieldTarget::Type { plugin, name, version } = &def.target else { unreachable!() };
    let (variant, _) = parse_type_value(&def.name, item)?;
    let variant = schema::resolve_choice(plugin, name, &variant, *version)?;
    match schema::type_variant_fields(plugin, name, &variant, *version)? {
        None => {
            let cur = nodes::read(c, owner).await?;
            let mut t = tags(&cur, &def.name);
            if !def.many && (!t.is_empty() || !nodes::targets(c, owner, &def.name).await?.is_empty()) {
                return Err(WriteError::Invalid(format!("'{}' already has a choice; use \"set\" to change it.", def.name)));
            }
            t.push(variant.clone());
            let v = if def.many { PropertyValue::StringArray(t) } else { PropertyValue::String(variant.clone()) };
            nodes::set_prop(c, owner, &def.name, v).await?;
            c.emit_patch(owner, Some(&def.name), None, Some(Json::String(variant.clone())), true).await?;
            history::record(c, Entry::new(owner, Op::Patch).field(&def.name).new_value(Json::String(variant))).await?;
        }
        Some(_) => {
            if !def.many {
                let cur = nodes::read(c, owner).await?;
                if !tags(&cur, &def.name).is_empty() || !nodes::targets(c, owner, &def.name).await?.is_empty() {
                    return Err(WriteError::Invalid(format!("'{}' already has a choice; use \"set\" to change it.", def.name)));
                }
            }
            let v = add_item(c, owner, def, item).await?;
            history::record(c, Entry::new(owner, Op::Patch).field(&def.name).new_value(id_json(v))).await?;
        }
    }
    c.mark_written(owner);
    Ok(())
}

async fn patch_entity(c: &mut WriteCtx, rec: &NodeRec, def: &FieldDef, p: &FieldPatch) -> Result<(), WriteError> {
    let FieldTarget::Entity { plugin, name, version } = &def.target else { unreachable!() };
    let owned = def.is_owned();
    let mut removing: Vec<ObjId> = Vec::new();
    if p.set.is_some() {
        if def.many {
            return Err(WriteError::Invalid(format!("'{}' is a list; use \"add\" and \"remove\".", def.name)));
        }
        removing = nodes::targets(c, rec.id, &def.name).await?;
    }
    for r in &p.remove {
        let id = match (owned, r.get("identifier").and_then(Json::as_str)) {
            (false, Some(v)) => ident::lookup(c, plugin, name, v).await?,
            _ => item_id(c, r)?,
        };
        removing.push(id);
    }
    let current = nodes::targets(c, rec.id, &def.name).await?;
    for id in removing {
        if !current.contains(&id) {
            return Err(WriteError::Invalid(format!("{id} isn't in '{}'.", def.name)));
        }
        if owned {
            remove_owned(c, rec, def, id).await?;
        } else {
            nodes::unlink(c, rec.id, &def.name, id).await?;
            c.emit_patch(rec.id, Some(&def.name), Some(id_json(id)), None, true).await?;
            history::record(c, Entry::new(rec.id, Op::Patch).field(&def.name).old(id_json(id))).await?;
            c.mark_written(rec.id);
        }
    }

    let mut adds: Vec<&Json> = p.add.iter().collect();
    if let Some(v) = &p.set {
        if !v.is_null() {
            adds.insert(0, v);
        }
    }
    for item in adds {
        let now = nodes::targets(c, rec.id, &def.name).await?;
        if !owned && already_linked(c, item, &now)?.is_some() {
            continue;
        }
        if !def.many && !now.is_empty() {
            return Err(WriteError::Invalid(format!(
                "'{}' already has a value. Remove it first, or use \"set\" to replace it.",
                def.name
            )));
        }
        let added = add_item(c, rec.id, def, item).await?;
        if !owned {
            c.emit_patch(rec.id, Some(&def.name), None, Some(id_json(added)), true).await?;
        }
        history::record(c, Entry::new(rec.id, Op::Patch).field(&def.name).new_value(id_json(added))).await?;
        c.mark_written(rec.id);
    }

    for u in &p.update {
        if !owned {
            return Err(WriteError::Invalid(format!(
                "'{}' points at other records. Change them directly instead.",
                def.name
            )));
        }
        let child = item_id(c, u)?;
        if !nodes::targets(c, rec.id, &def.name).await?.contains(&child) {
            return Err(WriteError::Invalid(format!("{child} isn't in '{}'.", def.name)));
        }
        let child_rec = nodes::lock_read(c, child).await?;
        nodes::check_rev(c, &child_rec, expect_rev_of(u))?;
        let (pp, pn, pv) = match (&def.edge, def.via) {
            (Some(FieldTarget::Entity { plugin, name, version }), true) => (plugin, name, version),
            _ => (plugin, name, version),
        };
        if &child_rec.plugin != pp || &child_rec.entity != pn || child_rec.scheme != *pv {
            return Err(needs_migration(&child_rec));
        }
        c.check_write(&child_rec.plugin, &child_rec.entity)?;
        note_child_path(c, rec.id, &def.name, child);
        update_fields(c, &child_rec, u).await?;
    }
    Ok(())
}

/// The `_id` of a ref item that is already linked, so linking it again is
/// a no-op that takes no lock (D49).
fn already_linked(c: &WriteCtx, item: &Json, now: &[ObjId]) -> Result<Option<ObjId>, WriteError> {
    let id = match item {
        Json::String(s) => Some(c.resolve_id(s)?),
        _ => match item.get("_id").and_then(Json::as_str) {
            Some(s) => Some(c.resolve_id(s)?),
            None => None,
        },
    };
    Ok(id.filter(|i| now.contains(i)))
}

/// Remembers that `child` sits in `owner.field`, for its events.
fn note_child_path(c: &mut WriteCtx, owner: ObjId, field: &str, child: ObjId) {
    let mut p = c.paths.get(&owner).cloned().unwrap_or_default();
    p.push((owner, field.to_string()));
    c.note_path(child, p);
}

/// Deletes an owned item (and what it owns) from `owner.field`.
async fn remove_owned(c: &mut WriteCtx, owner: &NodeRec, def: &FieldDef, child: ObjId) -> Result<(), WriteError> {
    note_child_path(c, owner.id, &def.name, child);
    c.emit_patch(owner.id, Some(&def.name), Some(id_json(child)), None, true).await?;
    delete::delete_closure(c, child, Some(owner.id)).await?;
    history::record(c, Entry::new(owner.id, Op::Patch).field(&def.name).old(id_json(child))).await?;
    c.mark_written(owner.id);
    Ok(())
}

/// Edits the scalar and single choice fields of an existing item.
fn update_fields<'a>(c: &'a mut WriteCtx, rec: &'a NodeRec, u: &'a Json) -> BoxFuture<'a, Result<(), WriteError>> {
    Box::pin(update_fields_inner(c, rec, u))
}

async fn update_fields_inner(c: &mut WriteCtx, rec: &NodeRec, u: &Json) -> Result<(), WriteError> {
    let empty = Map::new();
    let obj = u.as_object().unwrap_or(&empty);
    for (key, value) in obj {
        if key == "_id" || key == "expectRev" {
            continue;
        }
        let def = rec.field(key)?;
        let sub = FieldPatch { set: Some(value.clone()), ..Default::default() };
        match def.target {
            FieldTarget::Scalar { .. } if def.derived.is_none() => {
                let fresh = nodes::read(c, rec.id).await?;
                patch_scalar(c, &fresh, &def, &sub).await?
            }
            FieldTarget::Type { .. } if !def.many => patch_type(c, rec, &def, &sub).await?,
            _ => {
                return Err(WriteError::Invalid(format!(
                    "'{key}' can't be changed this way. Change it on the {} directly.",
                    rec.entity
                )))
            }
        }
        check_required(c, rec.id, &def).await?;
    }
    Ok(())
}

fn item_id(c: &WriteCtx, item: &Json) -> Result<ObjId, WriteError> {
    match item {
        Json::String(s) => c.resolve_id(s),
        _ => item
            .get("_id")
            .and_then(Json::as_str)
            .ok_or_else(|| WriteError::Invalid("Say which item you mean, with its \"_id\".".into()))
            .and_then(|s| c.resolve_id(s)),
    }
}

fn expect_rev_of(u: &Json) -> Option<i64> {
    u.get("expectRev").and_then(Json::as_i64)
}

fn needs_migration(rec: &NodeRec) -> WriteError {
    WriteError::NeedsMigration(format!(
        "This {} was saved under an older version of its plugin's schema and has to be updated before it can be edited.",
        rec.entity
    ))
}
