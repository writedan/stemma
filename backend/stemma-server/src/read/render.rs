/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Turning stored records into JSON with a [`Selection`] (3a).
//!
//! Records are read a level at a time: every record at one level of the
//! selection is read with the same statement, so a page of 500 search
//! results costs a handful of statements, not thousands.
//!
//! Each record is read under its own `(_plugin, _scheme)`, never what the
//! field leading to it expects, so older records stay readable after later
//! schema changes.
//!
//! Every record shows `_id`, `_rev`, `_plugin`, `_entity` and `_scheme`; a
//! top-level record also shows `_container`, the record it has been merged
//! into, if any (phase 6). An entity field named without a sub-selection
//! is *collapsed* to `{ _id, _entity, _identifiers, summary }`: enough to
//! show it in a list and open it.

use super::ReadCtx;
use crate::blobs;
use crate::convert::property_to_json;
use crate::scalars::HostScalar;
use crate::schema::{self, expected_shape, FieldDef, FieldTarget, Selection, SelectionItem};
use crate::write::nodes::{id_col, ids_param, NodeRec};
use crate::write::{BoxFuture, ObjId, WriteError};
use query_builder::query;
use query_builder::values::{PropertyValue, RowValue};
use serde_json::{json, Map, Value as Json};
use std::collections::{BTreeMap, HashMap, HashSet};

const SHOWN: [&str; 5] = ["_id", "_rev", "_plugin", "_entity", "_scheme"];

fn db(e: impl std::fmt::Display) -> WriteError {
    WriteError::Database(anyhow::anyhow!("{e}"))
}

pub async fn fetch_many(rc: &mut ReadCtx, ids: &[ObjId]) -> Result<HashMap<ObjId, NodeRec>, WriteError> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let q = query!("MATCH (n:Obj) WHERE n._id IN $ids RETURN n").param("ids", ids_param(ids));
    let mut out = HashMap::new();
    for n in rc.read(q).await?.nodes_for("n") {
        let rec = NodeRec::from_node(&n)?;
        out.insert(rec.id, rec);
    }
    Ok(out)
}

pub async fn fetch(rc: &mut ReadCtx, id: ObjId) -> Result<NodeRec, WriteError> {
    fetch_many(rc, &[id]).await?.remove(&id).ok_or_else(|| WriteError::NotFound(format!("There is no record {id}.")))
}

/// Pairs of (record, what its `hop` leads to), the targets in `_id` order.
/// A forward hop follows a field; an inverse hop (`^Entity.field`) follows
/// it backwards, to `Entity`s only.
async fn step(rc: &mut ReadCtx, from: &[ObjId], hop: &str) -> Result<Vec<(ObjId, NodeRec)>, WriteError> {
    if from.is_empty() {
        return Ok(Vec::new());
    }
    let q = match hop.strip_prefix('^') {
        Some(rest) => {
            let (entity, field) = rest.split_once('.').ok_or_else(|| db(format!("malformed inverse derive hop '{hop}'")))?;
            query!(
                "MATCH (m:Obj)-[:HAS_VALUE {name: $field}]->(n:Obj) WHERE n._id IN $ids AND m._entity = $entity \
                 RETURN n._id AS from, m ORDER BY m._id"
            )
            .param("field", field)
            .param("entity", entity)
        }
        None => query!("MATCH (n:Obj)-[:HAS_VALUE {name: $field}]->(m:Obj) WHERE n._id IN $ids RETURN n._id AS from, m ORDER BY m._id")
            .param("field", hop),
    }
    .param("ids", ids_param(from));
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for row in rc.read(q).await?.rows {
        let (Some(from), Some(RowValue::Node(m))) = (id_col(&row, "from"), row.columns.get("m")) else { continue };
        let m = NodeRec::from_node(m)?;
        if seen.insert((from, m.id)) {
            out.push((from, m));
        }
    }
    Ok(out)
}

fn grouped(pairs: Vec<(ObjId, NodeRec)>) -> HashMap<ObjId, Vec<NodeRec>> {
    let mut out: HashMap<ObjId, Vec<NodeRec>> = HashMap::new();
    for (from, m) in pairs {
        out.entry(from).or_default().push(m);
    }
    out
}

