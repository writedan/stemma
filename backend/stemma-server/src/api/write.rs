use crate::api::{AppError, IntoApiResult};
use crate::objects::{self, FieldPatch, PatchOutcome};
use crate::schema;
use crate::AppState;
use anyhow::{anyhow, Context};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use neo4rs::Graph;
use query_builder::neo4rs::execute;
use query_builder::values::{RowValue, PropertyValue};
use query_builder::query;
use serde_json::{json, Value as Json_};
use std::sync::Arc;

/// `POST /objects/:entity` — create.
pub async fn create_object(
    State(state): State<Arc<AppState>>,
    Path(entity): Path<String>,
    Json(payload): Json<Json_>,
) -> Result<Json<Json_>, AppError> {
    let ctx = || format!("create_object: failed to create a new '{entity}'");

    // A new top-level object is created against the current schema.
    let version = schema::current_version(&state.db)
        .await
        .with_context(ctx)
        .internal()?;

    if !schema::entity_exists(&state.db, &entity, version)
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
/// `remove` isn't wired up yet — see `objects::apply_patch`'s doc comment.
///
/// The field definition itself is loaded from the owner's *own* schema
/// version, so `def.target`'s pinned version reflects what the owner, as
/// it actually is, currently expects of this field. `objects::apply_patch`
/// uses that pinned version for anything newly `add`ed, and — for an
/// `update` against an existing sub-entity/variant — compares it against
/// that sub-entity's own recorded version before writing anything. A
/// mismatch comes back as `PatchOutcome::NeedsMigration`, which this
/// handler turns into a 409 rather than applying a stale-shaped write.
pub async fn patch_field(
    State(state): State<Arc<AppState>>,
    Path((entity, identifier, field)): Path<(String, String, String)>,
    Json(patch): Json<FieldPatch>,
) -> Result<(StatusCode, Json<Json_>), AppError> {
    let ctx = || format!("patch_field: failed to update '{field}' on '{entity}'");

    // The entity name must still be a currently known entity type so that
    // this route cannot silently operate on an obsolete/unknown type name.
    let current_version = schema::current_version(&state.db)
        .await
        .with_context(|| "patch_field: failed to determine the current schema version".to_string())
        .internal()?;

    if !schema::entity_exists(&state.db, &entity, current_version)
        .await
        .internal()?
    {
        return Err(AppError {
            status: StatusCode::NOT_FOUND,
            error: anyhow!("patch_field: '{entity}' is not a known entity type"),
        });
    }

    let node = schema::resolve(&state.db, &entity, &identifier)
        .await
        .with_context(|| format!("patch_field: failed to find '{entity}' '{identifier}'"))
        .with_status(StatusCode::NOT_FOUND)?;

    // Existing objects must be interpreted according to their own schema
    // version, not the current one.
    let version = node_scheme_version(&state.db, node.id)
        .await
        .with_context(|| format!("patch_field: failed to determine the schema version of '{entity}'"))
        .internal()?;

    let fields = schema::entity_fields(&state.db, &entity, version)
        .await
        .with_context(|| {
            format!(
                "patch_field: failed to read the fields of '{entity}' (v{version})"
            )
        })
        .internal()?;

    let def = fields
        .iter()
        .find(|f| f.name == field)
        .ok_or_else(|| anyhow!("patch_field: '{entity}' has no field '{field}'"))
        .with_status(StatusCode::BAD_REQUEST)?;

    let outcome = objects::apply_patch(&state.db, node.id, def, &patch)
        .await
        .with_context(ctx)
        .with_status(StatusCode::BAD_REQUEST)?;

    Ok(match outcome {
        PatchOutcome::Applied => (StatusCode::OK, Json(json!({ "ok": true }))),
        PatchOutcome::NeedsMigration { old_schema, current_values, new_schema } => (
            StatusCode::CONFLICT,
            Json(json!({
                "error": "needs_migration",
                "field": field,
                "old_schema": old_schema,
                "current_values": current_values,
                "new_schema": new_schema,
            })),
        ),
    })
}

/// Reads the schema version recorded on an existing instance.
///
/// `patch_field` needs this before looking up the field definition because
/// the object may predate the currently published schema.
async fn node_scheme_version(
    graph: &Graph,
    node_id: i64,
) -> anyhow::Result<i64> {
    let cy = "MATCH (n) WHERE id(n)=$id RETURN n.scheme AS scheme";

    let q = query!(cy.to_string())
        .param("id", PropertyValue::Integer(node_id));

    let result = execute(graph, &q)
        .await
        .map_err(|e| anyhow!(e))
        .context("node_scheme_version: failed to read the instance schema version")?;

    result
        .rows
        .into_iter()
        .next()
        .and_then(|r| match r.columns.get("scheme") {
            Some(RowValue::Scalar(PropertyValue::Integer(v))) => Some(*v),
            _ => None,
        })
        .ok_or_else(|| {
            anyhow!(
                "node_scheme_version: nothing found for _ref {node_id}, \
                 or it has no schema version"
            )
        })
}