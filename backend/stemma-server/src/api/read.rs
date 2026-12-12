/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Reading objects with `QUERY` and a [`Selection`] body, and reading their
//! history.
//!
//! Every node is read under its own `(_plugin, _scheme)`, never what an
//! ancestor's field expects, so older records stay readable after later
//! schema changes. Collapsed fields, display formatting and read
//! transactions arrive in phase 3.

use crate::api::{error_response, AppError, IntoApiResult};
use crate::convert::property_to_json;
use crate::schema::{self, FieldDef, FieldTarget, PluginId, Selection, SelectionItem};
use crate::write::ident;
use crate::write::nodes::NodeRec;
use crate::AppState;
use anyhow::{anyhow, Context, Result};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use neo4rs::Graph;
use query_builder::neo4rs::execute;
use query_builder::query;
use query_builder::values::{PropertyValue, RowValue};
use serde_json::{json, Map, Value as Json_};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use uuid::Uuid;

/// Selections nested deeper than this are refused (3a).
pub const MAX_DEPTH: usize = 8;

const SHOWN: [&str; 5] = ["_id", "_rev", "_plugin", "_entity", "_scheme"];

pub(crate) fn bad_request(e: anyhow::Error) -> AppError {
    AppError { status: StatusCode::BAD_REQUEST, error: e }
}

pub(crate) async fn fetch(graph: &Graph, id: Uuid) -> Result<Option<NodeRec>> {
    let q = query!("MATCH (n:Obj {_id: $id}) RETURN n").param("id", id.to_string());
    let r = execute(graph, &q).await.context("couldn't read the record")?;
    match r.nodes_for("n").first() {
        Some(n) => Ok(Some(NodeRec::from_node(n).map_err(|e| anyhow!("{e}"))?)),
        None => Ok(None),
    }
}

/// The root of `plugin`'s `entity` with identifier `value`.
pub(crate) async fn find_by_identifier(graph: &Graph, plugin: &PluginId, entity: &str, value: &str) -> Result<Option<Uuid>> {
    let normalized = ident::normalize(plugin, entity, value).map_err(|e| anyhow!("{e}"))?;
    let q = query!("MATCH (k:IdentKey {k: $k})-[:IDENTIFIES]->(n:Obj) RETURN n._id AS id")
        .param("k", ident::key(plugin, entity, &normalized));
    let r = execute(graph, &q).await.context("couldn't look the identifier up")?;
    Ok(r.rows.iter().find_map(|row| match row.columns.get("id") {
        Some(RowValue::Scalar(PropertyValue::String(s))) => Uuid::parse_str(s).ok(),
        _ => None,
    }))
}

pub(crate) fn not_found(what: impl Into<String>) -> Response {
    error_response(StatusCode::NOT_FOUND, "not_found", what)
}

/// `QUERY /plugins/{plugin}/objects/{entity}/{identifier}`.
pub async fn query_by_identifier(
    state: &Arc<AppState>,
    plugin: &PluginId,
    entity: &str,
    identifier: &str,
    body: &[u8],
) -> Response {
    let version = match schema::current_version(plugin) {
        Ok(v) => v,
        Err(e) => return not_found(format!("{e:#}")),
    };
    if !schema::entity_exists(plugin, entity, version).unwrap_or(false) {
        return not_found(format!("'{entity}' isn't a kind of record that '{plugin}' knows about."));
    }
    match find_by_identifier(&state.db, plugin, entity, identifier).await {
        Ok(Some(id)) => query_by_id(state, id, body).await,
        Ok(None) => not_found(format!("No {entity} has the identifier \"{identifier}\".")),
        Err(e) => AppError { status: StatusCode::BAD_REQUEST, error: e }.into_response(),
    }
}

