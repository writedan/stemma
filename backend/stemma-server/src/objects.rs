use crate::api::{AppError, IntoApiResult};
use crate::objects::{self, FieldPatch, PatchOutcome};
use crate::schema::{self, PluginId};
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

/// `POST /plugins/:plugin/objects/:entity` — create.
pub async fn create_object(
    State(state): State<Arc<AppState>>,
    Path((plugin, entity)): Path<(PluginId, String)>,
    Json(payload): Json<Json_>,
) -> Result<Json<Json_>, AppError> {
    let ctx = || format!("create_object: failed to create a new '{entity}' (plugin '{plugin}')");

    // A new top-level object is created against the current schema
    // version of the named plugin.
    let version = schema::current_version(&state.db, &plugin)
        .await
        .with_context(ctx)
        .internal()?;

    if !schema::entity_exists(&state.db, &plugin, &entity, version)
        .await
        .with_context(ctx)
        .internal()?
    {
        return Err(AppError {
            status: StatusCode::NOT_FOUND,
            error: anyhow!("'{entity}' is not a known entity type").context(ctx()),
        });
    }

    let node_id = objects::create_instance(&state.db, &plugin, &entity, &payload)
        .await
        .with_context(ctx)
        .with_status(StatusCode::BAD_REQUEST)?;

    Ok(Json(json!({ "_ref": node_id })))
}

/// `PATCH /plugins/:plugin/objects/:entity/:identifier/:field` — edit one field.
///
/// Identifiable-target fields (`Place`, `Agent`, another `Person`, ...) take
/// `add`/`remove` keyed by `identifier`. Non-identifiable fields (`Fact`,
/// `Name`, `EventRole`, ...) take `add`/`remove`/`update` keyed by `_ref` —
/// the ephemeral handle a prior `QUERY` response returned for that object.
/// `remove` isn't wired up yet — see `objects::apply_patch`'s doc comment.
///
/// `:plugin` and `:entity` together pick the route; `plugin` must still
/// currently be a known entity type of that plugin so this route cannot
/// silently operate on an obsolete/unknown type name. The field
/// definition itself, though, is loaded from the resolved *instance's
/// own* recorded schema identity, not the route's plugin/current version
/// — see the comment at `node_plugin`/`version` below for why those can,
/// in principle, ever diverge, and what this handler does about it.
///
/// `objects::apply_patch` uses that pinned identity for anything newly
/// `add`ed, and — for an `update` against an existing sub-entity/variant —
/// compares it against that sub-entity's own recorded identity before
/// writing anything. A mismatch comes back as
/// `PatchOutcome::NeedsMigration`, which this handler turns into a 409
/// rather than applying a stale-shaped write.
pub async fn patch_field(
    State(state): State<Arc<AppState>>,
    Path((plugin, entity, identifier, field)): Path<(PluginId, String, String, String)>,
    Json(patch): Json<FieldPatch>,
) -> Result<(StatusCode, Json<Json_>), AppError> {
    let ctx = || format!("patch_field: failed to update '{field}' on '{entity}' (plugin '{plugin}')");

    // The entity name must still be a currently known entity type, under
    // this route's plugin, so that this route cannot silently operate on
    // an obsolete/unknown type name.
    let current_version = schema::current_version(&state.db, &plugin)
        .await
        .with_context(|| "patch_field: failed to determine the current schema version".to_string())
        .internal()?;

    if !schema::entity_exists(&state.db, &plugin, &entity, current_version)
        .await
        .internal()?
    {
        return Err(AppError {
            status: StatusCode::NOT_FOUND,
            error: anyhow!("patch_field: '{entity}' is not a known entity type"),
        });
    }

    let node = schema::resolve(&state.db, &plugin, &entity, &identifier)
        .await
        .with_context(|| format!("patch_field: failed to find '{entity}' '{identifier}'"))
        .with_status(StatusCode::NOT_FOUND)?;

    // Existing objects must be interpreted according to their own
    // recorded schema identity, not the route's plugin/current version.
    // `resolve` above only ever searches within the route's own plugin
    // today, so in practice these coincide right now — but reading the
    // instance's identity back explicitly here is what keeps that an
    // invariant this code actively enforces, rather than one it merely
    // happens to satisfy because nothing else exists yet.
    let (node_plugin, version) = node_scheme_and_plugin(&state.db, node.id)
        .await
        .with_context(|| format!("patch_field: failed to determine the schema identity of '{entity}'"))
        .internal()?;

    let fields = schema::entity_fields(&state.db, &node_plugin, &entity, version)
        .await
        .with_context(|| {
            format!(
                "patch_field: failed to read the fields of '{entity}' (plugin '{node_plugin}', v{version})"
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

/// Reads the schema identity — plugin and version — recorded on an
/// existing instance.
///
/// `patch_field` needs this before looking up the field definition
/// because the object may predate the currently published schema, or
/// (in principle, once cross-plugin field targets exist) belong to a
/// different plugin than the route names.
async fn node_scheme_and_plugin(
    graph: &Graph,
    node_id: i64,
) -> anyhow::Result<(PluginId, i64)> {
    let cy = "MATCH (n) WHERE id(n)=$id RETURN n.scheme AS scheme, n.plugin AS plugin";

    let q = query!(cy.to_string())
        .param("id", PropertyValue::Integer(node_id));

    let result = execute(graph, &q)
        .await
        .map_err(|e| anyhow!(e))
        .context("node_scheme_and_plugin: failed to read the instance's schema identity")?;

    let row = result
        .rows
        .into_iter()
        .next()
        .ok_or_else(|| {
            anyhow!(
                "node_scheme_and_plugin: nothing found for _ref {node_id}"
            )
        })?;

    let scheme = match row.columns.get("scheme") {
        Some(RowValue::Scalar(PropertyValue::Integer(v))) => *v,
        _ => {
            return Err(anyhow!(
                "node_scheme_and_plugin: _ref {node_id} has no schema version"
            ))
        }
    };
    let plugin = match row.columns.get("plugin") {
        Some(RowValue::Scalar(PropertyValue::String(s))) => PluginId::new(s.clone()),
        _ => {
            return Err(anyhow!(
                "node_scheme_and_plugin: _ref {node_id} has no recorded plugin"
            ))
        }
    };

    Ok((plugin, scheme))
}