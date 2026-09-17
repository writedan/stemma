/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Generic, schema-driven creation and editing of instance data.
//!
//! Instance encoding: a scalar field becomes a property on the owning node;
//! a `ref`/`inherit ref` field becomes a `:HAS_VALUE`/`:IS_A {name}` edge;
//! a `via Edge` field materializes the edge as its own node (written with
//! this same machinery) linked by `:HAS_VALUE {name}`, which in turn points
//! at its target via a plain `:HAS_TARGET` edge (mirroring the schema
//! graph's own `HAS_FIELD`/`HAS_TARGET` shape); a `type`-valued field is a
//! plain tag property for a unit variant, or a `:HAS_VALUE`-linked `:Value`
//! node for a payload variant.
//!
//! TODO(atomicity): each step below is its own `execute()` call rather than
//! one composed multi-clause `Query`, so a create/update that fails partway
//! can leave partial data behind. Revisit once we're sure how multi-clause
//! WRITE-then-WRITE / WRITE-then-READ sequencing lowers through the query
//! builder (scheme.rs's own generator needs an explicit `WITH *` bridge
//! between a MERGE and a following MATCH; the same is likely true here).

use crate::schema::{self, FieldDef, FieldTarget};
use anyhow::{anyhow, Result};
use neo4rs::Graph;
use query_builder::neo4j::{execute};
use query_builder::runtime::RowValue;
use query_builder::pattern::PropertyValue;
use query_builder::query;
use serde_json::{json, Map, Value as Json};
use std::future::Future;
use std::pin::Pin;

// =====================================================================
// Create
// =====================================================================

/// Creates a new instance of `entity`, per `payload`. Returns the created
/// node's transient id (an ephemeral handle — see `identity.rs` — not a
/// stable address; the caller should have the client re-fetch by
/// `Identifier` if `entity` carries one).
pub async fn create_instance(graph: &Graph, entity: &str, payload: &Json) -> Result<i64> {
    if !schema::entity_exists(graph, entity).await? {
        return Err(anyhow!("unknown entity `{entity}`"));
    }
    let fields = schema::entity_fields(graph, entity).await?;
    create_from_fields(graph, entity, "SchemeEntity", &fields, payload).await
}

async fn create_value_node(
    graph: &Graph,
    variant: &str,
    fields: &[FieldDef],
    payload: &Json,
) -> Result<i64> {
    create_from_fields(graph, variant, "SchemeType", fields, payload).await
}

async fn create_from_fields(
    graph: &Graph,
    label: &str,
    scheme_kind: &str,
    fields: &[FieldDef],
    payload: &Json,
) -> Result<i64> {
    let empty = Map::new();
    let obj = payload.as_object().unwrap_or(&empty);

    let (props_clause, props_params) = scalar_props_clause(fields, obj)?;
    let node_id = create_node(graph, label, scheme_kind, label, &props_clause, props_params).await?;

    for f in fields {
        if matches!(f.target, FieldTarget::Scalar(_)) {
            continue;
        }
        let Some(value) = obj.get(&f.name) else {
            if !f.optional {
                return Err(anyhow!("`{label}.{}` is required", f.name));
            }
            continue;
        };

        match &f.target {
            FieldTarget::Entity(edge_or_target) if f.via => {
                link_via(graph, node_id, &f.name, edge_or_target, f.many, value).await?;
            }
            FieldTarget::Entity(target_entity) => {
                let rel = if f.inherit { "IS_A" } else { "HAS_VALUE" };
                link_ref(graph, node_id, &f.name, target_entity, f.many, rel, value).await?;
            }
            FieldTarget::Type(type_name) => {
                link_type_value(graph, node_id, &f.name, type_name, f.many, value).await?;
            }
            FieldTarget::Scalar(_) => unreachable!(),
        }
    }

    maybe_fire_relationship_trigger(graph, label, node_id, obj).await?;

    Ok(node_id)
}

