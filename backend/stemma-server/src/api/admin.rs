/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

use crate::api::{method_not_allowed, write_error};
use crate::AppState;
use axum::extract::{Query, State};
use axum::http::Method;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

#[derive(Debug, Deserialize)]
pub struct ReindexParams {
    pub plugin: Option<String>,
}

/// `POST /admin/reindex?plugin=`: rebuilds search keys (2j).
pub async fn reindex_route(State(state): State<Arc<AppState>>, Query(p): Query<ReindexParams>, method: Method) -> Response {
    if method != Method::POST {
        return method_not_allowed();
    }
    match crate::admin::reindex(&state.db, p.plugin.as_deref().filter(|s| !s.is_empty())).await {
        Ok(n) => Json(json!({ "reindexed": n })).into_response(),
        Err(e) => write_error(e, None),
    }
}