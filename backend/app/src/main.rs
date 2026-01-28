/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/
use anyhow::Result;
use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use neo4rs::{ConfigBuilder, Graph};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;

mod api;
mod data;
mod date;
mod query;

static JWT_SECRET: &[u8] = b"dev-secret-change-me";

fn error_to_response(err: anyhow::Error) -> Response {
    let mut chain = err.chain().map(|e| e.to_string());

    let message = chain
        .next()
        .unwrap_or_else(|| "Internal server error".to_string());

    let causes = chain.collect::<Vec<_>>();

    let body = json!({
        "error": {
            "message": message,
            "causes": causes,
        }
    });

    (StatusCode::INTERNAL_SERVER_ERROR, Json(body)).into_response()
}

macro_rules! wrap_anyhow {
    ($handler:path) => {
        |state: State<Arc<AppState>>| async move {
            match $handler(state).await {
                Ok(val) => val.into_response(),
                Err(err) => error_to_response(err),
            }
        }
    };
}

#[derive(Clone)]
pub struct AppState {
    db: Arc<Graph>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub exp: usize,
}

pub async fn init_neo4j() -> Result<Graph, Box<dyn std::error::Error>> {
    let uri = std::env::var("NEO4J_URI").expect("NEO4J_URL must be set");
    let user = std::env::var("NEO4J_USER").expect("NEO4J_USER must be set");
    let password = std::env::var("NEO4J_PASSWORD").expect("NEO4J_PASSWORD must be set");

    let config = ConfigBuilder::default()
        .uri(&uri)
        .user(&user)
        .password(&password)
        .build()?;

    let graph = Graph::connect(config).await?;

    println!("Connected to Neo4j at {}", uri);

    Ok(graph)
}

pub fn init_api(db: Arc<Graph>) -> Router {
    let state = Arc::new(AppState { db });

    Router::new()
        .route(
            "/auth/agents",
            get(wrap_anyhow!(crate::api::auth::get_agents)),
        )
        .with_state(state)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!(
        r#"
        ┌──────────────────────────────────────────────────────────────────┐
        │                          LICENSE NOTICE                          │
        │  Copyright (C) 2026 Daniel Joseph Michael Write                  │
        │                                                                  │
        │  This program is free software: you can redistribute it and/or   │
        │  modify it under the terms of the GNU Affero General Public      │
        │  License version 3.                                              │
        │                                                                  │
        │  This program is distributed in the hope that it will be useful, │
        │  but WITHOUT ANY WARRANTY; without even the implied warranty of  │
        │  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the    │
        │  GNU Affero General Public License for more details.             │
        │                                                                  │
        │  You should have received a copy of the GNU Affero General       │
        │  Public License along with this program. If not, see             │
        │  <https://www.gnu.org/licenses/#AGPL>.                           │
        └──────────────────────────────────────────────────────────────────┘
"#
    );

    dotenv::dotenv().ok();

    let db = init_neo4j().await?;
    let db = Arc::new(db);

    let app = init_api(db);

    let host = std::env::var("HOST").unwrap_or_else(|_| "0.0.0.0".to_string());
    let port = std::env::var("PORT").unwrap_or_else(|_| "3000".to_string());
    let addr = format!("{}:{}", host, port);

    println!("Server starting on http://{}", addr);

    let listener = tokio::net::TcpListener::bind(&addr).await?;
    axum::serve(listener, app).await?;

    Ok(())
}
