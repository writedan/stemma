/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

use neo4rs::{ConfigBuilder, Graph};
use std::sync::Arc;

async fn init_neo4j() -> std::result::Result<Graph, Box<dyn std::error::Error>> {
    let uri = std::env::var("NEO4J_URI").expect("NEO4J_URI must be set");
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

#[tokio::main]
async fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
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
    stemma_server::init(&db).await.map_err(|e| format!("{e:#}"))?;
    tokio::spawn(stemma_server::blobs::run_sweeper(db.clone()));
    let db = Arc::new(db);

    let app = stemma_server::router(db);

    let host = std::env::var("HOST").unwrap_or_else(|_| "0.0.0.0".to_string());
    let port = std::env::var("PORT").unwrap_or_else(|_| "3000".to_string());
    let addr = format!("{}:{}", host, port);

    println!("Server starting on http://{}", addr);

    let listener = tokio::net::TcpListener::bind(&addr).await?;
    axum::serve(listener, app).await?;

    Ok(())
}