/// Builds the literal `{name1:$p0, name2:$p1, ...}` property-map clause for
/// an entity/variant's scalar fields, plus the parameters to bind. Field
/// names come from the live schema, not raw client input, so splicing them
/// into the query text is safe.
fn scalar_props_clause(
    fields: &[FieldDef],
    payload: &Map<String, Json>,
) -> Result<(String, Vec<(String, PropertyValue)>)> {
    let mut parts = Vec::new();
    let mut params = Vec::new();
    let mut i = 0usize;
    for f in fields.iter() {
        let format = match &f.target {
            FieldTarget::Scalar(format) => format,
            _ => continue,
        };
        match payload.get(&f.name) {
            Some(v) => {
                let value = if format == "date" {
                    PropertyValue::String(schema::validate_date(v)?)
                } else {
                    json_to_property(v)?
                };
                let pname = format!("p{i}");
                i += 1;
                parts.push(format!("{}:${}", f.name, pname));
                params.push((pname, value));
            }
            None if !f.optional => return Err(anyhow!("`{}` is required", f.name)),
            None => {}
        }
    }
    Ok((format!("{{{}}}", parts.join(", ")), params))
}

async fn create_node(
    graph: &Graph,
    label: &str,
    scheme_kind: &str,
    scheme_name: &str,
    props_clause: &str,
    props_params: Vec<(String, PropertyValue)>,
) -> Result<i64> {
    let cy = format!(
        "CREATE (n:{label} {props_clause}) \
         WITH n \
         MATCH (s:{scheme_kind} {{name:$schemeName, scheme:1}}) \
         MERGE (n)-[:CONFORMS_TO]->(s) \
         RETURN n"
    );
    let mut q = query!(cy).param("schemeName", PropertyValue::String(scheme_name.to_string()));
    for (k, v) in props_params {
        q = q.param(&k, v);
    }
    let result = execute(graph, &q).await.map_err(|e| anyhow!(e))?;
    result
        .nodes_for("n")
        .into_iter()
        .next()
        .map(|n| n.id)
        .ok_or_else(|| anyhow!("failed to create `{label}`"))
}

/// A `ref`/`inherit ref` field: link one or many targets, creating inline
/// where requested.
fn link_ref<'a>(
    graph: &'a Graph,
    owner_id: i64,
    field: &'a str,
    target_entity: &'a str,
    many: bool,
    rel: &'a str,
    value: &'a Json,
) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>> {
    Box::pin(async move {
        let items = as_items(field, many, value)?;
        for item in items {
            let target_id = resolve_or_create(graph, target_entity, item).await?;
            relate(graph, rel, owner_id, target_id, Some(field)).await?;
        }
        Ok(())
    })
}

/// A `via Edge` field: materializes the edge as its own instance (so its own
/// fields — themselves possibly refs — reuse this same machinery), links
/// `owner -[:HAS_VALUE {name}]-> edge`, then `edge -[:HAS_TARGET]-> target`.
fn link_via<'a>(
    graph: &'a Graph,
    owner_id: i64,
    field: &'a str,
    edge_entity: &'a str,
    many: bool,
    value: &'a Json,
) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>> {
    Box::pin(async move {
        let target_entity = schema::via_target(graph, edge_entity).await?;
        let items = as_items(field, many, value)?;
        for item in items {
            let edge_body = item.get("edge").cloned().unwrap_or_else(|| json!({}));
            let target_body = item
                .get("target")
                .ok_or_else(|| anyhow!("`{field}` needs a `target`"))?;

            let edge_id = create_instance(graph, edge_entity, &edge_body).await?;
            let target_id = resolve_or_create(graph, &target_entity, target_body).await?;

            relate(graph, "HAS_VALUE", owner_id, edge_id, Some(field)).await?;
            relate(graph, "HAS_TARGET", edge_id, target_id, None).await?;
            fire_via_trigger(graph, edge_entity, owner_id, edge_id, target_id, &edge_body).await?;
        }
        Ok(())
    })
}

/// A `type`-valued field: a bare string selects a unit variant (a plain tag
/// property); an object `{"variant": "...", "payload": {...}}` creates a
/// `:Value` node for a payload variant.
fn link_type_value<'a>(
    graph: &'a Graph,
    owner_id: i64,
    field: &'a str,
    type_name: &'a str,
    many: bool,
    value: &'a Json,
) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>> {
    Box::pin(async move {
        let items = as_items(field, many, value)?;
        for item in items {
            let (variant, payload) = parse_type_value(field, item)?;
            match schema::variant_fields(graph, &variant).await? {
                None => set_tag_property(graph, owner_id, field, &variant, many).await?,
                Some(variant_fields) => {
                    let payload = payload.cloned().unwrap_or_else(|| json!({}));
                    let value_id = create_value_node(graph, &variant, &variant_fields, &payload).await?;
                    relate(graph, "HAS_VALUE", owner_id, value_id, Some(field)).await?;
                }
            }
        }
        Ok(())
    })
}