/// `QUERY /objects/{id}`.
pub async fn query_by_id(state: &Arc<AppState>, id: Uuid, body: &[u8]) -> Response {
    let selection: Selection = match serde_json::from_slice(body) {
        Ok(s) => s,
        Err(e) => return bad_request(anyhow!("The selection couldn't be read: {e}")).into_response(),
    };
    if depth(&selection) > MAX_DEPTH {
        return bad_request(anyhow!("That selection goes more than {MAX_DEPTH} levels deep.")).into_response();
    }
    let node = match fetch(&state.db, id).await {
        Ok(Some(n)) => n,
        Ok(None) => return not_found(format!("There is no record {id}.")),
        Err(e) => return AppError { status: StatusCode::INTERNAL_SERVER_ERROR, error: e }.into_response(),
    };
    match render(&state.db, &node, &selection).await.with_status(StatusCode::BAD_REQUEST) {
        Ok(out) => Json(out).into_response(),
        Err(e) => e.into_response(),
    }
}

fn depth(s: &Selection) -> usize {
    s.iter()
        .map(|i| match i {
            SelectionItem::Leaf(_) => 1,
            SelectionItem::Ref(r) => 1 + depth(&r.select),
            SelectionItem::Via(v) => 1 + depth(&v.select).max(depth(&v.edge)),
        })
        .max()
        .unwrap_or(0)
}

fn header(node: &NodeRec) -> Map<String, Json_> {
    let mut out = Map::new();
    for k in SHOWN {
        if let Some(v) = node.props.get(k) {
            out.insert(k.to_string(), property_to_json(v.clone()));
        }
    }
    out
}

/// Renders `selection` against `node`.
pub(crate) fn render<'a>(
    graph: &'a Graph,
    node: &'a NodeRec,
    selection: &'a Selection,
) -> Pin<Box<dyn Future<Output = Result<Json_>> + Send + 'a>> {
    Box::pin(async move {
        let entity = &node.entity;
        let fields = node.fields().map_err(|e| anyhow!("{e}"))?;
        let mut out = header(node);
        for item in selection {
            let name = item.field_name();
            let def = fields
                .iter()
                .find(|f| f.name == name)
                .ok_or_else(|| anyhow!("A {entity} has no field called '{name}'."))?;
            let value = if let Some(hops) = &def.derived {
                render_derived(graph, node, def, hops, item).await?
            } else {
                match (&def.target, item) {
                    (FieldTarget::Scalar { .. }, SelectionItem::Leaf(_)) => {
                        node.props.get(name).cloned().map(property_to_json).unwrap_or(Json_::Null)
                    }
                    (FieldTarget::Type { .. }, SelectionItem::Leaf(_)) => {
                        shape_many(type_values(graph, node, name).await?, def.many)
                    }
                    (FieldTarget::Entity { .. }, SelectionItem::Ref(r)) if !def.via => {
                        let mut items = Vec::new();
                        for t in related(graph, &[node.id], name).await? {
                            items.push(render(graph, &t, &r.select).await?);
                        }
                        shape_many(items, def.many)
                    }
                    (FieldTarget::Entity { .. }, SelectionItem::Via(v)) if def.via => {
                        let mut items = Vec::new();
                        for edge in related(graph, &[node.id], name).await? {
                            let edge_json = render(graph, &edge, &v.edge).await?;
                            let target_json = match edge_target(graph, edge.id).await? {
                                Some(t) => render(graph, &t, &v.select).await?,
                                None => Json_::Null,
                            };
                            items.push(json!({ "edge": edge_json, "target": target_json }));
                        }
                        shape_many(items, def.many)
                    }
                    _ => {
                        let expected = match (&def.target, def.via) {
                            (FieldTarget::Scalar { .. }, _) | (FieldTarget::Type { .. }, _) => "just its name",
                            (FieldTarget::Entity { .. }, true) => "{field, select, edge}",
                            (FieldTarget::Entity { .. }, false) => "{field, select}",
                        };
                        return Err(anyhow!("To read '{entity}.{name}', ask for {expected}."));
                    }
                }
            };
            out.insert(name.to_string(), value);
        }
        Ok(Json_::Object(out))
    })
}

