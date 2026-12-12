/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The Stemma server's router, as a library so tests can drive it.

use axum::{
    Router,
    routing::{any, patch, post},
};
use neo4rs::Graph;
use std::sync::Arc;

pub mod schema;
mod objects;
mod api;

#[derive(Clone)]
pub struct AppState {
    db: Arc<Graph>,
}

/// Routes are all scoped under `/plugins/:plugin/...`, with `:plugin`
/// deserializing into `schema::PluginId` — there is no default-plugin
/// fallback here, even though `schema::PluginId::core()` is, today, the
/// only identity anything actually resolves against. Every caller
/// (including whatever seeds the bootstrapping schema) passes it
/// explicitly, so this route shape needs no change once a second real
/// plugin exists — only what's *behind* `PluginId::core()`'s special
/// status (install pipeline, permissions, etc.) will.
pub fn router(db: Arc<Graph>) -> Router {
    let state = Arc::new(AppState { db });

    Router::new()
        .route("/plugins/{plugin}/objects/{entity}/{identifier}", any(api::read::query_dispatch))
        .route("/plugins/{plugin}/objects/{entity}", post(api::write::create_object))
        .route("/plugins/{plugin}/objects/{entity}/{identifier}/{field}", patch(api::write::patch_field))
        .with_state(state)
}