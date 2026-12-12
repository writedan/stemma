/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

use crate::api::{AppError, IntoApiResult};
use crate::objects::{node_identity, property_to_json};
use crate::schema::{self, FieldTarget, PluginId};
use crate::schema::{Selection, SelectionItem};
use crate::AppState;
use anyhow::{anyhow, Context, Result};
use axum::extract::{Path, State};
use axum::http::{Method, StatusCode};
use axum::Json;
use neo4rs::Graph;
use query_builder::neo4rs::execute;
use query_builder::values::{Node, PropertyValue};
use query_builder::query;
use serde_json::{json, Value as Json_};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub async fn query_dispatch(
    method: Method,
    state: State<Arc<AppState>>,
    path: Path<(PluginId, String, String)>,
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

/// `QUERY /plugins/:plugin/objects/:entity/:identifier`, body: a [`Selection`].
pub async fn query_object(
    State(state): State<Arc<AppState>>,
    Path((plugin, entity, identifier)): Path<(PluginId, String, String)>,
    Json(selection): Json<Selection>,
) -> Result<Json<Json_>, AppError> {
    let version = schema::current_version(&plugin).with_status(StatusCode::NOT_FOUND)?;

    if !schema::entity_exists(&plugin, &entity, version).internal()? {
        return Err(AppError {
            status: StatusCode::NOT_FOUND,
            error: anyhow!("query_object: '{entity}' is not a known entity type"),
        });
    }

    let node = schema::resolve(&state.db, &plugin, &entity, &identifier)
        .await
        .with_context(|| format!("query_object: failed to find '{entity}' '{identifier}'"))
        .with_status(StatusCode::NOT_FOUND)?;

    let out = render(&state.db, &node, &entity, &selection)
        .await
        .with_context(|| format!("query_object: failed to build the response for '{entity}'"))
        .with_status(StatusCode::BAD_REQUEST)?;

    Ok(Json(out))
}

/// Renders `selection` against `node` (an instance of `entity`), checking
/// every requested field against the scheme the instance itself was
/// created under, at every level: reading always uses each node's own
/// `(plugin, scheme)`, never what an ancestor's field expects. A derived
/// field is computed by `render_derived_field`, as it isn't stored.
fn render<'a>(
    graph: &'a Graph,
    node: &'a Node,
    entity: &'a str,
    selection: &'a Selection,
) -> Pin<Box<dyn Future<Output = Result<Json_>> + Send + 'a>> {
    Box::pin(async move {
        let (plugin, version) = node_identity(graph, node.id)
            .await
            .with_context(|| format!("render: failed to determine the schema identity of '{entity}'"))?;

        let fields = schema::entity_fields(&plugin, entity, version).with_context(|| {
            format!("render: failed to read the fields of '{entity}' (plugin '{plugin}', v{version})")
        })?;

        let mut out = serde_json::Map::new();

        // An ephemeral handle for a follow-up PATCH (a raw Neo4j id). Not
        // a stable address; don't persist it, don't look it up later.
        out.insert("_ref".into(), json!(node.id));

        for item in selection {
            let name = item.field_name();

            let def = fields
                .iter()
                .find(|f| f.name == name)
                .ok_or_else(|| anyhow!("render: '{entity}' has no field '{name}'"))?;

            let value = if let Some(hops) = &def.derived {
                render_derived_field(graph, node, def, hops, item)
                    .await
                    .with_context(|| format!("render: failed to read '{name}'"))?
            } else {
                match (&def.target, item) {
                    (FieldTarget::Scalar { .. }, SelectionItem::Leaf(_)) => node
                        .properties
                        .get(name)
                        .cloned()
                        .map(property_to_json)
                        .unwrap_or(Json_::Null),

                    (FieldTarget::Type { .. }, SelectionItem::Leaf(_)) => {
                        let values = type_field_values(graph, node, name)
                            .await
                            .with_context(|| format!("render: failed to read '{name}'"))?;
                        shape_many(values, def.many)
                    }

                    (FieldTarget::Entity { name: target_entity, .. }, SelectionItem::Ref(r)) if !def.via => {
                        render_ref_field(graph, node, name, target_entity, def.many, &r.select)
                            .await
                            .with_context(|| format!("render: failed to read '{name}'"))?
                    }

                    (FieldTarget::Entity { .. }, SelectionItem::Via(v)) if def.via => {
                        render_via_field(graph, node, name, def.many, &v.edge, &v.select)
                            .await
                            .with_context(|| format!("render: failed to read '{name}'"))?
                    }

                    _ => {
                        let expected = match (&def.target, def.via) {
                            (FieldTarget::Scalar { .. }, _) | (FieldTarget::Type { .. }, _) => "a bare field name",
                            (FieldTarget::Entity { .. }, true) => "{field, select, edge}",
                            (FieldTarget::Entity { .. }, false) => "{field, select}",
                        };
                        return Err(anyhow!("render: '{entity}.{name}' needs {expected}"));
                    }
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
    many: bool,
    select: &Selection,
) -> Result<Json_> {
    let ctx = || format!("render_ref_field: failed to read '{field}'");
    let targets = related(graph, node, field, "HAS_VALUE").await.with_context(ctx)?;
    let mut out = Vec::new();
    for t in targets {
        out.push(render(graph, &t, target_entity, select).await.with_context(ctx)?);
    }
    Ok(shape_many(out, many))
}

async fn render_via_field(
    graph: &Graph,
    node: &Node,
    field: &str,
    many: bool,
    edge_select: &Selection,
    target_select: &Selection,
) -> Result<Json_> {
    let ctx = || format!("render_via_field: failed to read '{field}'");
    let edge_nodes = related(graph, node, field, "HAS_VALUE").await.with_context(ctx)?;
    let mut out = Vec::new();

    for edge_node in edge_nodes {
        let edge_entity = edge_node.label.clone();
        let edge_json = render(graph, &edge_node, &edge_entity, edge_select).await.with_context(ctx)?;

        let (edge_plugin, edge_version) = node_identity(graph, edge_node.id).await.with_context(ctx)?;
        let via = schema::via_target(&edge_plugin, &edge_entity, edge_version).with_context(ctx)?;

        let target_node = related_target(graph, &edge_node)
            .await
            .with_context(ctx)?
            .ok_or_else(|| anyhow!("render_via_field: '{edge_entity}' is not set up correctly in the schema"))?;

        let target_json = render(graph, &target_node, &via.name, target_select).await.with_context(ctx)?;

        out.push(json!({
            "edge": edge_json,
            "target": target_json,
        }));
    }

    Ok(shape_many(out, many))
}

/// Renders a field computed by walking its `derive(...)` path from `node`.
/// For an entity-targeted field every hop is a graph step and the nodes
/// reached are rendered like a `ref` field's targets. For a scalar- or
/// type-targeted field the last hop names the property (or type field) to
/// read on each node the earlier hops reached.
async fn render_derived_field(
    graph: &Graph,
    node: &Node,
    def: &schema::FieldDef,
    hops: &[String],
    item: &SelectionItem,
) -> Result<Json_> {
    let ctx = || format!("render_derived_field: failed to read '{}'", def.name);

    if hops.is_empty() {
        return Err(anyhow!("'{}' has an empty derive path", def.name).context(ctx()));
    }

    match &def.target {
        FieldTarget::Entity { name: target_entity, .. } => {
            let SelectionItem::Ref(r) = item else {
                return Err(anyhow!("'{}' needs {{field, select}}", def.name).context(ctx()));
            };
            let mut ids = vec![node.id];
            for hop in hops {
                ids = step(graph, &ids, hop).await.with_context(ctx)?;
                if ids.is_empty() {
                    break;
                }
            }
            let mut out = Vec::new();
            for id in ids {
                let n = fetch_node_by_id(graph, id).await.with_context(ctx)?;
                out.push(render(graph, &n, target_entity, &r.select).await.with_context(ctx)?);
            }
            Ok(shape_many(out, def.many))
        }

        FieldTarget::Type { .. } | FieldTarget::Scalar { .. } => {
            let SelectionItem::Leaf(_) = item else {
                return Err(anyhow!("'{}' needs a bare field name", def.name).context(ctx()));
            };
            let (init_hops, last) = hops.split_at(hops.len() - 1);
            let prop_name = last_property_name(&last[0]).with_context(ctx)?;

            let mut ids = vec![node.id];
            for hop in init_hops {
                ids = step(graph, &ids, hop).await.with_context(ctx)?;
                if ids.is_empty() {
                    break;
                }
            }

            let mut out = Vec::new();
            for id in ids {
                let n = fetch_node_by_id(graph, id).await.with_context(ctx)?;
                if matches!(def.target, FieldTarget::Scalar { .. }) {
                    if let Some(v) = n.properties.get(&prop_name) {
                        out.push(property_to_json(v.clone()));
                    }
                } else {
                    out.extend(type_field_values(graph, &n, &prop_name).await.with_context(ctx)?);
                }
            }
            Ok(shape_many(out, def.many))
        }
    }
}

/// One derive-path step for a batch of nodes: a forward hop follows
/// `HAS_VALUE {name: hop}`; an inverse hop (`^Entity.field`) follows it
/// backwards, keeping only `Entity` nodes, since unrelated entities may
/// have fields with the same name.
async fn step(graph: &Graph, ids: &[i64], hop: &str) -> Result<Vec<i64>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }

    let (cy, field, entity_filter): (&str, &str, Option<&str>) = if let Some(rest) = hop.strip_prefix('^') {
        let mut parts = rest.splitn(2, '.');
        let entity = parts.next().unwrap_or_default();
        let field = parts.next().ok_or_else(|| anyhow!("step: malformed inverse derive hop '{hop}'"))?;
        (
            "MATCH (m)-[:HAS_VALUE {name:$field}]->(n) WHERE id(n) IN $ids AND $entity IN labels(m) RETURN DISTINCT m",
            field,
            Some(entity),
        )
    } else {
        ("MATCH (n)-[:HAS_VALUE {name:$field}]->(m) WHERE id(n) IN $ids RETURN DISTINCT m", hop, None)
    };

    let mut q = query!(cy.to_string())
        .param("field", PropertyValue::String(field.to_string()))
        .param("ids", PropertyValue::IntegerArray(ids.to_vec()));
    if let Some(e) = entity_filter {
        q = q.param("entity", PropertyValue::String(e.to_string()));
    }

    let result = execute(graph, &q).await.map_err(|e| anyhow!(e)).context("[step]")?;
    Ok(result.nodes_for("m").into_iter().map(|n| n.id).collect())
}

/// The field name a derive path's last hop names when it is read as a
/// property. An inverse hop always lands on an entity, so one here means
/// the stored path is wrong.
fn last_property_name(hop: &str) -> Result<String> {
    if hop.starts_with('^') {
        return Err(anyhow!(
            "last_property_name: a derived path can't end on a scalar or type by way of an inverse hop ('{hop}')"
        ));
    }
    Ok(hop.to_string())
}

async fn fetch_node_by_id(graph: &Graph, id: i64) -> Result<Node> {
    let cy = "MATCH (n) WHERE id(n)=$id RETURN n";
    let q = query!(cy.to_string()).param("id", PropertyValue::Integer(id));
    let result = execute(graph, &q).await.map_err(|e| anyhow!(e)).context("[fetch_node_by_id]")?;
    result
        .nodes_for("n")
        .into_iter()
        .next()
        .ok_or_else(|| anyhow!("fetch_node_by_id: nothing found for _ref {id}"))
}

fn shape_many(mut out: Vec<Json_>, many: bool) -> Json_ {
    if many {
        Json_::Array(out)
    } else {
        out.drain(..).next().unwrap_or(Json_::Null)
    }
}

/// The raw values of a `type`-valued field: a tag property (a variant with
/// no payload) or `:HAS_VALUE`-linked `:Value` nodes (variants with one).
async fn type_field_values(graph: &Graph, node: &Node, field: &str) -> Result<Vec<Json_>> {
    if let Some(tag) = node.properties.get(field) {
        return Ok(vec![property_to_json(tag.clone())]);
    }

    let values = related(graph, node, field, "HAS_VALUE")
        .await
        .with_context(|| format!("type_field_values: failed to read '{field}'"))?;

    let mut out = Vec::new();
    for v in values {
        let mut payload = serde_json::Map::new();
        for (k, val) in &v.properties {
            if k == "plugin" || k == "scheme" {
                continue;
            }
            payload.insert(k.clone(), property_to_json(val.clone()));
        }
        out.push(json!({
            "_ref": v.id,
            "variant": v.label,
            "payload": payload,
        }));
    }
    Ok(out)
}

async fn related(graph: &Graph, node: &Node, field: &str, rel: &str) -> Result<Vec<Node>> {
    let cy = format!("MATCH (n)-[:{rel} {{name:$field}}]->(m) WHERE id(n)=$id RETURN m");
    let q = query!(cy)
        .param("id", PropertyValue::Integer(node.id))
        .param("field", PropertyValue::String(field.to_string()));
    let result = execute(graph, &q).await.map_err(|e| anyhow!(e))?;
    Ok(result.nodes_for("m"))
}

async fn related_target(graph: &Graph, edge_node: &Node) -> Result<Option<Node>> {
    let cy = "MATCH (e)-[:HAS_TARGET]->(t) WHERE id(e)=$id RETURN t";
    let q = query!(cy.to_string()).param("id", PropertyValue::Integer(edge_node.id));
    let result = execute(graph, &q).await.map_err(|e| anyhow!(e))?;
    Ok(result.nodes_for("t").into_iter().next())
}