async fn render_derived(graph: &Graph, node: &NodeRec, def: &FieldDef, hops: &[String], item: &SelectionItem) -> Result<Json_> {
    if hops.is_empty() {
        return Err(anyhow!("'{}' has an empty derive path", def.name));
    }
    match &def.target {
        FieldTarget::Entity { .. } => {
            let SelectionItem::Ref(r) = item else {
                return Err(anyhow!("To read '{}', ask for {{field, select}}.", def.name));
            };
            let mut cur = vec![node.clone()];
            for hop in hops {
                cur = step(graph, &cur, hop).await?;
            }
            let mut out = Vec::new();
            for n in &cur {
                out.push(render(graph, n, &r.select).await?);
            }
            Ok(shape_many(out, def.many))
        }
        FieldTarget::Type { .. } | FieldTarget::Scalar { .. } => {
            let SelectionItem::Leaf(_) = item else {
                return Err(anyhow!("To read '{}', ask for just its name.", def.name));
            };
            let (init, last) = hops.split_at(hops.len() - 1);
            if last[0].starts_with('^') {
                return Err(anyhow!("'{}' has a derive path that can't end on a value", def.name));
            }
            let mut cur = vec![node.clone()];
            for hop in init {
                cur = step(graph, &cur, hop).await?;
            }
            let mut out = Vec::new();
            for n in &cur {
                if matches!(def.target, FieldTarget::Scalar { .. }) {
                    if let Some(v) = n.props.get(&last[0]) {
                        out.push(property_to_json(v.clone()));
                    }
                } else {
                    out.extend(type_values(graph, n, &last[0]).await?);
                }
            }
            Ok(shape_many(out, def.many))
        }
    }
}

/// One derive-path step: a forward hop follows `HAS_VALUE {name}`; an
/// inverse hop (`^Entity.field`) follows it backwards to `Entity`s only.
async fn step(graph: &Graph, from: &[NodeRec], hop: &str) -> Result<Vec<NodeRec>> {
    if from.is_empty() {
        return Ok(Vec::new());
    }
    let ids = PropertyValue::StringArray(from.iter().map(|n| n.id.to_string()).collect());
    let q = match hop.strip_prefix('^') {
        Some(rest) => {
            let (entity, field) = rest.split_once('.').ok_or_else(|| anyhow!("malformed inverse derive hop '{hop}'"))?;
            query!("MATCH (m:Obj)-[:HAS_VALUE {name: $field}]->(n:Obj) WHERE n._id IN $ids AND m._entity = $entity RETURN DISTINCT m")
                .param("field", field)
                .param("entity", entity)
                .param("ids", ids)
        }
        None => query!("MATCH (n:Obj)-[:HAS_VALUE {name: $field}]->(m:Obj) WHERE n._id IN $ids RETURN DISTINCT m")
            .param("field", hop)
            .param("ids", ids),
    };
    let r = execute(graph, &q).await.context("couldn't follow a derived field")?;
    r.nodes_for("m").iter().map(|n| NodeRec::from_node(n).map_err(|e| anyhow!("{e}"))).collect()
}

fn shape_many(mut out: Vec<Json_>, many: bool) -> Json_ {
    if many {
        Json_::Array(out)
    } else {
        out.drain(..).next().unwrap_or(Json_::Null)
    }
}

