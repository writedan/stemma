/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The object routes (2e, 2g, 2h, 2i, 3a, 3b). Each path has one handler that
//! dispatches on the method. Plugin IDs in paths are percent-encoded.
//!
//! Patches and deletes need `If-Match` with the record's `_rev`; responses
//! carry the new one as `ETag`. Creates and batches accept
//! `Idempotency-Key`.

use crate::api::read::{self, find_by_identifier, not_found, ReadParams};
use crate::api::{error_response, etag, if_match, method_not_allowed, write_error};
use crate::schema::PluginId;
use crate::write::idem::{self, Stored};
use crate::write::{self, rewire, Ctx, FieldPatch, ObjId, Origin, Principal, TxnSpec, WriteError, WriteOp};
use crate::AppState;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use query_builder::neo4rs::execute;
use query_builder::query;
use serde::Deserialize;
use serde_json::{json, Value as Json_};
use std::sync::Arc;
use uuid::Uuid;

fn query_method() -> Method {
    Method::from_bytes(b"QUERY").expect("QUERY is a valid method name")
}

fn parse_body<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, Response> {
    serde_json::from_slice(body)
        .map_err(|e| error_response(StatusCode::BAD_REQUEST, "invalid", format!("The request couldn't be read: {e}")))
}

fn parse_id(s: &str) -> Result<Uuid, Response> {
    Uuid::parse_str(s).map_err(|_| not_found(format!("There is no record {s}.")))
}

fn idempotency(headers: &HeaderMap, principal: &Principal, route: &str, body: &[u8]) -> Option<idem::Request> {
    headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .filter(|k| !k.is_empty())
        .map(|k| idem::Request::new(&principal.user, route, k, body))
}

/// Refuses a direct change to a container's member (D31).
async fn refuse_members(state: &AppState, id: Uuid) -> Result<(), Response> {
    let q = query!("MATCH (x:Obj)-[:MEMBER]->(n:Obj {_id: $id}) RETURN x._id AS id").param("id", id.to_string());
    match execute(&state.db, &q).await {
        Ok(r) if r.rows.is_empty() => Ok(()),
        Ok(_) => Err(error_response(
            StatusCode::CONFLICT,
            "member_of_container",
            "This record has been merged into another. Make changes through the merged record instead.",
        )),
        Err(e) => Err(write_error(WriteError::from_db(e), None)),
    }
}

async fn current_rev(state: &AppState, id: Uuid) -> Option<i64> {
    read::fetch_now(&state.db, id).await.ok().flatten().map(|n| n.rev)
}

/// `/plugins/{plugin}/objects/{entity}`: `POST` creates, `QUERY` searches.
pub async fn entity_route(
    State(state): State<Arc<AppState>>,
    Path((plugin, entity)): Path<(PluginId, String)>,
    Query(params): Query<ReadParams>,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if method == query_method() {
        return read::search(&state, &plugin, &entity, &body, params.shown()).await;
    }
    if method != Method::POST {
        return method_not_allowed();
    }
    let payload: Json_ = match parse_body(&body) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let principal = Principal::local();
    let mut spec = TxnSpec::user(principal.clone());
    spec.idempotency = idempotency(&headers, &principal, &format!("create {plugin} {entity}"), &body);
    let r = write::transact(&state.db, spec, |ctx: &Ctx| {
        let (plugin, entity, payload) = (plugin.clone(), entity.clone(), payload.clone());
        Box::pin(async move {
            let done = write::apply(ctx, WriteOp::Create { plugin, entity, payload }).await?;
            Ok(Stored { code: 201, ids: vec![done.id.to_string()] })
        })
    })
    .await;
    match r {
        Ok(s) => {
            let id = s.ids.first().cloned().unwrap_or_default();
            let status = StatusCode::from_u16(s.code).unwrap_or(StatusCode::CREATED);
            (status, [etag(1)], Json(json!({ "_id": id }))).into_response()
        }
        Err(e) => write_error(e, None),
    }
}

/// `/plugins/{plugin}/objects/{entity}/{identifier}`: `QUERY` reads.
pub async fn identifier_route(
    State(state): State<Arc<AppState>>,
    Path((plugin, entity, identifier)): Path<(PluginId, String, String)>,
    Query(params): Query<ReadParams>,
    method: Method,
    body: Bytes,
) -> Response {
    if method != query_method() {
        return method_not_allowed();
    }
    read::query_by_identifier(&state, &plugin, &entity, &identifier, &body, params.shown()).await
}

/// `/plugins/{plugin}/objects/{entity}/{identifier}/{field}`: `PATCH`, by
/// identifier.
pub async fn identifier_field_route(
    State(state): State<Arc<AppState>>,
    Path((plugin, entity, identifier, field)): Path<(PluginId, String, String, String)>,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if method != Method::PATCH {
        return method_not_allowed();
    }
    match find_by_identifier(&state.db, &plugin, &entity, &identifier).await {
        Ok(Some(id)) => patch(&state, id, field, &headers, &body).await,
        Ok(None) => not_found(format!("No {entity} has the identifier \"{identifier}\".")),
        Err(e) => error_response(StatusCode::BAD_REQUEST, "invalid", format!("{e:#}")),
    }
}

