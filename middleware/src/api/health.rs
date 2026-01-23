/**
 * Copyright (C) 2026 Daniel Joseph Michael Write
 * 
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3.
*/

use axum::{
    extract::State,
    response::Json
};
use crate::AppState;
use serde_json::{json, Value};
use std::sync::Arc;

pub async fn health_check(State(state): State<Arc<AppState>>) -> Json<Value> {
	let db_status = match state.db.run(
        neo4rs::query("RETURN 1 as num")
    ).await {
        Ok(_) => "connected",
        Err(_) => "disconnected",
    };

    Json(json!({
        "status": "ok",
        "database": db_status
    }))
}