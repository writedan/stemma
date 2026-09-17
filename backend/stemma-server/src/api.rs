/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

pub mod read;
pub mod write;

use axum::{
    response::{IntoResponse, Response},
    http::StatusCode,
    Json
};
use serde_json::json;

pub(crate) struct AppError {
    pub status: StatusCode,
    pub error: anyhow::Error,
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let mut chain = self.error.chain();
        let message = chain.next().unwrap().to_string();
        let causes: Vec<String> = chain.map(|c| c.to_string()).collect();

        let body = json!({
            "error": {
                "message": message,
                "causes": causes
            }
        });

        (self.status, Json(body)).into_response()
    }
}

pub(crate) type ApiResult<T> = Result<T, AppError>;

pub(crate) trait IntoApiResult<T> {
    fn with_status(self, status: StatusCode) -> ApiResult<T>;

    fn internal(self) -> ApiResult<T> where Self: Sized {
        self.with_status(StatusCode::INTERNAL_SERVER_ERROR)
    }
}

impl<T> IntoApiResult<T> for anyhow::Result<T> {
    fn with_status(self, status: StatusCode) -> ApiResult<T> {
        self.map_err(|error| AppError { status, error })
    }
}