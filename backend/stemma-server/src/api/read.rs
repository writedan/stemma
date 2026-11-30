use crate::api::{AppError, ApiResult, IntoApiResult};
use crate::schema::{self, FieldTarget, PluginId};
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
    let version = schema::current_version(&state.db, &plugin)
        .await
        .internal()?;

    if !schema::entity_exists(&state.db, &plugin, &entity, version)
        .await
        .internal()?
    {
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

/// Renders `selection` against `node` (an instance of `entity`),
/// validating every requested field name (and shape) against the schema
/// identity — plugin *and* version — that the instance itself was
/// created under.
///
/// Note this deliberately ignores any `plugin`/`version` carried on a
/// `FieldTarget` (the identity a *field* pins its target to): reading an
/// existing object always uses the object's own recorded `(plugin,
/// scheme)`, at every level of recursion, never what some ancestor's
/// current field definition happens to expect. A field-pinned identity
/// only matters when *creating* or *validating an update against* a
/// value — see objects.rs. Because of this, `render` and everything it
/// calls take no `plugin` parameter at all: each node's own identity is
/// re-derived from the node itself, on every recursive call.
///
/// A field marked `derived` is dispatched to `render_derived_field`
/// instead of the ordinary per-shape handling below: it isn't stored under
/// its own name at all (no `HAS_VALUE` edge, no property), so there is
/// nothing for the ordinary logic to find. Everything else about it — the
/// selection shape it expects, how its final value is shaped by `many` —
/// is identical to an ordinary field of the same declared target, which is
/// exactly what `render_derived_field` falls back on once it reaches the
/// end of the field's `derive(...)` path.
fn render<'a>(
    graph: &'a Graph,
    node: &'a Node,
    entity: &'a str,
    selection: &'a Selection,
) -> Pin<Box<dyn Future<Output = Result<Json_>> + Send + 'a>> {
    Box::pin(async move {
        let (plugin, version) = node_scheme_and_plugin(graph, node.id)
            .await
            .with_context(|| format!("render: failed to determine the schema identity of '{entity}'"))?;

        let fields = schema::entity_fields(graph, &plugin, entity, version)
            .await
            .with_context(|| {
                format!(
                    "render: failed to read the fields of '{entity}' (plugin '{plugin}', v{version})"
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

                    (FieldTarget::Type { name: type_name, .. }, SelectionItem::Leaf(_)) => {
                        render_type_field(graph, node, name, type_name, def.many)
                            .await
                            .with_context(|| format!("render: failed to read '{name}'"))?
                    }

                    (FieldTarget::Entity { name: target_entity, .. }, SelectionItem::Ref(r)) if !def.via => {
                        render_ref_field(
                            graph,
                            node,
                            name,
                            target_entity,
                            "HAS_VALUE",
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
                            (FieldTarget::Scalar { .. }, _) | (FieldTarget::Type { .. }, _) => {
                                "a bare field name"
                            }
                            (FieldTarget::Entity { .. }, true) => "{field, select, edge}",
                            (FieldTarget::Entity { .. }, false) => "{field, select}",
                        };

                        return Err(anyhow!(
                            "render: '{entity}.{name}' needs {expected}"
                        ));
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

    Ok(shape_many(out, many))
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

        // The via target belongs to the same plugin/schema version as
        // the edge instance itself. Do not use the owner's, or any other
        // ambient, identity here.
        let (edge_plugin, edge_version) = node_scheme_and_plugin(graph, edge_node.id)
            .await
            .with_context(ctx)?;

        let via = schema::via_target(
            graph,
            &edge_plugin,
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

    Ok(shape_many(out, many))
}

/// Renders a field whose value is computed by walking its `derive(...)`
/// path (`hops`, the same flat, human-legible strings `scheme!` records on
/// the field — a forward hop is a bare camelCase field name, an inverse
/// hop is `^Entity.fieldName`) rather than found under its own name.
///
/// The walk always starts at `node` itself. For an entity-targeted
/// derived field, every hop is a genuine graph step (`step`), fanning out
/// across however many nodes each one reaches, and the nodes reached after
/// the *last* hop are rendered exactly as an ordinary `ref` field's targets
/// would be. For a scalar- or type-targeted derived field, only the hops
/// *before* the last are graph steps — the last hop names a property (a
/// scalar value, a unit-variant tag) or a `:HAS_VALUE`-linked `:Value` node
/// living on/from the node the walk had already reached, exactly as
/// `render`'s own ordinary scalar/type handling already reads it; only the
/// starting point differs (every node the walk reached, not just `node`
/// itself).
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
            let last_hop = &last[0];
            let prop_name = last_property_name(last_hop).with_context(ctx)?;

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
                match &def.target {
                    FieldTarget::Scalar { .. } => {
                        if let Some(v) = n.properties.get(&prop_name) {
                            out.push(property_to_json(v.clone()));
                        }
                    }
                    FieldTarget::Type { .. } => {
                        out.extend(type_field_values(graph, &n, &prop_name).await.with_context(ctx)?);
                    }
                    FieldTarget::Entity { .. } => unreachable!("handled by the outer match arm"),
                }
            }
            Ok(shape_many(out, def.many))
        }
    }
}

/// Takes one step of a derive path for a whole batch of current node ids
/// at once, forward or inverse, and returns the (deduplicated) ids
/// reached. A forward hop (`hop` is a bare camelCase field name) walks
/// `(current)-[:HAS_VALUE {name: hop}]->(next)`. An inverse hop
/// (`^Entity.field`) walks the same edge backwards, additionally filtering
/// the candidate by `Entity`'s label — necessary because, unlike a forward
/// hop (which is always anchored at a specific, already-known node so
/// there's no ambiguity about which field it means), an inverse hop
/// searches for *any* node with a same-named field, and two unrelated
/// entities could happen to give a field the very same camelCase name.
async fn step(graph: &Graph, ids: &[i64], hop: &str) -> Result<Vec<i64>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }

    let (cy, field, entity_filter): (&str, &str, Option<&str>) = if let Some(rest) = hop.strip_prefix('^') {
        let mut parts = rest.splitn(2, '.');
        let entity = parts.next().unwrap_or_default();
        let field = parts
            .next()
            .ok_or_else(|| anyhow!("step: malformed inverse derive hop '{hop}'"))?;
        (
            "MATCH (m)-[:HAS_VALUE {name:$field}]->(n) WHERE id(n) IN $ids AND $entity IN labels(m) RETURN DISTINCT m",
            field,
            Some(entity),
        )
    } else {
        (
            "MATCH (n)-[:HAS_VALUE {name:$field}]->(m) WHERE id(n) IN $ids RETURN DISTINCT m",
            hop,
            None,
        )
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

/// The camelCase field name a derive path's *last* hop names, when that
/// hop is meant to be read as a property/tag rather than walked as a
/// graph edge (i.e. the field is scalar- or type-targeted). An inverse
/// hop can never be the reason a derived field lands on a scalar or type
/// — `scheme!`'s own hop resolution always lands an inverse hop back on
/// an entity — so a `^Entity.field` here indicates either a schema bug or
/// a corrupted `path` string; either way, this is refused rather than
/// silently reading the wrong thing.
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

/// The raw values of a `type`-valued field, unshaped by `many` — either a
/// single tag property (unit variant) or however many `:HAS_VALUE`-linked
/// `:Value` nodes there are (payload variant). Split out from
/// `render_type_field` so `render_derived_field` can collect values across
/// *several* nodes reached by a derive path's earlier hops and shape the
/// combined result once, rather than shaping (and thereby wrapping) each
/// node's own values individually.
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

/// A `type`-valued field: either a plain tag property (unit variant) or one
/// or more `:Value` nodes (payload variant).
async fn render_type_field(
    graph: &Graph,
    node: &Node,
    field: &str,
    _type_name: &str,
    many: bool,
) -> Result<Json_> {
    let out = type_field_values(graph, node, field).await?;
    Ok(shape_many(out, many))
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

/// Reads the schema identity — plugin and version — recorded on an
/// existing instance.
///
/// This is deliberately local to the read path for now. The important
/// invariant is that schema lookups for an existing instance use this
/// value, never `current_version()`.
async fn node_scheme_and_plugin(
    graph: &Graph,
    node_id: i64,
) -> Result<(PluginId, i64)> {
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
            anyhow!("node_scheme_and_plugin: nothing found for _ref {node_id}")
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