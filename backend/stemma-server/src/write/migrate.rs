/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Moving a record to a newer scheme (4c): the `Rescheme` op.
//!
//! **A plugin migration** gives the record's owned tree as the plugin's
//! `migrate` returned it, in the shape [`tree_json`] produces:
//!
//! ```json
//! { "_id": "...", "_entity": "Person", "names": [ { "_id": "...", ... }, { "...": "a new Name, no _id" } ],
//!   "events": [ { "edge": { "_id": "..." }, "target": { "_id": "..." } } ],
//!   "type": "Birth", "kind": { "variant": "Custom", "payload": { ... } } }
//! ```
//!
//! It is checked against the target scheme first: an `_id` in an owned
//! position must come from the record's own tree (else `Forbidden`), and a
//! kept node keeps its entity. Refs are links, locked and checked as any
//! link is. Then kept nodes get their new values and their position's
//! scheme, new nodes are created, and nodes left out are deleted, which
//! other records' references may block (2g).
//!
//! **A pin-only migration** (`tree` is `null`) is done by the host alone:
//! when only the dependency schemes changed, it checks every owned node of
//! another plugin is already on the scheme its position now pins, then
//! moves the record's own nodes to `to`.

use super::create::{is_blob_field, list_property, note_blobs, parse_type_value, resolve_ref, scalar_value};
use super::history::{self, Entry, Op};
use super::nodes::{self, ids_param, NodeRec};
use super::tree::{self, Tree};
use super::{delete, ident, BoxFuture, ObjId, WriteCtx, WriteError};
use crate::convert::property_to_json;
use crate::schema::{self, FieldDef, FieldTarget, PluginId};
use query_builder::values::PropertyValue;
use query_builder::{query, quote_name};
use serde_json::{json, Map, Value as Json};
use std::collections::{BTreeSet, HashMap};
use uuid::Uuid;

fn invalid(m: impl Into<String>) -> WriteError {
    WriteError::Invalid(m.into())
}

/// A node's owned tree as JSON, for `migrate` (4c step 2): every node with
/// its `_id`, refs as `{ "_id" }`.
pub fn tree_json<'a>(c: &'a mut WriteCtx, t: &'a Tree, id: ObjId) -> BoxFuture<'a, Result<Json, WriteError>> {
    Box::pin(async move {
        let n = &t.nodes[&id];
        let mut out = Map::new();
        out.insert("_id".into(), json!(n.id));
        out.insert("_entity".into(), json!(n.entity));
        out.insert("_scheme".into(), json!(n.scheme));
        let fields = n.fields()?;
        for f in fields.iter().filter(|f| f.derived.is_none()) {
            match &f.target {
                FieldTarget::Scalar { .. } => {
                    if let Some(v) = n.props.get(&f.name).filter(|v| **v != PropertyValue::Null) {
                        out.insert(f.name.clone(), property_to_json(v.clone()));
                    }
                }
                FieldTarget::Type { .. } => {
                    let mut items: Vec<Json> = match n.props.get(&f.name) {
                        Some(PropertyValue::String(s)) => vec![json!(s)],
                        Some(PropertyValue::StringArray(a)) => a.iter().map(|s| json!(s)).collect(),
                        _ => Vec::new(),
                    };
                    for child in t.children_in(id, &f.name) {
                        let body = tree_json(c, t, child).await?;
                        items.push(json!({ "_id": child, "variant": t.nodes[&child].entity, "payload": body }));
                    }
                    put(&mut out, f, items);
                }
                FieldTarget::Entity { .. } if f.via => {
                    let mut items = Vec::new();
                    for edge in t.children_in(id, &f.name) {
                        let body = tree_json(c, t, edge).await?;
                        let q = query!("MATCH (e:Obj {_id: $e})-[:HAS_TARGET]->(x:Obj) RETURN x._id AS id").param("e", edge.to_string());
                        let target = c.read(q).await?.rows.iter().find_map(|r| nodes::id_col(r, "id"));
                        items.push(json!({ "edge": body, "target": target.map(|x| json!({ "_id": x })).unwrap_or(Json::Null) }));
                    }
                    put(&mut out, f, items);
                }
                FieldTarget::Entity { .. } if f.is_owned() => {
                    let mut items = Vec::new();
                    for child in t.children_in(id, &f.name) {
                        items.push(tree_json(c, t, child).await?);
                    }
                    put(&mut out, f, items);
                }
                FieldTarget::Entity { .. } => {
                    let items = nodes::targets(c, id, &f.name).await?.into_iter().map(|x| json!({ "_id": x })).collect();
                    put(&mut out, f, items);
                }
            }
        }
        Ok(Json::Object(out))
    })
}