fn parse_type_value<'a>(field: &str, item: &'a Json) -> Result<(String, Option<&'a Json>)> {
    match item {
        Json::String(s) => Ok((s.clone(), None)),
        Json::Object(o) => Ok((
            o.get("variant")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("`{field}` needs a `variant`"))?
                .to_string(),
            o.get("payload"),
        )),
        _ => Err(anyhow!("`{field}` must be a string or an object")),
    }
}

/// A ref field's value is either `{"identifier": "..."}` (link an existing,
/// identifiable instance) or `{"create": {...}}` (create one inline —
/// required for non-identifiable targets, which have no other way in).
fn resolve_or_create<'a>(
    graph: &'a Graph,
    entity: &'a str,
    value: &'a Json,
) -> Pin<Box<dyn Future<Output = Result<i64>> + Send + 'a>> {
    Box::pin(async move {
        if let Some(identifier) = value.get("identifier").and_then(|v| v.as_str()) {
            Ok(schema::resolve(graph, entity, identifier).await?.id)
        } else if let Some(body) = value.get("create") {
            create_instance(graph, entity, body).await
        } else {
            Err(anyhow!(
                "expected `{{\"identifier\": ...}}` or `{{\"create\": ...}}` for `{entity}`"
            ))
        }
    })
}

fn as_items<'a>(field: &str, many: bool, value: &'a Json) -> Result<Vec<&'a Json>> {
    if many {
        Ok(value
            .as_array()
            .ok_or_else(|| anyhow!("`{field}` expects an array"))?
            .iter()
            .collect())
    } else {
        Ok(vec![value])
    }
}

async fn relate(graph: &Graph, rel: &str, from_id: i64, to_id: i64, name: Option<&str>) -> Result<()> {
    let cy = if name.is_some() {
        format!("MATCH (a),(b) WHERE id(a)=$from AND id(b)=$to MERGE (a)-[:{rel} {{name:$name}}]->(b)")
    } else {
        format!("MATCH (a),(b) WHERE id(a)=$from AND id(b)=$to MERGE (a)-[:{rel}]->(b)")
    };
    let mut q = query!(cy)
        .param("from", PropertyValue::Integer(from_id))
        .param("to", PropertyValue::Integer(to_id));
    if let Some(name) = name {
        q = q.param("name", PropertyValue::String(name.to_string()));
    }
    execute(graph, &q).await.map_err(|e| anyhow!(e))?;
    Ok(())
}

async fn unrelate(graph: &Graph, rel: &str, from_id: i64, to_id: i64, name: &str) -> Result<()> {
    let cy = format!(
        "MATCH (a)-[r:{rel} {{name:$name}}]->(b) WHERE id(a)=$from AND id(b)=$to DELETE r"
    );
    let q = query!(cy)
        .param("from", PropertyValue::Integer(from_id))
        .param("to", PropertyValue::Integer(to_id))
        .param("name", PropertyValue::String(name.to_string()));
    execute(graph, &q).await.map_err(|e| anyhow!(e))?;
    Ok(())
}

/// Sets (or, for many-valued fields, appends to) a unit-variant tag
/// property. `field` is schema-validated, so it's safe to splice into the
/// query text; only the tag value itself is a parameter.
async fn set_tag_property(graph: &Graph, owner_id: i64, field: &str, variant: &str, many: bool) -> Result<()> {
    if many {
        let mut tags = get_tag_list(graph, owner_id, field).await?;
        tags.push(variant.to_string());
        let cy = format!("MATCH (n) WHERE id(n)=$id SET n.{field} = $tags");
        let q = query!(cy)
            .param("id", PropertyValue::Integer(owner_id))
            .param("tags", PropertyValue::StringArray(tags));
        execute(graph, &q).await.map_err(|e| anyhow!(e))?;
    } else {
        let cy = format!("MATCH (n) WHERE id(n)=$id SET n.{field} = $variant");
        let q = query!(cy)
            .param("id", PropertyValue::Integer(owner_id))
            .param("variant", PropertyValue::String(variant.to_string()));
        execute(graph, &q).await.map_err(|e| anyhow!(e))?;
    }
    Ok(())
}