async fn edge_targets(rc: &mut ReadCtx, edges: &[ObjId]) -> Result<HashMap<ObjId, NodeRec>, WriteError> {
    if edges.is_empty() {
        return Ok(HashMap::new());
    }
    let q = query!("MATCH (e:Obj)-[:HAS_TARGET]->(t:Obj) WHERE e._id IN $ids RETURN e._id AS from, t").param("ids", ids_param(edges));
    let mut out = HashMap::new();
    for row in rc.read(q).await?.rows {
        if let (Some(from), Some(RowValue::Node(t))) = (id_col(&row, "from"), row.columns.get("t")) {
            out.insert(from, NodeRec::from_node(t)?);
        }
    }
    Ok(out)
}

/// The container each of `ids` has been merged into, if any.
async fn containers_of(rc: &mut ReadCtx, ids: &[ObjId]) -> Result<HashMap<ObjId, ObjId>, WriteError> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let q = query!("MATCH (x:Obj)-[:MEMBER]->(n:Obj) WHERE n._id IN $ids RETURN n._id AS id, x._id AS c").param("ids", ids_param(ids));
    Ok(rc.read(q).await?.rows.iter().filter_map(|r| Some((id_col(r, "id")?, id_col(r, "c")?))).collect())
}

/// The identifier values of each record, oldest first: what is at the end
/// of its entity's `identify` chain. Records that can't be identified have
/// none.
pub async fn identifiers(rc: &mut ReadCtx, nodes: &[&NodeRec]) -> Result<HashMap<ObjId, Vec<String>>, WriteError> {
    let mut groups: BTreeMap<(String, String, i64), Vec<&NodeRec>> = BTreeMap::new();
    for n in nodes.iter().filter(|n| n.ty.is_none()) {
        groups.entry((n.plugin.to_string(), n.entity.clone(), n.scheme)).or_default().push(n);
    }
    let mut out: HashMap<ObjId, Vec<String>> = HashMap::new();
    for ((_, _, scheme), members) in groups {
        let first = members[0];
        if !schema::is_identifiable(&first.plugin, &first.entity, scheme)? {
            continue;
        }
        let chain = schema::identify_chain(&first.plugin, &first.entity, scheme)?;
        if chain.hops.is_empty() {
            for n in members {
                out.insert(n.id, values_of(n.props.get(&chain.terminal_property)));
            }
            continue;
        }
        let ids: Vec<ObjId> = members.iter().map(|n| n.id).collect();
        let mut q = query!(identify_cypher(chain.hops.len())).param("ids", ids_param(&ids));
        for (i, (hop, _)) in chain.hops.iter().enumerate() {
            q = q.param(&format!("h{i}"), hop.as_str());
        }
        for row in rc.read(q).await?.rows {
            let (Some(id), Some(RowValue::Node(leaf))) = (id_col(&row, "id"), row.columns.get("leaf")) else { continue };
            out.entry(id).or_default().extend(values_of(leaf.properties.get(&chain.terminal_property)));
        }
    }
    Ok(out)
}

/// The statement that follows an identify chain of `hops` hops.
pub(crate) fn identify_cypher(hops: usize) -> String {
    let mut cy = String::from("MATCH (n:Obj) WHERE n._id IN $ids MATCH (n)");
    for i in 0..hops {
        cy.push_str(&format!("-[:HAS_VALUE {{name: $h{i}}}]->(x{i}:Obj)"));
    }
    let last = hops.saturating_sub(1);
    cy.push_str(&format!(" RETURN n._id AS id, x{last} AS leaf ORDER BY x{last}._id"));
    cy
}

fn values_of(p: Option<&PropertyValue>) -> Vec<String> {
    match p {
        Some(PropertyValue::String(s)) => vec![s.clone()],
        Some(PropertyValue::Integer(i)) => vec![i.to_string()],
        Some(PropertyValue::StringArray(a)) => a.clone(),
        _ => Vec::new(),
    }
}

/// Each record collapsed to `{ _id, _entity, _identifiers, summary }`.
pub async fn collapse(rc: &mut ReadCtx, nodes: &[&NodeRec]) -> Result<HashMap<ObjId, Json>, WriteError> {
    let idents = identifiers(rc, nodes).await?;
    let labels = super::summary::summaries(rc, nodes).await?;
    Ok(nodes
        .iter()
        .map(|n| {
            let ids = idents.get(&n.id).cloned().unwrap_or_default();
            let label = labels.get(&n.id).cloned().unwrap_or_else(|| super::summary::fallback(n, &ids));
            (n.id, json!({ "_id": n.id, "_entity": n.entity, "_identifiers": ids, "summary": label }))
        })
        .collect())
}

