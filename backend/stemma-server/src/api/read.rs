/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The read routes (3a, 3b): `QUERY` with a [`Selection`] body, searching,
//! and history. Each request runs in one read transaction (`read::ReadCtx`).
//!
//! `?display=1&locale=...` shows every value as `{ "value", "display" }`,
//! with `display` written for a person to read.

use crate::api::{error_response, write_error};
use crate::convert::property_to_json;
use crate::read::render::{self, fetch};
use crate::read::{search, with_read, ReadCtx, Shown, MAX_DEPTH};
use crate::schema::{self, PluginId, Selection};
use crate::write::nodes::NodeRec;
use crate::write::{ident, WriteError};
use crate::AppState;
use anyhow::{anyhow, Context, Result};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use neo4rs::Graph;
use query_builder::neo4rs::execute;
use query_builder::query;
use query_builder::values::{PropertyValue, RowValue};
use serde::Deserialize;
use serde_json::{json, Value as Json_};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Default, Deserialize)]
pub struct ReadParams {
    pub display: Option<String>,
    pub locale: Option<String>,
}

impl ReadParams {
    pub fn shown(&self) -> Shown {
        Shown::from_params(self.display.as_deref(), self.locale.as_deref())
    }
}

/// A record read outside a transaction, for a quick check.
pub(crate) async fn fetch_now(graph: &Graph, id: Uuid) -> Result<Option<NodeRec>> {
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

fn parse_selection(body: &[u8]) -> Result<Selection, WriteError> {
    let selection: Selection = if body.iter().all(u8::is_ascii_whitespace) {
        Vec::new()
    } else {
        serde_json::from_slice(body).map_err(|e| WriteError::Invalid(format!("The selection couldn't be read: {e}")))?
    };
    if schema::selection_depth(&selection) > MAX_DEPTH {
        return Err(WriteError::Invalid(format!("That selection goes more than {MAX_DEPTH} levels deep.")));
    }
    Ok(selection)
}

async fn read_one(rc: &mut ReadCtx, id: Uuid, selection: &Selection) -> Result<Json_, WriteError> {
    let node = fetch(rc, id).await?;
    let mut out = render::render(rc, std::slice::from_ref(&node), selection).await?;
    Ok(out.pop().unwrap_or(Json_::Null))
}

fn respond(r: Result<Json_, WriteError>) -> Response {
    match r {
        Ok(out) => Json(out).into_response(),
        Err(e) => write_error(e, None),
    }
}

/// `QUERY /plugins/{plugin}/objects/{entity}/{identifier}`.
pub async fn query_by_identifier(
    state: &Arc<AppState>,
    plugin: &PluginId,
    entity: &str,
    identifier: &str,
    body: &[u8],
    shown: Shown,
) -> Response {
    let version = match schema::current_version(plugin) {
        Ok(v) => v,
        Err(e) => return not_found(format!("{e:#}")),
    };
    if !schema::entity_exists(plugin, entity, version).unwrap_or(false) {
        return not_found(format!("'{entity}' isn't a kind of record that '{plugin}' knows about."));
    }
    let selection = match parse_selection(body) {
        Ok(s) => s,
        Err(e) => return write_error(e, None),
    };
    let (plugin, entity, identifier) = (plugin.clone(), entity.to_string(), identifier.to_string());
    respond(
        with_read(&state.db, shown, |rc| {
            Box::pin(async move {
                let normalized = ident::normalize(&plugin, &entity, &identifier)?;
                let q = query!("MATCH (k:IdentKey {k: $k})-[:IDENTIFIES]->(n:Obj) RETURN n._id AS id")
                    .param("k", ident::key(&plugin, &entity, &normalized));
                let id = rc
                    .read(q)
                    .await?
                    .rows
                    .iter()
                    .find_map(|r| crate::write::nodes::id_col(r, "id"))
                    .ok_or_else(|| WriteError::NotFound(format!("No {entity} has the identifier \"{identifier}\".")))?;
                read_one(rc, id, &selection).await
            })
        })
        .await,
    )
}

/// `QUERY /objects/{id}`.
pub async fn query_by_id(state: &Arc<AppState>, id: Uuid, body: &[u8], shown: Shown) -> Response {
    let selection = match parse_selection(body) {
        Ok(s) => s,
        Err(e) => return write_error(e, None),
    };
    respond(with_read(&state.db, shown, |rc| Box::pin(async move { read_one(rc, id, &selection).await })).await)
}

/// `QUERY /plugins/{plugin}/objects/{entity}`: a search (3b).
pub async fn search(state: &Arc<AppState>, plugin: &PluginId, entity: &str, body: &[u8], shown: Shown) -> Response {
    let req: search::Request = if body.iter().all(u8::is_ascii_whitespace) {
        search::Request::default()
    } else {
        match serde_json::from_slice(body) {
            Ok(r) => r,
            Err(e) => return error_response(StatusCode::BAD_REQUEST, "invalid", format!("The search couldn't be read: {e}")),
        }
    };
    let (plugin, entity) = (plugin.clone(), entity.to_string());
    respond(with_read(&state.db, shown, |rc| Box::pin(async move { search::search(rc, &plugin, &entity, &req).await })).await)
}

/// `GET /objects/{id}/_history?limit&cursor`: newest first. `cursor` is the
/// `_id` of the last record of the previous page.
pub async fn history(state: &Arc<AppState>, id: Uuid, limit: Option<i64>, cursor: Option<String>) -> Response {
    let limit = limit.unwrap_or(50).clamp(1, 500);
    respond(
        with_read(&state.db, Shown::raw(), |rc| {
            Box::pin(async move {
                fetch(rc, id).await?;
                let q = query!("MATCH (c:Change {_obj: $id}) WHERE c._id < $cursor RETURN c ORDER BY c._id DESC LIMIT $limit")
                    .param("id", id.to_string())
                    .param("cursor", cursor.unwrap_or_else(|| "~".to_string()))
                    .param("limit", limit);
                let rows = rc.read(q).await?.nodes_for("c");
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
                Ok(json!({ "items": items, "next": next }))
            })
        })
        .await,
    )
}