fn put(out: &mut Map<String, Json>, f: &FieldDef, mut items: Vec<Json>) {
    if f.many {
        out.insert(f.name.clone(), Json::Array(items));
    } else if !items.is_empty() {
        out.insert(f.name.clone(), items.remove(0));
    }
}

/// Where a node of the new tree goes.
#[derive(Debug, Clone)]
struct Position {
    plugin: PluginId,
    entity: String,
    ty: Option<String>,
    scheme: i64,
}

#[derive(Debug, Default)]
struct Planned {
    keep: Option<ObjId>,
    pos: Option<Position>,
    props: Vec<(String, PropertyValue)>,
    owned: Vec<(String, Planned)>,
    refs: Vec<(String, Json)>,
    vias: Vec<(String, Planned, Json)>,
}

struct Planner<'a> {
    old: &'a Tree,
    kept: BTreeSet<ObjId>,
}

impl Planner<'_> {
    fn plan<'b>(&'b mut self, c: &'b mut WriteCtx, node: &'b Json, pos: Position) -> BoxFuture<'b, Result<Planned, WriteError>> {
        Box::pin(async move {
            let obj = node.as_object().ok_or_else(|| invalid(format!("Each {} in the updated record should be a set of fields.", pos.entity)))?;
            let keep = match obj.get("_id") {
                None | Some(Json::Null) => None,
                Some(v) => {
                    let id = v.as_str().and_then(|s| Uuid::parse_str(s).ok()).ok_or_else(|| invalid("An `_id` in the updated record isn't valid."))?;
                    let Some(old) = self.old.nodes.get(&id) else {
                        return Err(WriteError::Forbidden(format!(
                            "The updated record claims {id} as one of its own parts, but it isn't."
                        )));
                    };
                    if old.entity != pos.entity || old.ty != pos.ty {
                        return Err(invalid(format!("{id} was a {}, and can't become a {}.", old.entity, pos.entity)));
                    }
                    if !self.kept.insert(id) {
                        return Err(invalid(format!("{id} appears twice in the updated record.")));
                    }
                    Some(id)
                }
            };
            if pos.ty.is_none() {
                c.check_write(&pos.plugin, &pos.entity)?;
            }
            let fields = schema::node_fields(&pos.plugin, &pos.entity, pos.ty.as_deref(), pos.scheme)?;
            for k in obj.keys().filter(|k| !k.starts_with('_')) {
                if !fields.iter().any(|f| &f.name == k && f.derived.is_none()) {
                    return Err(invalid(format!("A {} has no field called '{k}'.", pos.entity)));
                }
            }
            let mut out = Planned { keep, pos: Some(pos.clone()), ..Default::default() };
            let session = c.session.clone();
            for f in fields.iter().filter(|f| f.derived.is_none()) {
                let given = obj.get(&f.name).filter(|v| !v.is_null());
                let items: Vec<&Json> = match given {
                    None => Vec::new(),
                    Some(Json::Array(a)) if f.many => a.iter().collect(),
                    Some(v) if !f.many => vec![v],
                    Some(_) => return Err(invalid(format!("'{}' should be a list.", f.name))),
                };
                match &f.target {
                    FieldTarget::Scalar { .. } => {
                        if let Some(v) = given {
                            out.props.push((f.name.clone(), scalar_value(&session, f, v).await?));
                        } else if !f.optional && !f.many {
                            return Err(invalid(format!("'{}' is required.", f.name)));
                        }
                    }
                    FieldTarget::Type { plugin, name, version } => {
                        let mut tags = Vec::new();
                        for item in &items {
                            let (variant, body) = parse_type_value(&f.name, item)?;
                            let variant = schema::resolve_choice(plugin, name, &variant, *version)?;
                            match schema::type_variant_fields(plugin, name, &variant, *version)? {
                                None => tags.push(PropertyValue::String(variant)),
                                Some(_) => {
                                    let mut payload = body.cloned().unwrap_or(json!({}));
                                    if let (Some(id), Some(p)) = (item.get("_id"), payload.as_object_mut()) {
                                        p.insert("_id".into(), id.clone());
                                    }
                                    let child = Position { plugin: plugin.clone(), entity: variant, ty: Some(name.clone()), scheme: *version };
                                    let planned = self.plan(c, &payload, child).await?;
                                    out.owned.push((f.name.clone(), planned));
                                }
                            }
                        }
                        if !tags.is_empty() {
                            let v = if f.many { list_property(&f.name, tags)? } else { tags.remove(0) };
                            out.props.push((f.name.clone(), v));
                        }
                        if items.is_empty() && !f.optional {
                            return Err(invalid(format!("'{}' is required.", f.name)));
                        }
                    }
                    FieldTarget::Entity { .. } if f.via => {
                        let Some(FieldTarget::Entity { plugin: ep, name: en, version: ev }) = &f.edge else {
                            return Err(invalid(format!("'{}' isn't set up correctly in the schema.", f.name)));
                        };
                        for item in &items {
                            let edge = item.get("edge").cloned().unwrap_or(json!({}));
                            let target = item.get("target").cloned().ok_or_else(|| invalid(format!("Each entry in '{}' needs a 'target'.", f.name)))?;
                            let pos = Position { plugin: ep.clone(), entity: en.clone(), ty: None, scheme: *ev };
                            let planned = self.plan(c, &edge, pos).await?;
                            out.vias.push((f.name.clone(), planned, target));
                        }
                        if items.is_empty() && !f.optional {
                            return Err(invalid(format!("'{}' is required.", f.name)));
                        }
                    }
                    FieldTarget::Entity { plugin, name, version } if f.is_owned() => {
                        for item in &items {
                            let pos = Position { plugin: plugin.clone(), entity: name.clone(), ty: None, scheme: *version };
                            let planned = self.plan(c, item, pos).await?;
                            out.owned.push((f.name.clone(), planned));
                        }
                        if items.is_empty() && !f.optional {
                            return Err(invalid(format!("'{}' is required.", f.name)));
                        }
                    }
                    FieldTarget::Entity { .. } => {
                        for item in &items {
                            out.refs.push((f.name.clone(), (*item).clone()));
                        }
                        if items.is_empty() && !f.optional {
                            return Err(invalid(format!("'{}' is required.", f.name)));
                        }
                    }
                }
            }
            Ok(out)
        })
    }
}

