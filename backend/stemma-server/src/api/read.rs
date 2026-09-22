use crate::api::{AppError, ApiResult, IntoApiResult};
use crate::schema::{self, FieldTarget};
use crate::schema::{Selection, SelectionItem};
use crate::AppState;
use anyhow::{anyhow, Context, Result};
use axum::extract::{Path, State};
use axum::http::{Method, StatusCode};
use axum::Json;
use neo4rs::Graph;
use query_builder::neo4rs::execute;
use query_builder::values::{Node, RowValue, PropertyValue};
use query_builder::query;
use serde_json::{json, Value as Json_};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub async fn query_dispatch(
    method: Method,
    state: State<Arc<AppState>>,
    path: Path<(String, String)>,
    selection: Json<Selection>,
) -> Result<Json<Json_>, AppError> {
    if method != Method::from_bytes(b"QUERY").unwrap() {
        return Err(AppError {
            status: StatusCode::METHOD_NOT_ALLOWED,
            error: anyhow::anyhow!("query_dispatch: method '{method}' is not allowed on this route"),
        });
    }

    query_object(state, path, selection).await
}

/// `QUERY /objects/:entity/:identifier`, body: a [`Selection`].
pub async fn query_object(
    State(state): State<Arc<AppState>>,
    Path((entity, identifier)): Path<(String, String)>,
    Json(selection): Json<Selection>,
) -> Result<Json<Json_>, AppError> {
    let version = schema::current_version(&state.db)
        .await
        .internal()?;

    if !schema::entity_exists(&state.db, &entity, version)
        .await
        .internal()?
    {
        return Err(AppError {
            status: StatusCode::NOT_FOUND,
            error: anyhow!("query_object: '{entity}' is not a known entity type"),
        });
    }

    let node = schema::resolve(&state.db, &entity, &identifier)
        .await
        .with_context(|| format!("query_object: failed to find '{entity}' '{identifier}'"))
        .with_status(StatusCode::NOT_FOUND)?;

    let out = render(&state.db, &node, &entity, &selection)
        .await
        .with_context(|| format!("query_object: failed to build the response for '{entity}'"))
        .with_status(StatusCode::BAD_REQUEST)?;

    Ok(Json(out))
}

/// Renders `selection` against `node` (an instance of `entity`), validating
/// every requested field name (and shape) against the schema version that
/// the instance itself was created under.
///
/// Note this deliberately ignores any `version` carried on a `FieldTarget`
/// (the version a *field* pins its target to): reading an existing object
/// always uses the object's own recorded `scheme`, at every level of
/// recursion, never what some ancestor's current field definition happens
/// to expect. A field-pinned version only matters when *creating* or
/// *validating an update against* a value — see objects.rs.
fn render<'a>(
    graph: &'a Graph,
    node: &'a Node,
    entity: &'a str,
    selection: &'a Selection,
) -> Pin<Box<dyn Future<Output = Result<Json_>> + Send + 'a>> {
    Box::pin(async move {
        let version = node_scheme_version(graph, node.id)
            .await
            .with_context(|| format!("render: failed to determine the schema version of '{entity}'"))?;

        let fields = schema::entity_fields(graph, entity, version)
            .await
            .with_context(|| {
                format!(
                    "render: failed to read the fields of '{entity}' (v{version})"
                )
            })?;

        let mut out = serde_json::Map::new();

        // An ephemeral handle for a follow-up PATCH — see identity.rs. Not
        // a stable address; don't persist it, don't look it up later.
        out.insert("_ref".into(), json!(node.id));

        for item in selection {
            let name = item.field_name();

            let def = fields
                .iter()
                .find(|f| f.name == name)
                .ok_or_else(|| anyhow!("render: '{entity}' has no field '{name}'"))?;

            let value = match (&def.target, item) {
                (FieldTarget::Scalar(_), SelectionItem::Leaf(_)) => node
                    .properties
                    .get(name)
                    .cloned()
                    .map(property_to_json)
                    .unwrap_or(Json_::Null),

                (FieldTarget::Type { name: type_name, .. }, SelectionItem::Leaf(_)) => {
                    render_type_field(graph, node, name, type_name, def.many)
                        .await
                        .with_context(|| format!("render: failed to read '{name}'"))?
                }

                (FieldTarget::Entity { name: target_entity, .. }, SelectionItem::Ref(r)) if !def.via => {
                    let rel = if def.inherit { "IS_A" } else { "HAS_VALUE" };

                    render_ref_field(
                        graph,
                        node,
                        name,
                        target_entity,
                        rel,
                        def.many,
                        &r.select,
                    )
                    .await
                    .with_context(|| format!("render: failed to read '{name}'"))?
                }

                (FieldTarget::Entity { name: edge_entity, .. }, SelectionItem::Via(v)) if def.via => {
                    render_via_field(
                        graph,
                        node,
                        name,
                        def.many,
                        edge_entity,
                        &v.edge,
                        &v.select,
                    )
                    .await
                    .with_context(|| format!("render: failed to read '{name}'"))?
                }

                _ => {
                    let expected = match (&def.target, def.via) {
                        (FieldTarget::Scalar(_), _) | (FieldTarget::Type { .. }, _) => {
                            "a bare field name"
                        }
                        (FieldTarget::Entity { .. }, true) => "{field, select, edge}",
                        (FieldTarget::Entity { .. }, false) => "{field, select}",
                    };

                    return Err(anyhow!(
                        "render: '{entity}.{name}' needs {expected}"
                    ));
                }
            };

            out.insert(name.to_string(), value);
        }

        Ok(Json_::Object(out))
    })
}

