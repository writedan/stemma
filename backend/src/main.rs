/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3.
*/
use axum::{
    Router,
    routing::{get, post},
};
use neo4rs::{ConfigBuilder, Graph};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

mod api;
mod data;
mod date;

static JWT_SECRET: &[u8] = b"dev-secret-change-me";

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
        .route("/", get(crate::api::health::health_check))
        .route("/auth/agents", get(crate::api::auth::get_agents))
        .route("/auth/signin", post(crate::api::auth::login))
        .with_state(state)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!(
        r#"
        Copyright (C) 2026 Daniel Joseph Michael Write

        This program is free software: you can redistribute it and/or modify
        it under the terms of the GNU Affero General Public License version 3.

        This program is distributed in the hope that it will be useful,
        but WITHOUT ANY WARRANTY; without even the implied warranty of
        MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
        GNU Affero General Public License for more details.

        You should have received a copy of the GNU Affero General Public License
        along with this program.  If not, see <https://www.gnu.org/licenses/>.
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