fn build<'a>(c: &'a mut WriteCtx, old: &'a Tree, p: &'a Planned, parent: Option<(ObjId, &'a str)>) -> BoxFuture<'a, Result<ObjId, WriteError>> {
    Box::pin(async move {
        let pos = p.pos.as_ref().ok_or_else(|| invalid("The updated record is incomplete."))?;
        let fields = schema::node_fields(&pos.plugin, &pos.entity, pos.ty.as_deref(), pos.scheme)?;
        let blob = |k: &str| fields.iter().find(|f| f.name == k).filter(|f| is_blob_field(f)).cloned();
        let id = match p.keep {
            Some(id) => {
                let was = &old.nodes[&id];
                for (k, v) in was.props.iter().filter(|(k, _)| !k.starts_with('_')) {
                    if let Some(f) = blob(k) {
                        note_blobs(c, &f, v, false);
                    }
                }
                let mut cy = String::from("MATCH (n:Obj {_id: $id}) SET n._scheme = $scheme");
                for k in was.props.keys().filter(|k| !k.starts_with('_')) {
                    cy.push_str(&format!(", n.{} = null", quote_name(k)));
                }
                c.write(query!(cy).param("id", id.to_string()).param("scheme", pos.scheme)).await?;
                for (k, v) in &p.props {
                    nodes::set_prop(c, id, k, v.clone()).await?;
                }
                c.mark_written(id);
                id
            }
            None => {
                let id = Uuid::now_v7();
                let names: Vec<String> = p.props.iter().map(|(k, _)| k.clone()).collect();
                let cy = super::create::insert_cypher(&pos.plugin, &pos.entity, &names, pos.ty.is_some(), false, c.import.is_some());
                let mut q = query!(cy)
                    .param("id", id.to_string())
                    .param("plugin", pos.plugin.as_str())
                    .param("entity", pos.entity.clone())
                    .param("scheme", pos.scheme);
                if let Some(t) = &pos.ty {
                    q = q.param("type", t.clone());
                }
                if let Some(i) = c.import {
                    q = q.param("import", i.to_string());
                }
                for (i, (_, v)) in p.props.iter().enumerate() {
                    q = q.param(&format!("p{i}"), v.clone());
                }
                c.write(q).await?;
                c.created.insert(id);
                c.locked.insert(id);
                id
            }
        };
        for (k, v) in &p.props {
            if let Some(f) = blob(k) {
                note_blobs(c, &f, v, true);
                c.blob_nodes.insert(id);
            }
        }
        if let Some((owner, field)) = parent {
            nodes::link(c, owner, field, id).await?;
        }
        if p.keep.is_none() {
            let rec = NodeRec {
                id,
                rev: 1,
                plugin: pos.plugin.clone(),
                entity: pos.entity.clone(),
                ty: pos.ty.clone(),
                scheme: pos.scheme,
                root: false,
                props: p.props.iter().cloned().collect(),
            };
            c.emit_create(&rec);
        } else {
            c.emit_migrated(id).await?;
        }
        let saved = c.ancestry.clone();
        for (field, child) in &p.owned {
            c.ancestry = saved.clone();
            c.ancestry.push((id, field.clone()));
            build(c, old, child, Some((id, field))).await?;
        }
        c.ancestry = saved.clone();
        for (field, edge, target) in &p.vias {
            c.ancestry = saved.clone();
            c.ancestry.push((id, field.clone()));
            let edge_id = build(c, old, edge, Some((id, field))).await?;
            let def = fields.iter().find(|f| &f.name == field).ok_or_else(|| invalid(format!("'{field}' is missing")))?;
            let FieldTarget::Entity { plugin, name, version } = &def.target else { continue };
            let t = resolve_ref(c, plugin, name, *version, target).await?;
            nodes::link_target(c, edge_id, t).await?;
        }
        c.ancestry = saved;
        for (field, target) in &p.refs {
            let def = fields.iter().find(|f| &f.name == field).ok_or_else(|| invalid(format!("'{field}' is missing")))?;
            let FieldTarget::Entity { plugin, name, version } = &def.target else { continue };
            let t = resolve_ref(c, plugin, name, *version, target).await?;
            nodes::link(c, id, field, t).await?;
        }
        Ok(id)
    })
}

/// Applies a migration to the record (or owned part) `id`.
pub async fn rescheme(c: &mut WriteCtx, id: ObjId, to: i64, new_tree: &Json) -> Result<(), WriteError> {
    let path = nodes::lock_root(c, id).await?;
    let old = tree::load(c, id).await?;
    nodes::lock(c, &old.ids()).await?;
    let top = old.nodes[&id].clone();
    if new_tree.is_null() {
        return pin_only(c, &old, &top, to, path.root).await;
    }
    let pos = Position { plugin: top.plugin.clone(), entity: top.entity.clone(), ty: top.ty.clone(), scheme: to };
    schema::published(&pos.plugin, to)?;
    let mut planner = Planner { old: &old, kept: BTreeSet::new() };
    let planned = planner.plan(c, new_tree, pos).await?;
    if planned.keep != Some(id) {
        return Err(invalid("The updated record must keep its own `_id`."));
    }
    let kept = planner.kept;

    let ids = old.ids();
    let q = query!(
        "MATCH (n:Obj)-[r:HAS_VALUE|HAS_TARGET]->(m:Obj) WHERE n._id IN $kept OR (n._id IN $all AND m._id IN $kept) DELETE r"
    )
    .param("kept", ids_param(&kept.iter().copied().collect::<Vec<_>>()))
    .param("all", ids_param(&ids));
    c.write(q).await?;

    let parent_of: HashMap<ObjId, ObjId> =
        old.children.iter().flat_map(|(p, cs)| cs.iter().map(move |(_, ch)| (*ch, *p))).collect();
    let gone: Vec<ObjId> = ids
        .iter()
        .filter(|x| !kept.contains(x))
        .filter(|x| parent_of.get(x).is_none_or(|p| kept.contains(p)))
        .copied()
        .collect();

    let saved = std::mem::replace(&mut c.ancestry, path.owners.clone());
    let built = build(c, &old, &planned, None).await;
    c.ancestry = saved;
    built?;

    for g in gone {
        let still = query!("MATCH (n:Obj {_id: $id}) RETURN n._id AS id").param("id", g.to_string());
        if c.read(still).await?.rows.is_empty() {
            continue;
        }
        c.note_path(g, path.owners.clone());
        delete::delete_closure(c, g, None).await?;
    }
    for k in &kept {
        let e = Entry::new(*k, Op::Migrate).old(json!(old.nodes[k].scheme)).new_value(json!(to));
        history::record(c, e).await?;
    }
    ident::sync(c, path.root).await?;
    c.touched_roots.insert(path.root);
    Ok(())
}

/// The scheme each node of `t` should be on, by its position under a top
/// node on `to`.
fn expected(t: &Tree, top: ObjId, to: i64) -> Result<HashMap<ObjId, i64>, WriteError> {
    let mut out = HashMap::from([(top, to)]);
    let mut todo = vec![top];
    while let Some(id) = todo.pop() {
        let n = &t.nodes[&id];
        let fields = schema::node_fields(&n.plugin, &n.entity, n.ty.as_deref(), out[&id])?;
        for (field, child) in t.children.get(&id).cloned().unwrap_or_default() {
            let def = fields.iter().find(|f| f.name == field);
            let want = match def.map(|d| (&d.target, &d.edge, d.via)) {
                Some((_, Some(FieldTarget::Entity { version, .. }), true)) => *version,
                Some((FieldTarget::Entity { version, .. } | FieldTarget::Type { version, .. }, _, _)) => *version,
                _ => t.nodes[&child].scheme,
            };
            out.insert(child, want);
            todo.push(child);
        }
    }
    Ok(out)
}

async fn pin_only(c: &mut WriteCtx, t: &Tree, top: &NodeRec, to: i64, root: ObjId) -> Result<(), WriteError> {
    let want = expected(t, top.id, to)?;
    let mut behind = Vec::new();
    for (id, scheme) in &want {
        let n = &t.nodes[id];
        if n.plugin != top.plugin && n.scheme != *scheme {
            behind.push(format!("{} {id}", n.entity));
        }
    }
    if !behind.is_empty() {
        behind.sort();
        return Err(WriteError::NeedsMigration(format!(
            "Some parts of this record come from another plugin and have to be updated first: {}.",
            behind.join(", ")
        )));
    }
    let own: Vec<ObjId> = t.nodes.values().filter(|n| n.plugin == top.plugin && n.scheme != to).map(|n| n.id).collect();
    if own.is_empty() {
        return Ok(());
    }
    let q = query!("UNWIND $ids AS x MATCH (n:Obj {_id: x}) SET n._scheme = $to").param("ids", ids_param(&own)).param("to", to);
    c.write(q).await?;
    for id in own {
        history::record(c, Entry::new(id, Op::Migrate).old(json!(t.nodes[&id].scheme)).new_value(json!(to))).await?;
        c.mark_written(id);
        c.emit_migrated(id).await?;
    }
    ident::sync(c, root).await?;
    c.touched_roots.insert(root);
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn statements_parse() {
        for cy in [
            "MATCH (n:Obj)-[r:HAS_VALUE|HAS_TARGET]->(m:Obj) WHERE n._id IN $kept OR (n._id IN $all AND m._id IN $kept) DELETE r",
            "MATCH (n:Obj {_id: $id}) SET n._scheme = $scheme, n.`full text` = null",
        ] {
            query_builder::Query::parse(cy).unwrap_or_else(|e| panic!("{cy}: {e}"));
        }
    }
}
