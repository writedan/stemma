/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The plugin routes (4b):
//!
//! * `GET /plugins`: every installed plugin's current release.
//! * `POST /plugins` with a `.stemma` file as the body: installs or
//!   upgrades it. A first install waits for approval.
//! * `GET /plugins/{id}`: every release of one plugin.
//! * `POST /plugins/{id}/approve`, `/disable`, `/enable`.
//! * `DELETE /plugins/{id}?purge=true`: removes it; `GET
//!   /plugins/{id}/uninstall` follows the removal.

use crate::api::{error_response, method_not_allowed, write_error};
use crate::plugins::{lifecycle, package, registry};
use crate::schema::PluginId;
use crate::AppState;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use query_builder::neo4rs::execute;
use query_builder::query;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

/// `/plugins`.
pub async fn plugins_route(State(state): State<Arc<AppState>>, method: Method, body: Body) -> Response {
    match method {
        Method::GET => {
            let items: Vec<_> = registry::heads().iter().map(|r| lifecycle::describe(r)).collect();
            let waiting: Vec<_> = registry::all_pending().iter().map(|r| lifecycle::describe(r)).collect();
            Json(json!({ "items": items, "waiting": waiting })).into_response()
        }
        Method::POST => {
            let bytes = match axum::body::to_bytes(body, package::MAX_PACKAGE).await {
                Ok(b) => b.to_vec(),
                Err(_) => {
                    return error_response(
                        StatusCode::PAYLOAD_TOO_LARGE,
                        "too_large",
                        format!("A plugin package can be at most {} MB.", package::MAX_PACKAGE >> 20),
                    )
                }
            };
            match lifecycle::install(&state.db, bytes, false).await {
                Ok(done) => {
                    let status = if done.state == "pending_approval" { StatusCode::ACCEPTED } else { StatusCode::CREATED };
                    (status, Json(json!(done))).into_response()
                }
                Err(e) => write_error(e, None),
            }
        }
        _ => method_not_allowed(),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct UninstallParams {
    pub purge: Option<String>,
}

/// `/plugins/{id}`.
pub async fn plugin_route(
    State(state): State<Arc<AppState>>,
    Path(id): Path<PluginId>,
    Query(p): Query<UninstallParams>,
    method: Method,
) -> Response {
    match method {
        Method::GET => {
            let releases = registry::releases(&id);
            if releases.is_empty() {
                return error_response(StatusCode::NOT_FOUND, "not_found", format!("There is no plugin '{id}'."));
            }
            let items: Vec<_> = releases.iter().rev().map(|r| lifecycle::describe(r)).collect();
            Json(json!({ "id": id, "releases": items })).into_response()
        }
        Method::DELETE => {
            let purge = matches!(p.purge.as_deref(), Some("1" | "true" | "yes"));
            match lifecycle::uninstall(&state.db, &id, purge).await {
                Ok(None) => StatusCode::NO_CONTENT.into_response(),
                Ok(Some(job)) => (StatusCode::ACCEPTED, Json(json!({ "job": job, "state": "uninstalling" }))).into_response(),
                Err(e) => write_error(e, None),
            }
        }
        _ => method_not_allowed(),
    }
}

/// `/plugins/{id}/{action}`: `approve`, `disable`, `enable`, and `GET
/// uninstall`.
pub async fn plugin_action_route(State(state): State<Arc<AppState>>, Path((id, action)): Path<(PluginId, String)>, method: Method) -> Response {
    match (method, action.as_str()) {
        (Method::POST, "approve") => match lifecycle::approve(&state.db, &id).await {
            Ok(done) => Json(json!(done)).into_response(),
            Err(e) => write_error(e, None),
        },
        (Method::POST, "disable" | "enable") => match lifecycle::set_enabled(&state.db, &id, action == "enable").await {
            Ok(s) => Json(json!({ "id": id, "state": s })).into_response(),
            Err(e) => write_error(e, None),
        },
        (Method::GET, "uninstall") => {
            let q = query!("MATCH (j:Job {kind: 'uninstall', plugin: $p}) RETURN j._id AS id ORDER BY j._id DESC LIMIT 1")
                .param("p", id.as_str());
            let job = match execute(&state.db, &q).await {
                Ok(r) => r.rows.first().and_then(|row| crate::write::nodes::id_col(row, "id")),
                Err(e) => return write_error(crate::write::WriteError::from_db(e), None),
            };
            let Some(job) = job else {
                let state = registry::head(&id).map(|r| r.state.as_str()).unwrap_or("removed");
                return Json(json!({ "id": id, "state": state })).into_response();
            };
            match crate::jobs::get(&state.db, job).await {
                Ok(Some(j)) => {
                    let left = lifecycle::count_records(&state.db, &id).await.unwrap_or(0);
                    let mut out = crate::jobs::to_json(&j);
                    out["left"] = json!(left);
                    Json(out).into_response()
                }
                Ok(None) => error_response(StatusCode::NOT_FOUND, "not_found", "Nothing is being removed."),
                Err(e) => write_error(e, None),
            }
        }
        _ => method_not_allowed(),
    }
}