/// A type field's choices: tag names, and `{_id, variant, payload}` for
/// choices that carry details.
async fn type_values(graph: &Graph, node: &NodeRec, field: &str) -> Result<Vec<Json_>> {
    let mut out = Vec::new();
    match node.props.get(field) {
        Some(PropertyValue::StringArray(a)) => out.extend(a.iter().cloned().map(Json_::String)),
        Some(PropertyValue::String(s)) => out.push(Json_::String(s.clone())),
        _ => {}
    }
    for v in related(graph, &[node.id], field).await? {
        let payload: Map<String, Json_> = v
            .props
            .iter()
            .filter(|(k, _)| !k.starts_with('_'))
            .map(|(k, val)| (k.clone(), property_to_json(val.clone())))
            .collect();
        out.push(json!({ "_id": v.id, "_rev": v.rev, "variant": v.entity, "payload": payload }));
    }
    Ok(out)
}

async fn related(graph: &Graph, ids: &[Uuid], field: &str) -> Result<Vec<NodeRec>> {
    let q = query!("MATCH (n:Obj)-[:HAS_VALUE {name: $field}]->(m:Obj) WHERE n._id IN $ids RETURN m ORDER BY m._id")
        .param("ids", PropertyValue::StringArray(ids.iter().map(|i| i.to_string()).collect()))
        .param("field", field);
    let r = execute(graph, &q).await.context("couldn't read a field")?;
    r.nodes_for("m").iter().map(|n| NodeRec::from_node(n).map_err(|e| anyhow!("{e}"))).collect()
}

async fn edge_target(graph: &Graph, edge: Uuid) -> Result<Option<NodeRec>> {
    let q = query!("MATCH (e:Obj {_id: $id})-[:HAS_TARGET]->(t:Obj) RETURN t").param("id", edge.to_string());
    let r = execute(graph, &q).await.context("couldn't read an edge's target")?;
    match r.nodes_for("t").first() {
        Some(n) => Ok(Some(NodeRec::from_node(n).map_err(|e| anyhow!("{e}"))?)),
        None => Ok(None),
    }
}

/// `GET /objects/{id}/_history?limit&cursor`: newest first. `cursor` is the
/// `_id` of the last record of the previous page.
pub async fn history(state: &Arc<AppState>, id: Uuid, limit: Option<i64>, cursor: Option<String>) -> Response {
    match fetch(&state.db, id).await {
        Ok(Some(_)) => {}
        Ok(None) => return not_found(format!("There is no record {id}.")),
        Err(e) => return AppError { status: StatusCode::INTERNAL_SERVER_ERROR, error: e }.into_response(),
    }
    let limit = limit.unwrap_or(50).clamp(1, 500);
    let q = query!("MATCH (c:Change {_obj: $id}) WHERE c._id < $cursor RETURN c ORDER BY c._id DESC LIMIT $limit")
        .param("id", id.to_string())
        .param("cursor", cursor.unwrap_or_else(|| "~".to_string()))
        .param("limit", limit);
    let rows = match execute(&state.db, &q).await {
        Ok(r) => r.nodes_for("c"),
        Err(e) => return AppError { status: StatusCode::INTERNAL_SERVER_ERROR, error: anyhow!(e) }.into_response(),
    };
    let parse = |v: Option<&PropertyValue>| match v {
        Some(PropertyValue::String(s)) => serde_json::from_str(s).unwrap_or(Json_::Null),
        _ => Json_::Null,
    };
    let text = |v: Option<&PropertyValue>| v.cloned().map(property_to_json).unwrap_or(Json_::Null);
    let items: Vec<Json_> = rows
        .iter()
        .map(|c| {
            let p = &c.properties;
            json!({
                "_id": text(p.get("_id")),
                "at": text(p.get("at")),
                "user": text(p.get("user")),
                "actingPlugin": text(p.get("acting_plugin")),
                "origin": text(p.get("origin")),
                "batch": text(p.get("batch")),
                "import": text(p.get("import")),
                "op": text(p.get("op")),
                "field": text(p.get("field")),
                "old": parse(p.get("old")),
                "new": parse(p.get("new")),
            })
        })
        .collect();
    let next = if items.len() as i64 == limit { items.last().map(|i| i["_id"].clone()) } else { None };
    Json(json!({ "items": items, "next": next })).into_response()
}