async fn get_tag_list(graph: &Graph, owner_id: i64, field: &str) -> Result<Vec<String>> {
    let cy = format!("MATCH (n) WHERE id(n)=$id RETURN n.{field} AS tags");
    let q = query!(cy).param("id", PropertyValue::Integer(owner_id));
    let result = execute(graph, &q).await.map_err(|e| anyhow!(e))?;
    Ok(result
        .rows
        .into_iter()
        .next()
        .and_then(|r| match r.columns.get("tags") {
            Some(RowValue::Scalar(PropertyValue::StringArray(a))) => Some(a.clone()),
            _ => None,
        })
        .unwrap_or_default())
}

fn json_to_property(v: &Json) -> Result<PropertyValue> {
    Ok(match v {
        Json::String(s) => PropertyValue::String(s.clone()),
        Json::Number(n) if n.is_i64() => PropertyValue::Integer(n.as_i64().unwrap()),
        Json::Number(n) => PropertyValue::Float(n.as_f64().ok_or_else(|| anyhow!("invalid number"))?),
        Json::Bool(b) => PropertyValue::Boolean(*b),
        Json::Null => PropertyValue::Null,
        Json::Array(a) => {
            if a.iter().all(|x| x.is_string()) {
                PropertyValue::StringArray(a.iter().map(|x| x.as_str().unwrap().to_string()).collect())
            } else if a.iter().all(|x| x.is_i64()) {
                PropertyValue::IntegerArray(a.iter().map(|x| x.as_i64().unwrap()).collect())
            } else if a.iter().all(|x| x.is_number()) {
                PropertyValue::FloatArray(a.iter().map(|x| x.as_f64().unwrap()).collect())
            } else if a.iter().all(|x| x.is_boolean()) {
                PropertyValue::BooleanArray(a.iter().map(|x| x.as_bool().unwrap()).collect())
            } else {
                return Err(anyhow!("array scalar properties must be homogeneous"));
            }
        }
        Json::Object(_) => return Err(anyhow!("expected a scalar value, got an object")),
    })
}

// =====================================================================
// Triggers — denormalized native edges for direct graph traversal
// =====================================================================

/// `Relationship` -> `:X_RELATIONSHIP {type, relationship}` between its
/// `person1`/`person2`, fired right after a `Relationship` instance (and
/// its ordinary `person1`/`person2` `HAS_VALUE` edges) are created.
async fn maybe_fire_relationship_trigger(
    graph: &Graph,
    entity: &str,
    node_id: i64,
    payload: &Map<String, Json>,
) -> Result<()> {
    if entity != "Relationship" {
        return Ok(());
    }
    let variant = payload
        .get("type")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("`Relationship.type` is required for the X_RELATIONSHIP trigger"))?;

    let person1_id = related_one_id(graph, node_id, "person1", "HAS_VALUE").await?;
    let person2_id = related_one_id(graph, node_id, "person2", "HAS_VALUE").await?;

    let cy = "MATCH (p1),(p2) WHERE id(p1)=$p1 AND id(p2)=$p2 \
              MERGE (p1)-[:X_RELATIONSHIP {type:$variant, relationship:$rel}]->(p2)";
    let q = query!(cy.to_string())
        .param("p1", PropertyValue::Integer(person1_id))
        .param("p2", PropertyValue::Integer(person2_id))
        .param("variant", PropertyValue::String(variant.to_string()))
        .param("rel", PropertyValue::Integer(node_id));
    execute(graph, &q).await.map_err(|e| anyhow!(e))?;
    Ok(())
}

/// `EventRole` -> `:X_PARTICIPANT_IN {role, eventRole}` (person -> event),
/// `GroupRole` -> `:X_MEMBER_OF {role, groupRole}` (person -> group),
/// `Jurisdiction` -> `:X_JURISDICTION_OF {type, jurisdiction}` (place ->
/// place). Fired right after a via-field's edge instance and its
/// `HAS_TARGET` are created. Any edge entity not listed here fires nothing.
async fn fire_via_trigger(
    graph: &Graph,
    edge_entity: &str,
    owner_id: i64,
    edge_id: i64,
    target_id: i64,
    edge_body: &Json,
) -> Result<()> {
    let (label, variant_prop, ref_prop) = match edge_entity {
        "EventRole" => ("X_PARTICIPANT_IN", "role", "eventRole"),
        "GroupRole" => ("X_MEMBER_OF", "role", "groupRole"),
        "Jurisdiction" => ("X_JURISDICTION_OF", "type", "jurisdiction"),
        _ => return Ok(()),
    };
    let variant = edge_body.get("type").and_then(|v| v.as_str()).unwrap_or("Other");
    let cy = format!(
        "MATCH (a),(b) WHERE id(a)=$owner AND id(b)=$target \
         MERGE (a)-[:{label} {{{variant_prop}:$variant, {ref_prop}:$edgeId}}]->(b)"
    );
    let q = query!(cy)
        .param("owner", PropertyValue::Integer(owner_id))
        .param("target", PropertyValue::Integer(target_id))
        .param("variant", PropertyValue::String(variant.to_string()))
        .param("edgeId", PropertyValue::Integer(edge_id));
    execute(graph, &q).await.map_err(|e| anyhow!(e))?;
    Ok(())
}

