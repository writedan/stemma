/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The Stemma server's router and startup, as a library so tests can drive
//! them.

use axum::{
    Router,
    routing::{any, patch, post},
};
use neo4rs::Graph;
use std::sync::Arc;

pub mod install;
pub mod plugins;
pub mod scalars;
pub mod schema;
mod api;
mod objects;

#[derive(Clone)]
pub struct AppState {
    db: Arc<Graph>,
}

/// Gets the database ready to serve: creates the host's scalars, loads
/// every installed schema into memory, and installs the default plugins
/// the first time the server starts.
pub async fn init(graph: &Graph) -> anyhow::Result<()> {
    install::ensure_host_scalars(graph).await?;
    install::load_cache(graph).await?;
    for (id, publication) in plugins::apply_defaults(graph).await? {
        println!("Installed default plugin {id} ({publication:?})");
    }
    Ok(())
}

/// Routes are scoped under `/plugins/{plugin}/...`. Plugin IDs contain
/// slashes, so they are percent-encoded in paths
/// (`github.com%2Fwritedan%2Fstemma-gedcomx`).
pub fn router(db: Arc<Graph>) -> Router {
    let state = Arc::new(AppState { db });

    Router::new()
        .route("/plugins/{plugin}/objects/{entity}/{identifier}", any(api::read::query_dispatch))
        .route("/plugins/{plugin}/objects/{entity}", post(api::write::create_object))
        .route("/plugins/{plugin}/objects/{entity}/{identifier}/{field}", patch(api::write::patch_field))
        .with_state(state)
}