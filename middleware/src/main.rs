use axum::{
    extract::State,
    response::Json,
    routing::get,
    Router,
};
use neo4rs::{Graph, ConfigBuilder};
use serde_json::{json, Value};
use std::sync::Arc;

mod api;

#[derive(Clone)]
pub struct AppState {
    db: Arc<Graph>,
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
        .with_state(state)
}


#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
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