/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The function, import and migration routes (4c, 4h).
//!
//! * `GET /functions?entity=<plugin id>::<Entity>` lists what can be done
//!   with a kind of record; `POST /functions/{plugin}/{name}` with
//!   `{ "args": { ... } }` does it, and answers `{ "result": ... }`.
//! * `POST /imports/{plugin}/{name}` with `{ "input": "<file hash>" }`
//!   starts an import; `GET` and `DELETE /imports/{id}` follow it or undo
//!   it; `POST /imports/{id}/resume` picks up a failed one.
//! * `GET /migrations`, `POST /migrations/{plugin}/{entity}/run?from=`,
//!   `GET /migrations/jobs/{id}`.

use crate::api::{error_response, method_not_allowed, write_error};
use crate::jobs::{imports, migrations};
use crate::plugins::functions;
use crate::plugins::manifest::FunctionKind;
use crate::read::{with_read, Shown};
use crate::schema::PluginId;
use crate::write::{self, idem, Ctx, Origin, Principal, TxnSpec, WriteError};
use crate::AppState;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value as Json_};
use std::sync::Arc;
use uuid::Uuid;

fn parse_body<T: serde::de::DeserializeOwned + Default>(body: &[u8]) -> Result<T, Response> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(T::default());
    }
    serde_json::from_slice(body).map_err(|e| error_response(StatusCode::BAD_REQUEST, "invalid", format!("The request couldn't be read: {e}")))
}

fn key(headers: &HeaderMap, route: &str, body: &[u8]) -> Option<idem::Request> {
    headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .filter(|k| !k.is_empty())
        .map(|k| idem::Request::new(&Principal::local().user, route, k, body))
}

#[derive(Debug, Default, Deserialize)]
pub struct ListParams {
    pub entity: Option<String>,
}