fn header(n: &NodeRec) -> Map<String, Json> {
    let mut out = Map::new();
    for k in SHOWN {
        if let Some(v) = n.props.get(k) {
            out.insert(k.to_string(), property_to_json(v.clone()));
        }
    }
    out
}

fn plain_text(v: &Json) -> String {
    match v {
        Json::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// One scalar value, shown for a person when asked to be.
async fn show_one(rc: &ReadCtx, def: &FieldDef, v: Json) -> Json {
    let Some(locale) = rc.shown.display.as_deref() else { return v };
    let display = match def.target.host_scalar() {
        Some(HostScalar::Blob) => {
            let size = match v.as_str() {
                Some(h) => blobs::store().stat(h).await.ok().flatten().map(|e| e.size),
                None => None,
            };
            let given = match size {
                Some(size) => json!({ "hash": v, "size": size }),
                None => v.clone(),
            };
            HostScalar::Blob.format(&given, locale).unwrap_or_else(|_| plain_text(&v))
        }
        Some(h) => h.format(&v, locale).unwrap_or_else(|_| plain_text(&v)),
        None => crate::plugins::scalars::format(&rc.session, &def.target, std::slice::from_ref(&v), locale)
            .await
            .ok()
            .and_then(|mut shown| shown.pop().flatten())
            .unwrap_or_else(|| plain_text(&v)),
    };
    json!({ "value": v, "display": display })
}

async fn show_scalar(rc: &ReadCtx, def: &FieldDef, p: Option<&PropertyValue>) -> Json {
    let Some(p) = p.cloned().filter(|p| *p != PropertyValue::Null) else { return Json::Null };
    match property_to_json(p) {
        Json::Array(items) if rc.shown.display.is_some() => {
            let mut out = Vec::with_capacity(items.len());
            for i in items {
                out.push(show_one(rc, def, i).await);
            }
            Json::Array(out)
        }
        v => show_one(rc, def, v).await,
    }
}

fn shape(mut out: Vec<Json>, many: bool) -> Json {
    if many {
        Json::Array(out)
    } else {
        out.drain(..).next().unwrap_or(Json::Null)
    }
}

/// The choices in a type field: names, or `{ _id, _rev, variant, payload }`
/// for choices that carry details. Shown for a person, a name becomes
/// `{ value, display }` and a choice with details gains `display`.
async fn choices(rc: &ReadCtx, owner: &NodeRec, def: &FieldDef, valued: &[NodeRec]) -> Result<Vec<Json>, WriteError> {
    let label = |plugin: &schema::PluginId, ty: &str, v: &str, version: i64| schema::variant_label(plugin, ty, v, version);
    let mut out = Vec::new();
    let tags = values_of(owner.props.get(&def.name));
    for t in tags {
        match (&def.target, rc.shown.display.is_some()) {
            (FieldTarget::Type { plugin, name, version }, true) => {
                out.push(json!({ "value": t, "display": label(plugin, name, &t, *version) }))
            }
            _ => out.push(Json::String(t)),
        }
    }
    for v in valued {
        let fields = v.fields()?;
        let mut payload = Map::new();
        let mut keys: Vec<&String> = v.props.keys().filter(|k| !k.starts_with('_')).collect();
        keys.sort();
        for k in keys {
            let shown = match fields.iter().find(|f| &f.name == k) {
                Some(f) => show_scalar(rc, f, v.props.get(k)).await,
                None => v.props.get(k).cloned().map(property_to_json).unwrap_or(Json::Null),
            };
            payload.insert(k.clone(), shown);
        }
        let mut item = json!({ "_id": v.id, "_rev": v.rev, "variant": v.entity, "payload": payload });
        if rc.shown.display.is_some() {
            item["display"] = json!(label(&v.plugin, v.ty.as_deref().unwrap_or_default(), &v.entity, v.scheme));
        }
        out.push(item);
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Scalar,
    Choice,
    Entity,
    Via,
    Derived,
}

fn kind(def: &FieldDef) -> Kind {
    match (&def.derived, &def.target) {
        (Some(_), _) => Kind::Derived,
        (None, FieldTarget::Scalar { .. }) => Kind::Scalar,
        (None, FieldTarget::Type { .. }) => Kind::Choice,
        (None, FieldTarget::Entity { .. }) if def.via => Kind::Via,
        (None, FieldTarget::Entity { .. }) => Kind::Entity,
    }
}

fn shape_ok(def: &FieldDef, item: &SelectionItem) -> bool {
    match (kind(def), item) {
        (_, SelectionItem::Leaf(_)) => true,
        (Kind::Entity, SelectionItem::Ref(_)) => true,
        (Kind::Via, SelectionItem::Via(_)) => true,
        (Kind::Derived, SelectionItem::Ref(_)) => matches!(def.target, FieldTarget::Entity { .. }),
        _ => false,
    }
}

/// Renders each of `nodes` with `selection`, in order.
pub fn render<'a>(rc: &'a mut ReadCtx, nodes: &'a [NodeRec], selection: &'a Selection) -> BoxFuture<'a, Result<Vec<Json>, WriteError>> {
    Box::pin(async move {
        let mut outs: Vec<Map<String, Json>> = nodes.iter().map(header).collect();
        if nodes.is_empty() {
            return Ok(Vec::new());
        }
        let roots: Vec<ObjId> = nodes.iter().filter(|n| n.root).map(|n| n.id).collect();
        let containers = containers_of(rc, &roots).await?;
        for (out, n) in outs.iter_mut().zip(nodes) {
            if n.root {
                out.insert("_container".into(), containers.get(&n.id).map(|c| json!(c)).unwrap_or(Json::Null));
            }
        }
        let fields: Vec<Vec<FieldDef>> = nodes.iter().map(|n| n.fields()).collect::<Result<_, _>>()?;
        for item in selection {
            let name = item.field_name();
            let mut defs = Vec::with_capacity(nodes.len());
            for (n, fs) in nodes.iter().zip(&fields) {
                let def = fs
                    .iter()
                    .find(|f| f.name == name)
                    .ok_or_else(|| WriteError::Invalid(format!("A {} has no field called '{name}'.", n.entity)))?;
                if !shape_ok(def, item) {
                    return Err(WriteError::Invalid(format!(
                        "To read '{}.{name}', ask for {}.",
                        n.entity,
                        expected_shape(def)
                    )));
                }
                defs.push(def);
            }
            let values = field_values(rc, nodes, &defs, item).await?;
            for (out, v) in outs.iter_mut().zip(values) {
                out.insert(name.to_string(), v);
            }
        }
        Ok(outs.into_iter().map(Json::Object).collect())
    })
}

/// Renders the distinct records among `targets` once each, keyed by `_id`.
async fn render_distinct(rc: &mut ReadCtx, targets: Vec<&NodeRec>, item: Option<&Selection>) -> Result<HashMap<ObjId, Json>, WriteError> {
    let mut seen = HashSet::new();
    let distinct: Vec<&NodeRec> = targets.into_iter().filter(|t| seen.insert(t.id)).collect();
    match item {
        None => collapse(rc, &distinct).await,
        Some(sel) => {
            let owned: Vec<NodeRec> = distinct.into_iter().cloned().collect();
            let out = render(rc, &owned, sel).await?;
            Ok(owned.iter().map(|n| n.id).zip(out).collect())
        }
    }
}

fn sub_selection(item: &SelectionItem) -> Option<&Selection> {
    match item {
        SelectionItem::Ref(r) => Some(&r.select),
        SelectionItem::Via(v) => Some(&v.select),
        SelectionItem::Leaf(_) => None,
    }
}

async fn field_values(rc: &mut ReadCtx, nodes: &[NodeRec], defs: &[&FieldDef], item: &SelectionItem) -> Result<Vec<Json>, WriteError> {
    let name = item.field_name();
    let mut out = vec![Json::Null; nodes.len()];
    let of_kind = |k: Kind| -> Vec<usize> { (0..nodes.len()).filter(|i| kind(defs[*i]) == k).collect() };

    for i in of_kind(Kind::Scalar) {
        out[i] = show_scalar(rc, defs[i], nodes[i].props.get(name)).await;
    }

    let linked: Vec<ObjId> = (0..nodes.len()).filter(|i| matches!(kind(defs[*i]), Kind::Choice | Kind::Entity | Kind::Via)).map(|i| nodes[i].id).collect();
    let mut related = grouped(step(rc, &linked, name).await?);
    let mut take = |id: ObjId| related.remove(&id).unwrap_or_default();

    for i in of_kind(Kind::Choice) {
        let valued = take(nodes[i].id);
        out[i] = shape(choices(rc, &nodes[i], defs[i], &valued).await?, defs[i].many);
    }

    let entity = of_kind(Kind::Entity);
    let children: Vec<(usize, Vec<NodeRec>)> = entity.iter().map(|i| (*i, take(nodes[*i].id))).collect();
    let rendered = render_distinct(rc, children.iter().flat_map(|(_, c)| c.iter()).collect(), sub_selection(item)).await?;
    for (i, cs) in &children {
        let items = cs.iter().filter_map(|c| rendered.get(&c.id).cloned()).collect();
        out[*i] = shape(items, defs[*i].many);
    }

    let via = of_kind(Kind::Via);
    let edges: Vec<(usize, Vec<NodeRec>)> = via.iter().map(|i| (*i, take(nodes[*i].id))).collect();
    let all_edges: Vec<NodeRec> = edges.iter().flat_map(|(_, e)| e.iter().cloned()).collect();
    if !all_edges.is_empty() {
        let edge_sel: Selection = match item {
            SelectionItem::Via(v) => v.edge.clone(),
            _ => Vec::new(),
        };
        let edge_json: HashMap<ObjId, Json> =
            all_edges.iter().map(|e| e.id).zip(render(rc, &all_edges, &edge_sel).await?).collect();
        let targets = edge_targets(rc, &all_edges.iter().map(|e| e.id).collect::<Vec<_>>()).await?;
        let target_json = render_distinct(rc, targets.values().collect(), sub_selection(item)).await?;
        for (i, es) in &edges {
            let items = es
                .iter()
                .map(|e| {
                    let target = targets.get(&e.id).and_then(|t| target_json.get(&t.id)).cloned().unwrap_or(Json::Null);
                    json!({ "edge": edge_json.get(&e.id).cloned().unwrap_or(Json::Null), "target": target })
                })
                .collect();
            out[*i] = shape(items, defs[*i].many);
        }
    }

    for i in of_kind(Kind::Derived) {
        out[i] = derived(rc, &nodes[i], defs[i], item).await?;
    }
    Ok(out)
}

async fn derived(rc: &mut ReadCtx, node: &NodeRec, def: &FieldDef, item: &SelectionItem) -> Result<Json, WriteError> {
    let hops = def.derived.as_deref().unwrap_or_default();
    let Some((last, init)) = hops.split_last() else {
        return Err(db(format!("'{}' has an empty derive path", def.name)));
    };
    let walk: &[String] = if matches!(def.target, FieldTarget::Entity { .. }) { hops } else { init };
    let mut cur = vec![node.clone()];
    for hop in walk {
        let ids: Vec<ObjId> = cur.iter().map(|n| n.id).collect();
        let mut seen = HashSet::new();
        cur = step(rc, &ids, hop).await?.into_iter().map(|(_, m)| m).filter(|m| seen.insert(m.id)).collect();
    }
    let items = match &def.target {
        FieldTarget::Entity { .. } => {
            let rendered = render_distinct(rc, cur.iter().collect(), sub_selection(item)).await?;
            cur.iter().filter_map(|n| rendered.get(&n.id).cloned()).collect()
        }
        FieldTarget::Scalar { .. } => {
            let mut v = Vec::new();
            for n in &cur {
                if let Some(p) = n.props.get(last) {
                    v.push(show_scalar(rc, def, Some(p)).await);
                }
            }
            v
        }
        FieldTarget::Type { .. } => {
            if last.starts_with('^') {
                return Err(db(format!("'{}' has a derive path that can't end on a value", def.name)));
            }
            let ids: Vec<ObjId> = cur.iter().map(|n| n.id).collect();
            let mut valued = grouped(step(rc, &ids, last).await?);
            let mut v = Vec::new();
            for n in &cur {
                let at = FieldDef { name: last.clone(), many: true, derived: None, ..def.clone() };
                v.extend(choices(rc, n, &at, &valued.remove(&n.id).unwrap_or_default()).await?);
            }
            v
        }
    };
    Ok(shape(items, def.many))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identify_statements_parse() {
        for hops in 1..4 {
            let cy = identify_cypher(hops);
            let q = query_builder::Query::parse(&cy).unwrap_or_else(|e| panic!("{cy}: {e}"));
            assert!(q.is_read_only());
        }
    }

    #[test]
    fn display_params_are_read() {
        use super::super::Shown;
        assert_eq!(Shown::from_params(Some("1"), None), Shown::displayed("en"));
        assert_eq!(Shown::from_params(Some("1"), Some("de")), Shown::displayed("de"));
        assert_eq!(Shown::from_params(Some("0"), Some("de")), Shown::raw());
        assert_eq!(Shown::from_params(None, None), Shown::raw());
    }
}