async fn related_one_id(graph: &Graph, owner_id: i64, field: &str, rel: &str) -> Result<i64> {
    let cy = format!("MATCH (n)-[:{rel} {{name:$field}}]->(m) WHERE id(n)=$id RETURN m");
    let q = query!(cy)
        .param("id", PropertyValue::Integer(owner_id))
        .param("field", PropertyValue::String(field.to_string()));
    let result = execute(graph, &q).await.map_err(|e| anyhow!(e))?;
    result
        .nodes_for("m")
        .into_iter()
        .next()
        .map(|n| n.id)
        .ok_or_else(|| anyhow!("`{field}` not linked"))
}

// =====================================================================
// Update
// =====================================================================

#[derive(Debug, serde::Deserialize)]
pub struct FieldPatch {
    #[serde(default)]
    pub add: Vec<Json>,
    /// An identifier (string) for identifiable targets, or a `_ref`
    /// (integer) for non-identifiable ones.
    #[serde(default)]
    pub remove: Vec<Json>,
    /// Objects carrying a `_ref` plus the fields to change. Scalar fields
    /// only for now — see `update_scalars`.
    #[serde(default)]
    pub update: Vec<Json>,
}

/// Applies a `FieldPatch` to one field of an already-resolved owner node.
pub async fn apply_patch(graph: &Graph, owner_id: i64, def: &FieldDef, patch: &FieldPatch) -> Result<()> {
    match &def.target {
        FieldTarget::Scalar(_) => Err(anyhow!(
            "scalar fields aren't PATCHed piecewise yet — re-POST the owning object"
        )),

        FieldTarget::Entity(edge_entity) if def.via => {
            for item in &patch.add {
                link_via(graph, owner_id, &def.name, edge_entity, true, item).await?;
            }
            for r in &patch.remove {
                let edge_id = r
                    .as_i64()
                    .ok_or_else(|| anyhow!("`remove` on a via field expects a `_ref`"))?;
                unrelate(graph, "HAS_VALUE", owner_id, edge_id, &def.name).await?;
                detach_owned(graph, edge_id).await?;
            }
            if !patch.update.is_empty() {
                return Err(anyhow!(
                    "`update` isn't supported on via fields yet — remove and re-add instead"
                ));
            }
            Ok(())
        }

        FieldTarget::Entity(target_entity) => {
            let rel = if def.inherit { "IS_A" } else { "HAS_VALUE" };
            for item in &patch.add {
                link_ref(graph, owner_id, &def.name, target_entity, true, rel, item).await?;
            }
            for r in &patch.remove {
                if let Some(identifier) = r.as_str() {
                    let target = schema::resolve(graph, target_entity, identifier).await?;
                    unrelate(graph, rel, owner_id, target.id, &def.name).await?;
                } else if let Some(target_id) = r.as_i64() {
                    unrelate(graph, rel, owner_id, target_id, &def.name).await?;
                    detach_owned(graph, target_id).await?;
                } else {
                    return Err(anyhow!("`remove` expects an `identifier` string or a `_ref` integer"));
                }
            }
            for u in &patch.update {
                let ref_id = u
                    .get("_ref")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| anyhow!("`update` entries need a `_ref`"))?;
                update_scalars(graph, target_entity, ref_id, u, "SchemeEntity").await?;
            }
            Ok(())
        }

        FieldTarget::Type(type_name) => {
            for item in &patch.add {
                link_type_value(graph, owner_id, &def.name, type_name, true, item).await?;
            }
            for r in &patch.remove {
                let value_id = r
                    .as_i64()
                    .ok_or_else(|| anyhow!("`remove` on a type field expects a `_ref`"))?;
                unrelate(graph, "HAS_VALUE", owner_id, value_id, &def.name).await?;
                detach_owned(graph, value_id).await?;
            }
            for u in &patch.update {
                let ref_id = u
                    .get("_ref")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| anyhow!("`update` entries need a `_ref`"))?;
                let variant = labels_of(graph, ref_id).await?;
                update_scalars(graph, &variant, ref_id, u, "SchemeType").await?;
            }
            Ok(())
        }
    }
}

