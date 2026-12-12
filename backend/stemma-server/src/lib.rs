/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The Stemma server's router and startup, as a library so tests can drive
//! them.

use axum::{routing::any, Router};
use neo4rs::Graph;
use std::sync::Arc;

pub mod admin;
pub mod convert;
pub mod install;
pub mod plugins;
pub mod scalars;
pub mod schema;
pub mod write;
mod api;

#[derive(Clone)]
pub struct AppState {
    db: Arc<Graph>,
}

/// Gets the database ready to serve: creates the constraints and indexes,
/// the host's scalars, loads every installed schema into memory, installs
/// the default plugins the first time the server starts, and rebuilds the
/// search keys if their settings changed.
pub async fn init(graph: &Graph) -> anyhow::Result<()> {
    admin::ensure_schema(graph).await?;
    install::ensure_host_scalars(graph).await?;
    install::load_cache(graph).await?;
    for (id, publication) in plugins::apply_defaults(graph).await? {
        println!("Installed default plugin {id} ({publication:?})");
    }
    admin::reindex_if_needed(graph).await?;
    Ok(())
}

/// Plugin IDs contain slashes, so they are percent-encoded in paths
/// (`github.com%2Fwritedan%2Fstemma-gedcomx`). Each path has one handler,
/// which dispatches on the method.
pub fn router(db: Arc<Graph>) -> Router {
    let state = Arc::new(AppState { db });

    Router::new()
        .route("/plugins/{plugin}/objects/{entity}", any(api::objects::entity_route))
        .route("/plugins/{plugin}/objects/{entity}/{identifier}", any(api::objects::identifier_route))
        .route("/plugins/{plugin}/objects/{entity}/{identifier}/{field}", any(api::objects::identifier_field_route))
        .route("/objects/{id}", any(api::objects::object_route))
        .route("/objects/{id}/{field}", any(api::objects::object_field_route))
        .route("/batch", any(api::objects::batch_route))
        .route("/admin/reindex", any(api::admin::reindex_route))
        .layer(axum::extract::DefaultBodyLimit::max(10 * 1024 * 1024))
        .with_state(state)
}