async fn render_ref_field(
    graph: &Graph,
    node: &Node,
    field: &str,
    target_entity: &str,
    rel: &str,
    many: bool,
    select: &Selection,
) -> Result<Json_> {
    let ctx = || format!("render_ref_field: failed to read '{field}'");

    let targets = related(graph, node, field, rel)
        .await
        .with_context(ctx)?;

    let mut out = Vec::new();

    for t in targets {
        out.push(
            render(graph, &t, target_entity, select)
                .await
                .with_context(ctx)?,
        );
    }

    Ok(if many {
        Json_::Array(out)
    } else {
        out.into_iter().next().unwrap_or(Json_::Null)
    })
}

async fn render_via_field(
    graph: &Graph,
    node: &Node,
    field: &str,
    many: bool,
    _edge_entity: &str,
    edge_select: &Selection,
    target_select: &Selection,
) -> Result<Json_> {
    let ctx = || format!("render_via_field: failed to read '{field}'");

    let edge_nodes = related(graph, node, field, "HAS_VALUE")
        .await
        .with_context(ctx)?;

    let mut out = Vec::new();

    for edge_node in edge_nodes {
        let edge_entity = edge_node.label.clone();

        let edge_json = render(
            graph,
            &edge_node,
            &edge_entity,
            edge_select,
        )
        .await
        .with_context(ctx)?;

        // The via target belongs to the same schema version as the edge
        // instance. Do not use the current schema version here.
        let edge_version = node_scheme_version(graph, edge_node.id)
            .await
            .with_context(ctx)?;

        let via = schema::via_target(
            graph,
            &edge_entity,
            edge_version,
        )
        .await
        .with_context(ctx)?;

        let target_node = related_target(graph, &edge_node)
            .await
            .with_context(ctx)?
            .ok_or_else(|| {
                anyhow!(
                    "render_via_field: '{edge_entity}' is not set up correctly in the schema"
                )
            })?;

        let target_json = render(
            graph,
            &target_node,
            &via.name,
            target_select,
        )
        .await
        .with_context(ctx)?;

        out.push(json!({
            "edge": edge_json,
            "target": target_json,
        }));
    }

    Ok(if many {
        Json_::Array(out)
    } else {
        out.into_iter().next().unwrap_or(Json_::Null)
    })
}

/// A `type`-valued field: either a plain tag property (unit variant) or one
/// or more `:Value` nodes (payload variant).
async fn render_type_field(
    graph: &Graph,
    node: &Node,
    field: &str,
    _type_name: &str,
    many: bool,
) -> Result<Json_> {
    if let Some(tag) = node.properties.get(field) {
        return Ok(property_to_json(tag.clone()));
    }

    let values = related(graph, node, field, "HAS_VALUE")
        .await
        .with_context(|| format!("render_type_field: failed to read '{field}'"))?;

    let mut out = Vec::new();

    for v in values {
        let mut payload = serde_json::Map::new();

        for (k, val) in &v.properties {
            payload.insert(k.clone(), property_to_json(val.clone()));
        }

        out.push(json!({
            "_ref": v.id,
            "variant": v.label,
            "payload": payload,
        }));
    }

    Ok(if many {
        Json_::Array(out)
    } else {
        out.into_iter().next().unwrap_or(Json_::Null)
    })
}

async fn related(
    graph: &Graph,
    node: &Node,
    field: &str,
    rel: &str,
) -> Result<Vec<Node>> {
    let cy = format!(
        "MATCH (n)-[:{rel} {{name:$field}}]->(m) \
         WHERE id(n)=$id \
         RETURN m"
    );

    let q = query!(cy)
        .param("id", PropertyValue::Integer(node.id))
        .param("field", PropertyValue::String(field.to_string()));

    let result = execute(graph, &q)
        .await
        .map_err(|e| anyhow!(e))?;

    Ok(result.nodes_for("m"))
}

async fn related_target(
    graph: &Graph,
    edge_node: &Node,
) -> Result<Option<Node>> {
    let cy = "MATCH (e)-[:HAS_TARGET]->(t) WHERE id(e)=$id RETURN t";

    let q = query!(cy.to_string())
        .param("id", PropertyValue::Integer(edge_node.id));

    let result = execute(graph, &q)
        .await
        .map_err(|e| anyhow!(e))?;

    Ok(result.nodes_for("t").into_iter().next())
}

/// Reads the schema version recorded on an existing instance.
///
/// This is deliberately local to the read path for now. The important
/// invariant is that schema lookups for an existing instance use this value,
/// never `current_version()`.
async fn node_scheme_version(
    graph: &Graph,
    node_id: i64,
) -> Result<i64> {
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

fn property_to_json(v: PropertyValue) -> Json_ {
    match v {
        PropertyValue::String(s) => Json_::String(s),
        PropertyValue::Integer(i) => json!(i),
        PropertyValue::Float(f) => json!(f),
        PropertyValue::Boolean(b) => Json_::Bool(b),
        PropertyValue::StringArray(a) => json!(a),
        PropertyValue::IntegerArray(a) => json!(a),
        PropertyValue::FloatArray(a) => json!(a),
        PropertyValue::BooleanArray(a) => json!(a),
        PropertyValue::Null => Json_::Null,
    }
}