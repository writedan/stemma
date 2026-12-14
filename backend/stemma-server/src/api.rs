/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

pub mod admin;
pub mod blobs;
pub mod functions;
pub mod lists;
pub mod objects;
pub mod plugins;
pub mod read;
pub mod schema;

use crate::write::WriteError;
use axum::{
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

/// A write error as an HTTP response, with a stable `code` a client can act
/// on and a `message` a person can read. In a batch, `index` names the op
/// that failed.
pub(crate) fn write_error(e: WriteError, index: Option<usize>) -> Response {
    if let WriteError::Database(source) = &e {
        eprintln!("database error: {source:#}");
    }
    let status = StatusCode::from_u16(e.status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut body = json!({ "code": e.code(), "message": e.to_string() });
    match &e {
        WriteError::Blocked { blockers } => body["blockers"] = json!(blockers),
        WriteError::Conflict { current_rev: Some(r), .. } => body["currentRev"] = json!(r),
        _ => {}
    }
    if let Some(i) = index {
        body["index"] = json!(i);
    }
    (status, Json(json!({ "error": body }))).into_response()
}

pub(crate) fn error_response(status: StatusCode, code: &str, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": { "code": code, "message": message.into() } }))).into_response()
}

pub(crate) fn method_not_allowed() -> Response {
    error_response(StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed", "That can't be done here.")
}

/// The revision in an `If-Match` header: `"7"`, `W/"7"` or `7`.
pub(crate) fn if_match(headers: &HeaderMap) -> Result<i64, Response> {
    let raw = headers.get("if-match").and_then(|v| v.to_str().ok()).ok_or_else(|| {
        error_response(
            StatusCode::PRECONDITION_REQUIRED,
            "if_match_required",
            "Say which version you are changing, with an If-Match header.",
        )
    })?;
    raw.trim()
        .trim_start_matches("W/")
        .trim_matches('"')
        .parse()
        .map_err(|_| error_response(StatusCode::BAD_REQUEST, "invalid", "The If-Match header should be a version number."))
}

pub(crate) fn etag(rev: i64) -> (axum::http::HeaderName, String) {
    (axum::http::header::ETAG, format!("\"{rev}\""))
}
