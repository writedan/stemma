/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The user's own lists over HTTP (`crate::lists`):
//!
//! * `GET /choices/{plugin}/{type}`: every choice, as a tree.
//! * `POST /choices/{plugin}/{type}` with `{ "label", "under"? }`: adds a
//!   choice, answering `{ "name" }`.
//! * `POST /choices/{plugin}/{type}/spellings` with `{ "choice", "spelling" }`.
//! * `POST /choices/{plugin}/{type}/merge` with `{ "from", "into" }`:
//!   answers `{ "moved" }`, the number of records changed.

use crate::api::{error_response, method_not_allowed, write_error};
use crate::lists;
use crate::schema::PluginId;
use crate::AppState;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

fn body<T: serde::de::DeserializeOwned>(b: &[u8]) -> Result<T, Response> {
    serde_json::from_slice(b).map_err(|e| error_response(StatusCode::BAD_REQUEST, "invalid", format!("The request couldn't be read: {e}")))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddBody {
    label: String,
    #[serde(default)]
    under: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpellingBody {
    choice: String,
    spelling: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MergeBody {
    from: String,
    into: String,
}

pub async fn type_route(State(state): State<Arc<AppState>>, Path((plugin, ty)): Path<(PluginId, String)>, method: Method, b: Bytes) -> Response {
    match method {
        Method::GET => match lists::show(&plugin, &ty) {
            Ok(v) => Json(v).into_response(),
            Err(e) => write_error(e, None),
        },
        Method::POST => {
            let a: AddBody = match body(&b) {
                Ok(a) => a,
                Err(r) => return r,
            };
            match lists::add(&state.db, &plugin, &ty, &a.label, a.under.as_deref()).await {
                Ok(name) => (StatusCode::CREATED, Json(json!({ "name": name }))).into_response(),
                Err(e) => write_error(e, None),
            }
        }
        _ => method_not_allowed(),
    }
}

pub async fn action_route(State(state): State<Arc<AppState>>, Path((plugin, ty, action)): Path<(PluginId, String, String)>, method: Method, b: Bytes) -> Response {
    if method != Method::POST {
        return method_not_allowed();
    }
    match action.as_str() {
        "spellings" => {
            let s: SpellingBody = match body(&b) {
                Ok(s) => s,
                Err(r) => return r,
            };
            match lists::add_spelling(&state.db, &plugin, &ty, &s.choice, &s.spelling).await {
                Ok(()) => Json(json!({})).into_response(),
                Err(e) => write_error(e, None),
            }
        }
        "merge" => {
            let m: MergeBody = match body(&b) {
                Ok(m) => m,
                Err(r) => return r,
            };
            match lists::merge(&state.db, &plugin, &ty, &m.from, &m.into).await {
                Ok(n) => Json(json!({ "moved": n })).into_response(),
                Err(e) => write_error(e, None),
            }
        }
        other => error_response(StatusCode::NOT_FOUND, "not_found", format!("There is nothing called '{other}' here.")),
    }
}
