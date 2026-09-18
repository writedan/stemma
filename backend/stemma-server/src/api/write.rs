/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

use crate::api::{AppError, IntoApiResult};
use crate::objects::{self, FieldPatch};
use crate::schema;
use crate::AppState;
use anyhow::{anyhow, Context};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use serde_json::{json, Value as Json_};
use std::sync::Arc;

/// `POST /objects/:entity` — create.
pub async fn create_object(
    State(state): State<Arc<AppState>>,
    Path(entity): Path<String>,
    Json(payload): Json<Json_>,
) -> Result<Json<Json_>, AppError> {
    let ctx = || format!("create_object: failed to create a new '{entity}'");

    if !schema::entity_exists(&state.db, &entity)
        .await
        .with_context(ctx)
        .internal()?
    {
        return Err(AppError {
            status: StatusCode::NOT_FOUND,
            error: anyhow!("'{entity}' is not a known entity type").context(ctx()),
        });
    }

    let node_id = objects::create_instance(&state.db, &entity, &payload)
        .await
        .with_context(ctx)
        .with_status(StatusCode::BAD_REQUEST)?;

    Ok(Json(json!({ "_ref": node_id })))
}

/// `PATCH /objects/:entity/:identifier/:field` — edit one field.
///
/// Identifiable-target fields (`Place`, `Agent`, another `Person`, ...) take
/// `add`/`remove` keyed by `identifier`. Non-identifiable fields (`Fact`,
/// `Name`, `EventRole`, ...) take `add`/`remove`/`update` keyed by `_ref` —
/// the ephemeral handle a prior `QUERY` response returned for that object.
pub async fn patch_field(
    State(state): State<Arc<AppState>>,
    Path((entity, identifier, field)): Path<(String, String, String)>,
    Json(patch): Json<FieldPatch>,
) -> Result<Json<Json_>, AppError> {
    if !schema::entity_exists(&state.db, &entity).await.internal()? {
        return Err(AppError {
            status: StatusCode::NOT_FOUND,
            error: anyhow!("patch_field: '{entity}' is not a known entity type"),
        });
    }
    let node = schema::resolve(&state.db, &entity, &identifier)
        .await
        .with_context(|| format!("patch_field: failed to find '{entity}' '{identifier}'"))
        .with_status(StatusCode::NOT_FOUND)?;

    let fields = schema::entity_fields(&state.db, &entity)
        .await
        .with_context(|| format!("patch_field: failed to read the fields of '{entity}'"))
        .internal()?;
    let def = fields
        .iter()
        .find(|f| f.name == field)
        .ok_or_else(|| anyhow!("patch_field: '{entity}' has no field '{field}'"))
        .with_status(StatusCode::BAD_REQUEST)?;

    objects::apply_patch(&state.db, node.id, def, &patch)
        .await
        .with_context(|| format!("patch_field: failed to update '{field}' on '{entity}'"))
        .with_status(StatusCode::BAD_REQUEST)?;
    Ok(Json(json!({ "ok": true })))
}