/// `/objects/{id}`: `QUERY` reads, `DELETE` deletes.
pub async fn object_route(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(params): Query<ReadParams>,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let id = match parse_id(&id) {
        Ok(i) => i,
        Err(r) => return r,
    };
    if method == query_method() {
        return read::query_by_id(&state, id, &body, params.shown()).await;
    }
    if method != Method::DELETE {
        return method_not_allowed();
    }
    let rev = match if_match(&headers) {
        Ok(r) => r,
        Err(r) => return r,
    };
    if let Err(r) = refuse_members(&state, id).await {
        return r;
    }
    let r = write::transact(&state.db, TxnSpec::user(Principal::local()), |ctx: &Ctx| {
        Box::pin(async move { write::apply(ctx, WriteOp::Delete { id, expect_rev: Some(rev) }).await.map(|_| ()) })
    })
    .await;
    match r {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => write_error(e, None),
    }
}

#[derive(Debug, Deserialize)]
pub struct HistoryParams {
    pub limit: Option<i64>,
    pub cursor: Option<String>,
}

/// `/objects/{id}/{field}`: `PATCH` changes a field. `GET` on `_history`
/// and `_referrers` reads them, and `POST _migrate` brings the record up to
/// its plugin's current schema (field names never start with `_`).
pub async fn object_field_route(
    State(state): State<Arc<AppState>>,
    Path((id, field)): Path<(String, String)>,
    Query(params): Query<HistoryParams>,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let id = match parse_id(&id) {
        Ok(i) => i,
        Err(r) => return r,
    };
    match (method.clone(), field.as_str()) {
        (Method::GET, "_history") => read::history(&state, id, params.limit, params.cursor).await,
        (Method::GET, "_referrers") => referrers(&state, id).await,
        (Method::POST, "_migrate") => match crate::jobs::migrations::migrate_record(&state.db, id).await {
            Ok(()) => {
                let rev = current_rev(&state, id).await;
                Json(json!({ "_id": id, "_rev": rev })).into_response()
            }
            Err(e) => write_error(e, None),
        },
        (Method::PATCH, f) if !f.starts_with('_') => patch(&state, id, field, &headers, &body).await,
        _ => method_not_allowed(),
    }
}

async fn patch(state: &Arc<AppState>, id: Uuid, field: String, headers: &HeaderMap, body: &[u8]) -> Response {
    let rev = match if_match(headers) {
        Ok(r) => r,
        Err(r) => return r,
    };
    let p: FieldPatch = match parse_body(body) {
        Ok(p) => p,
        Err(r) => return r,
    };
    if let Err(r) = refuse_members(state, id).await {
        return r;
    }
    let r = write::transact(&state.db, TxnSpec::user(Principal::local()), |ctx: &Ctx| {
        let (field, p) = (field.clone(), p.clone());
        Box::pin(async move {
            write::apply(ctx, WriteOp::Patch { id, field, expect_rev: Some(rev), patch: p }).await.map(|_| ())
        })
    })
    .await;
    match r {
        Ok(()) => {
            let rev = current_rev(state, id).await.unwrap_or(rev);
            (StatusCode::OK, [etag(rev)], Json(json!({ "_id": id, "_rev": rev }))).into_response()
        }
        Err(e) => write_error(e, None),
    }
}

async fn referrers(state: &Arc<AppState>, id: Uuid) -> Response {
    let r = write::transact(&state.db, TxnSpec::user(Principal::local()), |ctx: &Ctx| {
        Box::pin(async move {
            let mut c = ctx.lock().await;
            rewire::referrers(&mut c, id).await
        })
    })
    .await;
    match r {
        Ok(found) => Json(json!({ "items": found })).into_response(),
        Err(e) => write_error(e, None),
    }
}

impl idem::Storable for Vec<rewire::Referrer> {}