/// `GET /functions`.
pub async fn list_route(Query(p): Query<ListParams>, method: Method) -> Response {
    if method != Method::GET {
        return method_not_allowed();
    }
    Json(json!({ "items": functions::list(p.entity.as_deref()) })).into_response()
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallBody {
    #[serde(default)]
    pub args: Json_,
}

/// What a command function's answer keeps for a repeated request: only
/// a record number, if it answered with one (D43).
struct Answer(Json_);

impl idem::Storable for Answer {
    fn to_stored(&self) -> idem::Stored {
        let id = match &self.0 {
            Json_::String(s) => Uuid::parse_str(s).ok(),
            Json_::Object(o) => o.get("_id").and_then(Json_::as_str).and_then(|s| Uuid::parse_str(s).ok()),
            _ => None,
        };
        idem::Stored { code: 200, ids: id.map(|i| i.to_string()).into_iter().collect() }
    }

    fn from_stored(s: idem::Stored) -> Option<Self> {
        Some(Answer(s.ids.first().map(|i| json!(i)).unwrap_or(Json_::Null)))
    }
}

/// `POST /functions/{plugin}/{name}`.
pub async fn call_route(
    State(state): State<Arc<AppState>>,
    Path((plugin, name)): Path<(PluginId, String)>,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if method != Method::POST {
        return method_not_allowed();
    }
    let call: CallBody = match parse_body(&body) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let (release, decl) = match functions::find(&plugin, &name) {
        Ok(f) => f,
        Err(e) => return write_error(e, None),
    };
    let r = match decl.kind {
        FunctionKind::Query => {
            let (release, decl, args) = (release.clone(), decl.clone(), call.args.clone());
            with_read(&state.db, Shown::raw(), |rc| Box::pin(async move { functions::run_query(rc, &release, &decl, &args).await })).await
        }
        FunctionKind::Command => {
            let mut spec = TxnSpec::user(Principal { user: Principal::local().user, acting_plugin: Some(plugin.clone()) });
            spec.origin = Origin::Function;
            spec.idempotency = key(&headers, &format!("function {plugin} {name}"), &body);
            write::transact(&state.db, spec, |ctx: &Ctx| {
                let (release, decl, args) = (release.clone(), decl.clone(), call.args.clone());
                Box::pin(async move { functions::run_command(ctx, &release, &decl, &args, Vec::new()).await.map(Answer) })
            })
            .await
            .map(|a| a.0)
        }
        FunctionKind::Import => Err(WriteError::Invalid(format!("'{name}' is an import. Start it at /imports instead."))),
    };
    match r {
        Ok(v) => Json(json!({ "result": v })).into_response(),
        Err(e) => write_error(e, None),
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportBody {
    #[serde(default)]
    pub input: String,
    /// The file's name, as it was on the person's computer.
    #[serde(default)]
    pub name: Option<String>,
    /// Files uploaded with it, such as photos, by name: `{ "grandpa.jpg": "<hash>" }`.
    #[serde(default)]
    pub media: Option<serde_json::Map<String, Json_>>,
}

/// `/imports/{a}/{b}`: `POST /imports/{plugin}/{name}` starts an import,
/// `POST /imports/{id}/resume` resumes one.
pub async fn import_route(
    State(state): State<Arc<AppState>>,
    Path((a, b)): Path<(String, String)>,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if method != Method::POST {
        return method_not_allowed();
    }
    if b == "answers" {
        if let Ok(id) = Uuid::parse_str(&a) {
            let answers: Json_ = match serde_json::from_slice(&body) {
                Ok(v) => v,
                Err(e) => return error_response(StatusCode::BAD_REQUEST, "invalid", format!("The answers couldn't be read: {e}")),
            };
            return match imports::answer(&state.db, id, answers).await {
                Ok(job) => Json(crate::jobs::to_json(&job)).into_response(),
                Err(e) => write_error(e, None),
            };
        }
    }
    if b == "resume" {
        if let Ok(id) = Uuid::parse_str(&a) {
            return match imports::resume(&state.db, id).await {
                Ok(job) => Json(crate::jobs::to_json(&job)).into_response(),
                Err(e) => write_error(e, None),
            };
        }
    }
    let req: ImportBody = match parse_body(&body) {
        Ok(r) => r,
        Err(r) => return r,
    };
    let plugin = PluginId::new(a);
    let idem = key(&headers, &format!("import {plugin} {b}"), &body);
    let mut params = serde_json::Map::new();
    if let Some(n) = &req.name {
        params.insert("name".into(), json!(n));
    }
    if let Some(m) = &req.media {
        params.insert("media".into(), Json_::Object(m.clone()));
    }
    let params = if params.is_empty() { Json_::Null } else { Json_::Object(params) };
    match imports::start(&state.db, &plugin, &b, req.input.trim(), params, idem).await {
        Ok(id) => (StatusCode::ACCEPTED, Json(json!({ "import": id }))).into_response(),
        Err(e) => write_error(e, None),
    }
}

/// `/imports/{id}`: `GET` follows an import, `DELETE` undoes it.
pub async fn import_job_route(State(state): State<Arc<AppState>>, Path(id): Path<String>, method: Method) -> Response {
    let Ok(id) = Uuid::parse_str(&id) else {
        return error_response(StatusCode::NOT_FOUND, "not_found", format!("There is no import {id}."));
    };
    let r = match method {
        Method::GET => imports::status(&state.db, id).await,
        Method::DELETE => imports::delete(&state.db, id).await.map(|j| crate::jobs::to_json(&j)),
        _ => return method_not_allowed(),
    };
    match r {
        Ok(v) if method == Method::DELETE => (StatusCode::ACCEPTED, Json(v)).into_response(),
        Ok(v) => Json(v).into_response(),
        Err(e) => write_error(e, None),
    }
}

/// `GET /migrations`.
pub async fn migrations_route(State(state): State<Arc<AppState>>, method: Method) -> Response {
    if method != Method::GET {
        return method_not_allowed();
    }
    match migrations::overview(&state.db).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => write_error(e, None),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct RunParams {
    pub from: Option<i64>,
}

/// `POST /migrations/{plugin}/{entity}/run?from=<scheme>`.
pub async fn run_route(
    State(state): State<Arc<AppState>>,
    Path((plugin, entity)): Path<(PluginId, String)>,
    Query(p): Query<RunParams>,
    method: Method,
) -> Response {
    if method != Method::POST {
        return method_not_allowed();
    }
    let Some(from) = p.from else {
        return error_response(StatusCode::BAD_REQUEST, "invalid", "Say which schema version to update from, with ?from=.");
    };
    match migrations::start(&state.db, &plugin, &entity, from).await {
        Ok(job) => (StatusCode::ACCEPTED, Json(json!({ "job": job }))).into_response(),
        Err(e) => write_error(e, None),
    }
}

/// `GET /migrations/jobs/{id}`.
pub async fn migration_job_route(State(state): State<Arc<AppState>>, Path(id): Path<String>, method: Method) -> Response {
    if method != Method::GET {
        return method_not_allowed();
    }
    let Ok(id) = Uuid::parse_str(&id) else {
        return error_response(StatusCode::NOT_FOUND, "not_found", format!("There is no migration {id}."));
    };
    match migrations::status(&state.db, id).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => write_error(e, None),
    }
}