/// Scalar-only in-place update. Non-scalar keys in `patch` are rejected
/// rather than guessed at — full nested-field patching (edit one `NamePart`
/// inside one `NameForm` inside one `Name`, say) isn't built yet; remove and
/// re-add the nested object instead.
async fn update_scalars(
    graph: &Graph,
    type_name: &str,
    node_id: i64,
    patch: &Json,
    scheme_kind: &str,
) -> Result<()> {
    let fields = if scheme_kind == "SchemeEntity" {
        schema::entity_fields(graph, type_name).await?
    } else {
        schema::variant_fields(graph, type_name).await?.unwrap_or_default()
    };
    let empty = Map::new();
    let obj = patch.as_object().unwrap_or(&empty);

    for (key, value) in obj {
        if key == "_ref" {
            continue;
        }
        let def = fields
            .iter()
            .find(|f| f.name == *key)
            .ok_or_else(|| anyhow!("`{type_name}` has no field `{key}`"))?;
        match &def.target {
            FieldTarget::Scalar(format) => {
                let prop = if format == "date" {
                    PropertyValue::String(schema::validate_date(value)?)
                } else {
                    json_to_property(value)?
                };
                let cy = format!("MATCH (n) WHERE id(n)=$id SET n.{key} = $value");
                let q = query!(cy)
                    .param("id", PropertyValue::Integer(node_id))
                    .param("value", prop);
                execute(graph, &q).await.map_err(|e| anyhow!(e))?;
            }
            _ => {
                return Err(anyhow!(
                    "`{type_name}.{key}` isn't a scalar field — nested-field updates aren't \
                     supported yet; remove and re-add instead"
                ))
            }
        }
    }
    Ok(())
}

async fn labels_of(graph: &Graph, node_id: i64) -> Result<String> {
    let cy = "MATCH (n) WHERE id(n)=$id RETURN labels(n) AS labels";
    let q = query!(cy.to_string()).param("id", PropertyValue::Integer(node_id));
    let result = execute(graph, &q).await.map_err(|e| anyhow!(e))?;
    result
        .rows
        .into_iter()
        .next()
        .and_then(|r| match r.columns.get("labels") {
            Some(RowValue::Scalar(PropertyValue::StringArray(a))) => a.first().cloned(),
            _ => None,
        })
        .ok_or_else(|| anyhow!("no node with _ref {node_id}"))
}

/// Recursively tears down a non-identifiable owned subtree: follows
/// `HAS_VALUE`/`IS_A`/`HAS_TARGET` out of `node_id`, recurses into any child
/// that itself carries no `identifiers`, then detaches and deletes
/// `node_id`. Never descends into (or deletes) anything identifiable — the
/// edge to it is dropped by the caller, the identifiable node itself is
/// left alone.
fn detach_owned(graph: &Graph, node_id: i64) -> Pin<Box<dyn Future<Output = Result<()>> + Send + '_>> {
    Box::pin(async move {
        let cy = "MATCH (n)-[:HAS_VALUE|IS_A|HAS_TARGET]->(m) WHERE id(n)=$id RETURN m";
        let q = query!(cy.to_string()).param("id", PropertyValue::Integer(node_id));
        let result = execute(graph, &q).await.map_err(|e| anyhow!(e))?;
        for child in result.nodes_for("m") {
            if !has_identifier(graph, child.id).await? {
                detach_owned(graph, child.id).await?;
            }
        }
        let del = query!("MATCH (n) WHERE id(n)=$id DETACH DELETE n".to_string())
            .param("id", PropertyValue::Integer(node_id));
        execute(graph, &del).await.map_err(|e| anyhow!(e))?;
        Ok(())
    })
}

async fn has_identifier(graph: &Graph, node_id: i64) -> Result<bool> {
    let cy = "MATCH (n)-[:HAS_VALUE {name:'identifiers'}]->(:Identifier) WHERE id(n)=$id RETURN n LIMIT 1";
    let q = query!(cy.to_string()).param("id", PropertyValue::Integer(node_id));
    let result = execute(graph, &q).await.map_err(|e| anyhow!(e))?;
    Ok(!result.nodes_for("n").is_empty())
}