/// The most ops one batch may hold (`STEMMA_BATCH_MAX`, default 5,000).
pub fn batch_max() -> usize {
    std::env::var("STEMMA_BATCH_MAX").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(5000)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum BatchOp {
    Create {
        #[serde(rename = "as")]
        label: Option<String>,
        plugin: PluginId,
        entity: String,
        #[serde(default)]
        payload: Json_,
    },
    #[serde(rename_all = "camelCase")]
    Patch {
        id: String,
        field: String,
        expect_rev: Option<i64>,
        #[serde(default)]
        patch: FieldPatch,
    },
    #[serde(rename_all = "camelCase")]
    Delete { id: String, expect_rev: Option<i64> },
    Relink { from: String, to: String },
    #[serde(rename_all = "camelCase")]
    Move { child: String, new_owner: String, field: String },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Batch {
    #[serde(default = "user_origin")]
    pub origin: String,
    pub ops: Vec<BatchOp>,
}

fn user_origin() -> String {
    "user".into()
}

/// A batch op that names an existing record must give its `expectRev`,
/// unless an earlier op of the batch already created or wrote it.
fn needs_rev(c: &write::WriteCtx, id: ObjId, rev: Option<i64>) -> Result<Option<i64>, WriteError> {
    if rev.is_some() || c.created.contains(&id) || c.written.contains(&id) {
        return Ok(rev);
    }
    Err(WriteError::Invalid(format!("Say which version of {id} you are changing, with \"expectRev\".")))
}

async fn run_batch(ctx: &Ctx, ops: &[BatchOp]) -> Result<Stored, (usize, WriteError)> {
    let mut ids = Vec::with_capacity(ops.len());
    for (i, op) in ops.iter().enumerate() {
        let at = |e: WriteError| (i, e);
        let wop = {
            let c = ctx.lock().await;
            match op {
                BatchOp::Create { plugin, entity, payload, .. } => {
                    WriteOp::Create { plugin: plugin.clone(), entity: entity.clone(), payload: payload.clone() }
                }
                BatchOp::Patch { id, field, expect_rev, patch } => {
                    let id = c.resolve_id(id).map_err(at)?;
                    let expect_rev = needs_rev(&c, id, *expect_rev).map_err(at)?;
                    WriteOp::Patch { id, field: field.clone(), expect_rev, patch: patch.clone() }
                }
                BatchOp::Delete { id, expect_rev } => {
                    let id = c.resolve_id(id).map_err(at)?;
                    let expect_rev = needs_rev(&c, id, *expect_rev).map_err(at)?;
                    WriteOp::Delete { id, expect_rev }
                }
                BatchOp::Relink { from, to } => {
                    WriteOp::Relink { from: c.resolve_id(from).map_err(at)?, to: c.resolve_id(to).map_err(at)? }
                }
                BatchOp::Move { child, new_owner, field } => WriteOp::Move {
                    child: c.resolve_id(child).map_err(at)?,
                    new_owner: c.resolve_id(new_owner).map_err(at)?,
                    field: field.clone(),
                },
            }
        };
        let done = write::apply(ctx, wop).await.map_err(at)?;
        if let BatchOp::Create { label: Some(l), .. } = op {
            let mut c = ctx.lock().await;
            if !l.starts_with('$') || c.labels.insert(l.clone(), done.id).is_some() {
                return Err(at(WriteError::Invalid(format!(
                    "\"{l}\" can't be used as a name here: names start with $ and are used once per batch."
                ))));
            }
        }
        ids.push(done.id.to_string());
    }
    Ok(Stored { code: 200, ids })
}

/// `POST /batch` (2i): many ops in one transaction. A failure undoes the
/// whole batch and names the op that failed.
pub async fn batch_route(State(state): State<Arc<AppState>>, method: Method, headers: HeaderMap, body: Bytes) -> Response {
    if method != Method::POST {
        return method_not_allowed();
    }
    let batch: Batch = match parse_body(&body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    if batch.ops.len() > batch_max() {
        return error_response(
            StatusCode::PAYLOAD_TOO_LARGE,
            "too_many_ops",
            format!("A batch can hold at most {} changes. Split it up, or use an import.", batch_max()),
        );
    }
    let origin = match batch.origin.as_str() {
        "user" => Origin::User,
        "import" => Origin::Import,
        other => return error_response(StatusCode::BAD_REQUEST, "invalid", format!("\"{other}\" isn't a batch origin.")),
    };
    let principal = Principal::local();
    let mut spec = TxnSpec::user(principal.clone());
    spec.origin = origin;
    spec.batch = Some(Uuid::now_v7());
    spec.idempotency = idempotency(&headers, &principal, "batch", &body);
    let failed_at: Arc<std::sync::Mutex<Option<usize>>> = Arc::default();
    let ops = Arc::new(batch.ops);
    let r = write::transact(&state.db, spec, |ctx: &Ctx| {
        let (ops, failed_at) = (ops.clone(), failed_at.clone());
        Box::pin(async move {
            run_batch(ctx, &ops).await.map_err(|(i, e)| {
                *failed_at.lock().unwrap_or_else(|p| p.into_inner()) = Some(i);
                e
            })
        })
    })
    .await;
    match r {
        Ok(s) => {
            let results: Vec<Json_> = s.ids.iter().map(|id| json!({ "_id": id })).collect();
            let status = StatusCode::from_u16(s.code).unwrap_or(StatusCode::OK);
            (status, Json(json!({ "results": results }))).into_response()
        }
        Err(e) => {
            let index = *failed_at.lock().unwrap_or_else(|p| p.into_inner());
            write_error(e, index)
        }
    }
}
