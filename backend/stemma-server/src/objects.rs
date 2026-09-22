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
//! Schema versioning: every instance node carries a `scheme` integer
//! property recording which published schema version it was created
//! under — there is no edge from an instance to the schema graph (an
//! earlier `CONFORMS_TO` edge to the shared `SchemeEntity`/`SchemeType`
//! node did this, but every instance of a given type funnelled through one
//! shared node — an unbounded-fan-in write bottleneck that nothing
//! actually traversed; the label already says *what* an instance is, so
//! the only thing worth persisting is *which version*). A brand-new
//! top-level instance is always created against `schema::current_version`.
//! A nested instance — anything created inline underneath it, whether a
//! fresh `Name`, a `via`-field edge, or an inline-created ref target — is
//! instead created against *the version its owning field is pinned to*
//! (`FieldTarget::Entity`/`Type`'s `version`, read off the schema graph's
//! own `HAS_FIELD` target). This matters because a field on an old,
//! already-published owner can point at an older target version than
//! whatever the schema's current version now is — e.g. `Person` v7's
//! `name` field may still point at `Name` v3, even though `Name` itself has
//! since moved on to v9. A create under that field must land its nested
//! `Name` on v3, not v9 or v7. Reading or editing an *existing* instance
//! looks its fields up under that instance's own `scheme` property
//! instead, so older instances stay readable even after later,
//! possibly-breaking schema edits.
//!
//! Error messages throughout this module are written assuming they may be
//! shown to the end user verbatim (surfaced as an API error, say). Each is
//! prefixed with the name of the function that raised it, for our own
//! debugging, followed by plain, schema-level language ("failed to create
//! 'Person'") rather than deeper internals (Cypher, node ids, graph labels
//! like `SchemeEntity`). Each fallible step is wrapped in just enough
//! context to say *what was being done* when it failed; wrapping is
//! deliberately not piled on at every layer, since a deep chain of
//! near-duplicate messages is harder to read than one clear one.
//!
//! Every name spliced into Cypher text (a label, a relationship type, a
//! property key) goes through `query_builder::quote_name` before it is
//! interpolated, even where the current caller always passes a fixed or
//! already-validated string — that way correctness for an unusual schema
//! name (one with a space, a reserved word, ...) doesn't depend on every
//! future call site preserving today's validation discipline. Values are
//! never spliced; they are always bound with `.param(...)`.
//!
//! TODO(atomicity): each step below is its own `execute()` call rather than
//! one composed multi-clause `Query`, so a create/update that fails partway
//! can leave partial data behind. Revisit once we're sure how multi-clause
//! WRITE-then-WRITE / WRITE-then-READ sequencing lowers through the query
//! builder (scheme.rs's own generator needs an explicit `WITH *` bridge
//! between a MERGE and a following MATCH; the same is likely true here).
//!
//! TODO(remove): deleting/unlinking values through `apply_patch` isn't
//! implemented yet — every `remove` is rejected outright, in every field
//! shape, rather than partially supported. `detach_owned` (the recursive
//! teardown a real `remove` will need for non-identifiable owned subtrees)
//! is kept below, unused for now, since `remove` is coming back later.

use crate::schema::{self, FieldDef, FieldTarget};
use anyhow::{anyhow, Result, Context};
use neo4rs::Graph;
use query_builder::neo4rs::execute;
use query_builder::{query, quote_name, values::{Node, PropertyValue, RowValue}};
use serde_json::{json, Map, Value as Json};
use std::future::Future;
use std::pin::Pin;
use uuid::Uuid;

// =====================================================================
// Create
// =====================================================================

/// Creates a new instance of `entity`, per `payload`, against the current
/// schema version. Returns the created node's transient id (an ephemeral
/// handle — see `identity.rs` — not a stable address; the caller should
/// have the client re-fetch by `Identifier` if `entity` carries one).
pub async fn create_instance(graph: &Graph, entity: &str, payload: &Json) -> Result<i64> {
    let ctx = || format!("create_instance: failed to create a new '{entity}'");
    let version = schema::current_version(graph).await.with_context(ctx)?;
    create_instance_at(graph, entity, payload, version).await.with_context(ctx)
}

/// Same as `create_instance`, but against an already-resolved schema
/// `version` rather than looking up the current one again. Used both for
/// the top-level create (which resolves `current_version` once) and for
/// every nested create underneath it, each of which resolves `version`
/// from its own owning field's pinned target version rather than
/// inheriting the version passed to its parent — see the module doc.
fn create_instance_at<'a>(
    graph: &'a Graph,
    entity: &'a str,
    payload: &'a Json,
    version: i64,
) -> Pin<Box<dyn Future<Output = Result<i64>> + Send + 'a>> {
    Box::pin(async move {
        let ctx = || format!("create_instance_at: failed to create a new '{entity}' (v{version})");
        if !schema::entity_exists(graph, entity, version).await.with_context(ctx)? {
            return Err(anyhow!("create_instance_at: '{entity}' is not a known entity type").context(ctx()));
        }
        let fields = schema::entity_fields(graph, entity, version).await.with_context(ctx)?;
        create_from_fields(graph, entity, "SchemeEntity", &fields, payload, version)
            .await
            .with_context(ctx)
    })
}

async fn create_value_node(
    graph: &Graph,
    variant: &str,
    fields: &[FieldDef],
    payload: &Json,
    version: i64,
) -> Result<i64> {
    let ctx = || format!("create_value_node: failed to create a value of type '{variant}' (v{version})");
    create_from_fields(graph, variant, "SchemeType", fields, payload, version).await.with_context(ctx)
}

async fn create_from_fields(
    graph: &Graph,
    label: &str,
    _scheme_kind: &str,
    fields: &[FieldDef],
    payload: &Json,
    version: i64,
) -> Result<i64> {
    let empty = Map::new();
    let obj = payload.as_object().unwrap_or(&empty);

    let (props_clause, props_params) = scalar_props_clause(fields, obj)?;
    let node_id = create_node(graph, label, version, &props_clause, props_params)
        .await
        .with_context(|| format!("create_from_fields: failed to create '{label}'"))?;

    for f in fields {
        if matches!(f.target, FieldTarget::Scalar(_)) {
            continue;
        }

        // `identifiers` fields (any Entity field targeting `Identifier`) are
        // never the client's to name: we mint a fresh Primary identifier
        // (a UUIDv4 `urn:uuid:` value) on every create, appended to whatever,
        // if anything, the client already provided for this field. The
        // minted identifier is created at the version *this field* pins
        // `Identifier` to, not at `label`'s own version.
        if let FieldTarget::Entity { name: target_entity, version: field_version } = &f.target {
            if !f.via && target_entity == "Identifier" {
                let ctx = || format!("create_from_fields: failed to set '{}' on '{label}'", f.name);
                let mut items: Vec<Json> = match obj.get(&f.name) {
                    Some(Json::Array(a)) => a.clone(),
                    Some(Json::Null) | None => Vec::new(),
                    Some(_) => {
                        return Err(anyhow!("create_from_fields: '{}' expects a list of values", f.name))
                            .with_context(ctx)
                    }
                };
                items.push(json!({
                    "create": {
                        "type": "Primary",
                        "value": format!("urn:uuid:{}", Uuid::new_v4())
                    }
                }));
                let rel = if f.inherit { "IS_A" } else { "HAS_VALUE" };
                let combined = Json::Array(items);
                link_ref(graph, node_id, &f.name, target_entity, true, rel, &combined, *field_version)
                    .await
                    .with_context(ctx)?;
                continue;
            }
        }

        let Some(value) = obj.get(&f.name) else {
            if !f.optional {
                return Err(anyhow!("create_from_fields: '{}' is required on '{label}'", f.name));
            }
            continue;
        };

        let ctx = || format!("create_from_fields: failed to set '{}' on '{label}'", f.name);
        match &f.target {
            FieldTarget::Entity { name: edge_entity, version: field_version } if f.via => {
                link_via(graph, node_id, &f.name, edge_entity, *field_version, f.many, value).await.with_context(ctx)?;
            }
            FieldTarget::Entity { name: target_entity, version: field_version } => {
                let rel = if f.inherit { "IS_A" } else { "HAS_VALUE" };
                link_ref(graph, node_id, &f.name, target_entity, f.many, rel, value, *field_version).await.with_context(ctx)?;
            }
            FieldTarget::Type { name: type_name, version: field_version } => {
                link_type_value(graph, node_id, &f.name, type_name, *field_version, f.many, value).await.with_context(ctx)?;
            }
            FieldTarget::Scalar(_) => unreachable!(),
        }
    }

    maybe_fire_relationship_trigger(graph, label, node_id, obj)
        .await
        .with_context(|| format!("create_from_fields: failed to finish creating '{label}'"))?;

    Ok(node_id)
}

/// Builds the literal `{name1:$p0, name2:$p1, ...}` property-map clause for
/// an entity/variant's scalar fields, plus the parameters to bind. Field
/// names come from the live schema; each is passed through `quote_name`
/// before being spliced into the map, so a name that doesn't lex as a bare
/// word (a space, a reserved word, ...) still produces valid Cypher rather
/// than silently mismatching or failing to parse.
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
                    PropertyValue::String(
                        schema::validate_date(v)
                            .with_context(|| format!("scalar_props_clause: '{}' is not a valid date", f.name))?,
                    )
                } else {
                    json_to_property(v)
                        .with_context(|| format!("scalar_props_clause: '{}' has an invalid value", f.name))?
                };
                let pname = format!("p{i}");
                i += 1;
                parts.push(format!("{}:${}", quote_name(&f.name), pname));
                params.push((pname, value));
            }
            None if !f.optional => return Err(anyhow!("scalar_props_clause: '{}' is required", f.name)),
            None => {}
        }
    }
    Ok((format!("{{{}}}", parts.join(", ")), params))
}

/// Creates the bare node for `label` with its scalar properties, plus a
/// `scheme` property recording which schema version it was created under.
/// There is deliberately no edge to the schema graph — see the module doc.
async fn create_node(
    graph: &Graph,
    label: &str,
    version: i64,
    props_clause: &str,
    props_params: Vec<(String, PropertyValue)>,
) -> Result<i64> {
    let cy = format!(
        "CREATE (n:{} {props_clause}) SET n.scheme = $scheme RETURN n",
        quote_name(label)
    );
    let mut q = query!(cy).param("scheme", PropertyValue::Integer(version));
    for (k, v) in props_params {
        q = q.param(&k, v);
    }
    let result = execute(graph, &q)
        .await
        .with_context(|| format!("create_node: failed to save '{label}'"))?;
    result
        .nodes_for("n")
        .into_iter()
        .next()
        .map(|n| n.id)
        .ok_or_else(|| anyhow!("create_node: '{label}' is not set up correctly in the schema"))
}

/// A `ref`/`inherit ref` field: link one or many targets, creating inline
/// where requested. `version` is the version this field's target is
/// pinned to — the version any inline-created target should be stamped
/// with, and the version an `identifier`-based lookup should NOT care
/// about (`resolve` matches by label + identifier value only).
#[allow(clippy::too_many_arguments)]
fn link_ref<'a>(
    graph: &'a Graph,
    owner_id: i64,
    field: &'a str,
    target_entity: &'a str,
    many: bool,
    rel: &'a str,
    value: &'a Json,
    version: i64,
) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>> {
    Box::pin(async move {
        let items = as_items(field, many, value)?;
        for item in items {
            let target_id = resolve_or_create(graph, target_entity, item, version)
                .await
                .with_context(|| format!("link_ref: failed to resolve '{field}'"))?;
            relate(graph, rel, owner_id, target_id, Some(field))
                .await
                .with_context(|| format!("link_ref: failed to link '{field}'"))?;
        }
        Ok(())
    })
}

/// A `via Edge` field: materializes the edge as its own instance (so its own
/// fields — themselves possibly refs — reuse this same machinery), links
/// `owner -[:HAS_VALUE {name}]-> edge`, then `edge -[:HAS_TARGET]-> target`.
/// `edge_version` is the version this field pins the edge entity to; the
/// edge instance is stamped with it. The via target's own pinned version
/// (read from `schema::via_target`, which may differ from `edge_version`)
/// is what any inline-created target is stamped with instead.
fn link_via<'a>(
    graph: &'a Graph,
    owner_id: i64,
    field: &'a str,
    edge_entity: &'a str,
    edge_version: i64,
    many: bool,
    value: &'a Json,
) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>> {
    Box::pin(async move {
        let ctx = || format!("link_via: failed to set '{field}'");
        let target = schema::via_target(graph, edge_entity, edge_version).await.with_context(ctx)?;
        let items = as_items(field, many, value)?;
        for item in items {
            let edge_body = item.get("edge").cloned().unwrap_or_else(|| json!({}));
            let target_body = item
                .get("target")
                .ok_or_else(|| anyhow!("link_via: '{field}' needs a 'target'"))?;

            let edge_id = create_instance_at(graph, edge_entity, &edge_body, edge_version).await.with_context(ctx)?;
            let target_id = resolve_or_create(graph, &target.name, target_body, target.version).await.with_context(ctx)?;

            relate(graph, "HAS_VALUE", owner_id, edge_id, Some(field)).await.with_context(ctx)?;
            relate(graph, "HAS_TARGET", edge_id, target_id, None).await.with_context(ctx)?;
            fire_via_trigger(graph, edge_entity, owner_id, edge_id, target_id, &edge_body)
                .await
                .with_context(ctx)?;
        }
        Ok(())
    })
}

/// A `type`-valued field: a bare string selects a unit variant (a plain tag
/// property); an object `{"variant": "...", "payload": {...}}` creates a
/// `:Value` node for a payload variant. `version` is the version this
/// field pins its `Type` group to — used both to validate the requested
/// variant exists there and to stamp any created `:Value` node.
fn link_type_value<'a>(
    graph: &'a Graph,
    owner_id: i64,
    field: &'a str,
    type_name: &'a str,
    version: i64,
    many: bool,
    value: &'a Json,
) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>> {
    let _ = type_name; // kept for signature/context symmetry with the field def
    Box::pin(async move {
        let items = as_items(field, many, value)?;
        for item in items {
            let (variant, payload) = parse_type_value(field, item)?;
            let ctx = || format!("link_type_value: failed to set '{field}' to '{variant}'");
            match schema::variant_fields(graph, &variant, version).await.with_context(ctx)? {
                None => set_tag_property(graph, owner_id, field, &variant, many).await.with_context(ctx)?,
                Some(variant_fields) => {
                    let payload = payload.cloned().unwrap_or_else(|| json!({}));
                    let value_id = create_value_node(graph, &variant, &variant_fields, &payload, version)
                        .await
                        .with_context(ctx)?;
                    relate(graph, "HAS_VALUE", owner_id, value_id, Some(field)).await.with_context(ctx)?;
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
                .ok_or_else(|| anyhow!("parse_type_value: '{field}' needs a 'variant'"))?
                .to_string(),
            o.get("payload"),
        )),
        _ => Err(anyhow!("parse_type_value: '{field}' must be a name, or an object with a 'variant'")),
    }
}

/// A ref field's value is either `{"identifier": "..."}` (link an existing,
/// identifiable instance), `{"create": {...}}` (create one inline), or —
/// for a non-identifiable target, where `identifier` was never a valid
/// form anyway — a bare object, treated as an implicit `create` body.
/// Any inline-created instance is stamped with `version` — the version
/// `entity` is pinned to by the field being resolved, not any ambient
/// "current" version.
fn resolve_or_create<'a>(
    graph: &'a Graph,
    entity: &'a str,
    value: &'a Json,
    version: i64,
) -> Pin<Box<dyn Future<Output = Result<i64>> + Send + 'a>> {
    Box::pin(async move {
        if let Some(identifier) = value.get("identifier").and_then(|v| v.as_str()) {
            Ok(schema::resolve(graph, entity, identifier)
                .await
                .with_context(|| format!("resolve_or_create: couldn't find '{entity}' '{identifier}'"))?
                .id)
        } else if let Some(body) = value.get("create") {
            create_instance_at(graph, entity, body, version)
                .await
                .with_context(|| format!("resolve_or_create: failed to create '{entity}'"))
        } else if !schema::is_identifiable(graph, entity, version)
            .await
            .with_context(|| format!("resolve_or_create: failed to check '{entity}'"))?
        {
            // Non-identifiable target: there's no valid 'identifier' form
            // for it, so treat the bare object as the create body directly.
            create_instance_at(graph, entity, value, version)
                .await
                .with_context(|| format!("resolve_or_create: failed to create '{entity}'"))
        } else {
            Err(anyhow!("resolve_or_create: '{entity}' needs either an 'identifier' or a 'create' payload"))
        }
    })
}

fn as_items<'a>(field: &str, many: bool, value: &'a Json) -> Result<Vec<&'a Json>> {
    if many {
        Ok(value
            .as_array()
            .ok_or_else(|| anyhow!("as_items: '{field}' expects a list of values"))?
            .iter()
            .collect())
    } else {
        Ok(vec![value])
    }
}

/// `rel` is always one of a small fixed set of relationship-type literals
/// chosen by this module's own callers (never client input), but is still
/// passed through `quote_name` — this function's signature takes a plain
/// `&str`, and correctness here shouldn't depend on every future caller
/// also only ever passing a bare-word constant.
async fn relate(graph: &Graph, rel: &str, from_id: i64, to_id: i64, name: Option<&str>) -> Result<()> {
    let cy = if name.is_some() {
        format!(
            "MATCH (a),(b) WHERE id(a)=$from AND id(b)=$to MERGE (a)-[:{} {{name:$name}}]->(b)",
            quote_name(rel)
        )
    } else {
        format!(
            "MATCH (a),(b) WHERE id(a)=$from AND id(b)=$to MERGE (a)-[:{}]->(b)",
            quote_name(rel)
        )
    };
    let mut q = query!(cy)
        .param("from", PropertyValue::Integer(from_id))
        .param("to", PropertyValue::Integer(to_id));
    if let Some(name) = name {
        q = q.param("name", PropertyValue::String(name.to_string()));
    }
    execute(graph, &q).await.context("[relate]")?;
    Ok(())
}

/// Currently unused: `remove` isn't wired up yet (see the module-level
/// `TODO(remove)`), but `unrelate` is what it will need, so it's kept here
/// rather than deleted.
#[allow(dead_code)]
async fn unrelate(graph: &Graph, rel: &str, from_id: i64, to_id: i64, name: &str) -> Result<()> {
    let cy = format!(
        "MATCH (a)-[r:{} {{name:$name}}]->(b) WHERE id(a)=$from AND id(b)=$to DELETE r",
        quote_name(rel)
    );
    let q = query!(cy)
        .param("from", PropertyValue::Integer(from_id))
        .param("to", PropertyValue::Integer(to_id))
        .param("name", PropertyValue::String(name.to_string()));
    execute(graph, &q).await.context("[unrelate]")?;
    Ok(())
}

/// Sets (or, for many-valued fields, appends to) a unit-variant tag
/// property. `field` is schema-derived, and is quoted before being
/// spliced (see the module doc); only the tag value itself is a parameter.
async fn set_tag_property(graph: &Graph, owner_id: i64, field: &str, variant: &str, many: bool) -> Result<()> {
    if many {
        let mut tags = get_tag_list(graph, owner_id, field).await?;
        tags.push(variant.to_string());
        let cy = format!("MATCH (n) WHERE id(n)=$id SET n.{} = $tags", quote_name(field));
        let q = query!(cy)
            .param("id", PropertyValue::Integer(owner_id))
            .param("tags", PropertyValue::StringArray(tags));
        execute(graph, &q).await.context("[set_tag_property]")?;
    } else {
        let cy = format!("MATCH (n) WHERE id(n)=$id SET n.{} = $variant", quote_name(field));
        let q = query!(cy)
            .param("id", PropertyValue::Integer(owner_id))
            .param("variant", PropertyValue::String(variant.to_string()));
        execute(graph, &q).await.context("[set_tag_property]")?;
    }
    Ok(())
}

async fn get_tag_list(graph: &Graph, owner_id: i64, field: &str) -> Result<Vec<String>> {
    let cy = format!("MATCH (n) WHERE id(n)=$id RETURN n.{} AS tags", quote_name(field));
    let q = query!(cy).param("id", PropertyValue::Integer(owner_id));
    let result = execute(graph, &q).await.context("[get_tag_list]")?;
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
        Json::Number(n) => PropertyValue::Float(
            n.as_f64().ok_or_else(|| anyhow!("invalid number").context("[json_to_property]"))?,
        ),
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
                return Err(anyhow!("json_to_property: a list's values must all be the same type"));
            }
        }
        Json::Object(_) => return Err(anyhow!("json_to_property: expected a single value, not an object")),
    })
}

fn property_to_json(v: PropertyValue) -> Json {
    match v {
        PropertyValue::String(s) => Json::String(s),
        PropertyValue::Integer(i) => json!(i),
        PropertyValue::Float(f) => json!(f),
        PropertyValue::Boolean(b) => Json::Bool(b),
        PropertyValue::StringArray(a) => json!(a),
        PropertyValue::IntegerArray(a) => json!(a),
        PropertyValue::FloatArray(a) => json!(a),
        PropertyValue::BooleanArray(a) => json!(a),
        PropertyValue::Null => Json::Null,
    }
}

// =====================================================================
// Triggers — denormalized native edges for direct graph traversal
// =====================================================================

/// `Relationship` -> `:X_RELATIONSHIP {type, relationship}` between its
/// `person1`/`person2`, fired right after a `Relationship` instance (and
/// its ordinary `person1`/`person2` `HAS_VALUE` edges) are created.
///
/// Note (unchanged from before this port): `relationship` stores the new
/// `Relationship` node's transient id as a property, so this edge can't be
/// safely walked back to it if that id is ever reused after a delete. This
/// is the same trigger-edge design question flagged earlier — not something
/// this port addresses.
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
        .ok_or_else(|| anyhow!("maybe_fire_relationship_trigger: 'type' is required on 'Relationship'"))?;

    let person1_id = related_one_id(graph, node_id, "person1", "HAS_VALUE")
        .await
        .context("maybe_fire_relationship_trigger: failed to look up person1 on the new relationship")?;
    let person2_id = related_one_id(graph, node_id, "person2", "HAS_VALUE")
        .await
        .context("maybe_fire_relationship_trigger: failed to look up person2 on the new relationship")?;

    let cy = "MATCH (p1),(p2) WHERE id(p1)=$p1 AND id(p2)=$p2 \
              MERGE (p1)-[:X_RELATIONSHIP {type:$variant, relationship:$rel}]->(p2)";
    let q = query!(cy.to_string())
        .param("p1", PropertyValue::Integer(person1_id))
        .param("p2", PropertyValue::Integer(person2_id))
        .param("variant", PropertyValue::String(variant.to_string()))
        .param("rel", PropertyValue::Integer(node_id));
    execute(graph, &q)
        .await
        .context("[maybe_fire_relationship_trigger]")
        .context("maybe_fire_relationship_trigger: failed to finish creating the relationship")?;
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
         MERGE (a)-[:{} {{{}:$variant, {}:$edgeId}}]->(b)",
        quote_name(label),
        quote_name(variant_prop),
        quote_name(ref_prop)
    );
    let q = query!(cy)
        .param("owner", PropertyValue::Integer(owner_id))
        .param("target", PropertyValue::Integer(target_id))
        .param("variant", PropertyValue::String(variant.to_string()))
        .param("edgeId", PropertyValue::Integer(edge_id));
    execute(graph, &q)
        .await
        .context("[fire_via_trigger]")
        .with_context(|| format!("fire_via_trigger: failed to finish creating '{edge_entity}'"))?;
    Ok(())
}

async fn related_one_id(graph: &Graph, owner_id: i64, field: &str, rel: &str) -> Result<i64> {
    let cy = format!(
        "MATCH (n)-[:{} {{name:$field}}]->(m) WHERE id(n)=$id RETURN m",
        quote_name(rel)
    );
    let q = query!(cy)
        .param("id", PropertyValue::Integer(owner_id))
        .param("field", PropertyValue::String(field.to_string()));
    let result = execute(graph, &q).await.context("[related_one_id]")?;
    result
        .nodes_for("m")
        .into_iter()
        .next()
        .map(|n| n.id)
        .ok_or_else(|| anyhow!("related_one_id: '{field}' is not linked"))
}

// =====================================================================
// Update
// =====================================================================

#[derive(Debug, serde::Deserialize)]
pub struct FieldPatch {
    #[serde(default)]
    pub add: Vec<Json>,
    /// Not supported yet — see the module-level `TODO(remove)`. Any
    /// non-empty `remove` is rejected, regardless of field shape.
    #[serde(default)]
    pub remove: Vec<Json>,
    /// Objects carrying a `_ref` plus the fields to change. Scalar fields
    /// only for now — see `update_scalars`.
    #[serde(default)]
    pub update: Vec<Json>,
}

/// The result of applying a patch to one field.
#[derive(Debug)]
pub enum PatchOutcome {
    /// The patch was written.
    Applied,
    /// An `update` item targeted a sub-entity/variant whose own recorded
    /// schema version no longer matches what the owner's *current* field
    /// definition expects (e.g. `Person` v7's `name` field now points at
    /// `Name` v9, but this particular `Name` instance was created — and
    /// still lives — under v3). Nothing was written. The caller should
    /// show the person `old_schema` (what the instance actually is right
    /// now) and `current_values` (its current scalar data, shaped by
    /// `old_schema`) against `new_schema` (what it would need to become),
    /// and let them re-submit an `update` that matches `new_schema` once
    /// they've reconciled the two.
    NeedsMigration {
        old_schema: Json,
        current_values: Json,
        new_schema: Json,
    },
}

/// Applies a `FieldPatch` to one field of an already-resolved owner node.
/// `def` must already be resolved against the *owner's own* recorded
/// `scheme` version (the caller's job — see `patch_field`), so
/// `def.target`'s pinned version reflects what the owner, as it actually
/// is right now, expects of this field — not whatever the schema's
/// current version happens to be.
///
/// Anything newly created by an `add` (an inline object, a `via` edge and
/// its target, a new type-value) is stamped with *that field's own pinned
/// version* — same rule as a brand-new nested create during `create_instance`.
/// Anything already-existing that gets edited in place (an `update` item)
/// is checked for staleness first: if its own recorded `scheme` no longer
/// matches the version `def.target` pins, the patch is refused in favor of
/// `PatchOutcome::NeedsMigration` rather than silently writing scalars
/// shaped by a schema version the instance doesn't conform to.
pub async fn apply_patch(graph: &Graph, owner_id: i64, def: &FieldDef, patch: &FieldPatch) -> Result<PatchOutcome> {
    let ctx = || format!("apply_patch: failed to update '{}'", def.name);

    match &def.target {
        FieldTarget::Scalar(_) => Err(anyhow!(
            "apply_patch: '{}' can't be updated this way yet — re-send the whole object instead",
            def.name
        )),

        FieldTarget::Entity { name: edge_entity, version: field_version } if def.via => {
            for item in &patch.add {
                link_via(graph, owner_id, &def.name, edge_entity, *field_version, true, item).await.with_context(ctx)?;
            }
            if !patch.remove.is_empty() {
                return Err(anyhow!(
                    "apply_patch: removing values from '{}' isn't supported yet",
                    def.name
                ));
            }
            if !patch.update.is_empty() {
                return Err(anyhow!(
                    "apply_patch: '{}' can't be edited in place yet — remove it and add it again instead",
                    def.name
                ));
            }
            Ok(PatchOutcome::Applied)
        }

        FieldTarget::Entity { name: target_entity, version: field_version } => {
            let rel = if def.inherit { "IS_A" } else { "HAS_VALUE" };
            for item in &patch.add {
                link_ref(graph, owner_id, &def.name, target_entity, true, rel, item, *field_version).await.with_context(ctx)?;
            }
            if !patch.remove.is_empty() {
                return Err(anyhow!(
                    "apply_patch: removing values from '{}' isn't supported yet",
                    def.name
                ));
            }
            for u in &patch.update {
                let ref_id = u
                    .get("_ref")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| anyhow!("apply_patch: updating '{}' needs a '_ref'", def.name))?;
                match check_staleness(graph, target_entity, *field_version, ref_id, "SchemeEntity")
                    .await
                    .with_context(ctx)?
                {
                    Staleness::Fresh => {
                        update_scalars(graph, target_entity, ref_id, u, "SchemeEntity").await.with_context(ctx)?;
                    }
                    Staleness::Stale(outcome) => return Ok(outcome),
                }
            }
            Ok(PatchOutcome::Applied)
        }

        FieldTarget::Type { name: type_name, version: field_version } => {
            for item in &patch.add {
                link_type_value(graph, owner_id, &def.name, type_name, *field_version, true, item).await.with_context(ctx)?;
            }
            if !patch.remove.is_empty() {
                return Err(anyhow!(
                    "apply_patch: removing values from '{}' isn't supported yet",
                    def.name
                ));
            }
            for u in &patch.update {
                let ref_id = u
                    .get("_ref")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| anyhow!("apply_patch: updating '{}' needs a '_ref'", def.name))?;
                let variant = labels_of(graph, ref_id).await.with_context(ctx)?;
                match check_staleness(graph, &variant, *field_version, ref_id, "SchemeType")
                    .await
                    .with_context(ctx)?
                {
                    Staleness::Fresh => {
                        update_scalars(graph, &variant, ref_id, u, "SchemeType").await.with_context(ctx)?;
                    }
                    Staleness::Stale(outcome) => return Ok(outcome),
                }
            }
            Ok(PatchOutcome::Applied)
        }
    }
}

enum Staleness {
    Fresh,
    Stale(PatchOutcome),
}

/// Compares `node_id`'s own recorded `scheme` against `expected_version`
/// (the version the *owner's current field* pins `type_name` to). Equal ->
/// `Fresh`, nothing further to do. Different -> `Stale`, carrying a fully
/// built `PatchOutcome::NeedsMigration` (old schema, current scalar
/// values shaped by the old schema, and the new schema), so the caller can
/// just propagate it straight back out without building it twice.
async fn check_staleness(
    graph: &Graph,
    type_name: &str,
    expected_version: i64,
    node_id: i64,
    scheme_kind: &str,
) -> Result<Staleness> {
    let actual_version = node_scheme_version(graph, node_id)
        .await
        .with_context(|| format!("check_staleness: failed to determine the schema version of '{type_name}'"))?;

    if actual_version == expected_version {
        return Ok(Staleness::Fresh);
    }

    let node = fetch_node(graph, node_id)
        .await
        .with_context(|| format!("check_staleness: failed to read '{type_name}'"))?;

    let old_fields = load_fields_for(graph, scheme_kind, type_name, actual_version)
        .await
        .with_context(|| format!("check_staleness: failed to read the fields of '{type_name}' (v{actual_version})"))?;
    let new_fields = load_fields_for(graph, scheme_kind, type_name, expected_version)
        .await
        .with_context(|| format!("check_staleness: failed to read the fields of '{type_name}' (v{expected_version})"))?;

    Ok(Staleness::Stale(PatchOutcome::NeedsMigration {
        old_schema: schema_snapshot_json(actual_version, &old_fields),
        current_values: current_values_json(&node, &old_fields),
        new_schema: schema_snapshot_json(expected_version, &new_fields),
    }))
}

async fn load_fields_for(graph: &Graph, scheme_kind: &str, type_name: &str, version: i64) -> Result<Vec<FieldDef>> {
    if scheme_kind == "SchemeEntity" {
        schema::entity_fields(graph, type_name, version).await
    } else {
        Ok(schema::variant_fields(graph, type_name, version).await?.unwrap_or_default())
    }
}

/// Shallow scalar-only snapshot of `node`'s current values, shaped by
/// `fields` (the schema version the node actually conforms to). Deliberately
/// mirrors `update_scalars`'s own restriction to scalars: since a patch
/// can only ever *write* scalar fields in place today, there's no need for
/// this read-back to expose more structure than that — a client can't act
/// on non-scalar values here any more than it could patch them.
fn current_values_json(node: &Node, fields: &[FieldDef]) -> Json {
    let mut out = Map::new();
    out.insert("_ref".into(), json!(node.id));
    for f in fields {
        if let FieldTarget::Scalar(_) = &f.target {
            if let Some(v) = node.properties.get(&f.name) {
                out.insert(f.name.clone(), property_to_json(v.clone()));
            }
        }
    }
    Json::Object(out)
}

fn field_def_json(def: &FieldDef) -> Json {
    match &def.target {
        FieldTarget::Scalar(format) => json!({
            "name": def.name,
            "kind": "scalar",
            "format": format,
            "many": def.many,
            "optional": def.optional,
        }),
        FieldTarget::Entity { name, version } => json!({
            "name": def.name,
            "kind": "entity",
            "target": name,
            "target_version": version,
            "many": def.many,
            "optional": def.optional,
            "via": def.via,
        }),
        FieldTarget::Type { name, version } => json!({
            "name": def.name,
            "kind": "type",
            "target": name,
            "target_version": version,
            "many": def.many,
            "optional": def.optional,
        }),
    }
}

fn schema_snapshot_json(version: i64, fields: &[FieldDef]) -> Json {
    json!({
        "version": version,
        "fields": fields.iter().map(field_def_json).collect::<Vec<_>>(),
    })
}

/// Scalar-only in-place update, resolved against `node_id`'s *own*
/// `scheme` property — not the current schema version — since an existing
/// node's shape was fixed at the version it was created under. Non-scalar
/// keys in `patch` are rejected rather than guessed at — full nested-field
/// patching (edit one `NamePart` inside one `NameForm` inside one `Name`,
/// say) isn't built yet; remove and re-add the nested object instead.
///
/// Callers must check `check_staleness` first: this function trusts that
/// `node_id`'s recorded `scheme` is the version the caller means to write
/// against, and does not re-derive or re-check it against anything else.
async fn update_scalars(
    graph: &Graph,
    type_name: &str,
    node_id: i64,
    patch: &Json,
    scheme_kind: &str,
) -> Result<()> {
    let ctx = || format!("update_scalars: failed to read the fields of '{type_name}'");
    let version = node_scheme_version(graph, node_id).await.with_context(ctx)?;
    let fields = load_fields_for(graph, scheme_kind, type_name, version).await.with_context(ctx)?;
    let empty = Map::new();
    let obj = patch.as_object().unwrap_or(&empty);

    for (key, value) in obj {
        if key == "_ref" {
            continue;
        }
        let def = fields
            .iter()
            .find(|f| f.name == *key)
            .ok_or_else(|| anyhow!("update_scalars: '{type_name}' has no field '{key}'"))?;
        match &def.target {
            FieldTarget::Scalar(format) => {
                let prop = if format == "date" {
                    PropertyValue::String(
                        schema::validate_date(value)
                            .with_context(|| format!("update_scalars: '{key}' is not a valid date"))?,
                    )
                } else {
                    json_to_property(value)
                        .with_context(|| format!("update_scalars: '{key}' has an invalid value"))?
                };
                let cy = format!("MATCH (n) WHERE id(n)=$id SET n.{} = $value", quote_name(key));
                let q = query!(cy)
                    .param("id", PropertyValue::Integer(node_id))
                    .param("value", prop);
                execute(graph, &q)
                    .await
                    .with_context(|| format!("update_scalars: failed to update '{key}' on '{type_name}'"))?;
            }
            _ => {
                return Err(anyhow!(
                    "update_scalars: '{key}' on '{type_name}' can't be updated this way yet — remove and re-add it instead"
                ))
            }
        }
    }
    Ok(())
}

/// Reads back the `scheme` version an existing instance was created under,
/// so its fields can be looked up against the schema version it actually
/// conforms to rather than whatever happens to be current now.
async fn node_scheme_version(graph: &Graph, node_id: i64) -> Result<i64> {
    let cy = "MATCH (n) WHERE id(n)=$id RETURN n.scheme AS scheme";
    let q = query!(cy.to_string()).param("id", PropertyValue::Integer(node_id));
    let result = execute(graph, &q).await.context("[node_scheme_version]")?;
    result
        .rows
        .into_iter()
        .next()
        .and_then(|r| match r.columns.get("scheme") {
            Some(RowValue::Scalar(PropertyValue::Integer(v))) => Some(*v),
            _ => None,
        })
        .ok_or_else(|| anyhow!("node_scheme_version: nothing found for _ref {node_id}, or it has no schema version"))
}

/// Reads back the full node (id + properties) for an existing instance —
/// used to build the `current_values` half of a `NeedsMigration` outcome.
async fn fetch_node(graph: &Graph, node_id: i64) -> Result<Node> {
    let cy = "MATCH (n) WHERE id(n)=$id RETURN n";
    let q = query!(cy.to_string()).param("id", PropertyValue::Integer(node_id));
    let result = execute(graph, &q).await.context("[fetch_node]")?;
    result
        .nodes_for("n")
        .into_iter()
        .next()
        .ok_or_else(|| anyhow!("fetch_node: nothing found for _ref {node_id}"))
}

async fn labels_of(graph: &Graph, node_id: i64) -> Result<String> {
    let cy = "MATCH (n) WHERE id(n)=$id RETURN labels(n) AS labels";
    let q = query!(cy.to_string()).param("id", PropertyValue::Integer(node_id));
    let result = execute(graph, &q).await.context("[labels_of]")?;
    result
        .rows
        .into_iter()
        .next()
        .and_then(|r| match r.columns.get("labels") {
            Some(RowValue::Scalar(PropertyValue::StringArray(a))) => a.first().cloned(),
            _ => None,
        })
        .ok_or_else(|| anyhow!("labels_of: nothing found for _ref {node_id}"))
}

/// Recursively tears down a non-identifiable owned subtree: follows
/// `HAS_VALUE`/`IS_A`/`HAS_TARGET` out of `node_id`, recurses into any child
/// that itself carries no `identifiers`, then detaches and deletes
/// `node_id`. Never descends into (or deletes) anything identifiable — the
/// edge to it is dropped by the caller, the identifiable node itself is
/// left alone.
///
/// Currently unused: `remove` isn't wired up yet (see the module-level
/// `TODO(remove)`), but this is the teardown it will need, so it's kept
/// here rather than deleted.
#[allow(dead_code)]
fn detach_owned(graph: &Graph, node_id: i64) -> Pin<Box<dyn Future<Output = Result<()>> + Send + '_>> {
    Box::pin(async move {
        let cy = "MATCH (n)-[:HAS_VALUE|IS_A|HAS_TARGET]->(m) WHERE id(n)=$id RETURN m";
        let q = query!(cy.to_string()).param("id", PropertyValue::Integer(node_id));
        let result = execute(graph, &q).await.context("[detach_owned]")?;
        for child in result.nodes_for("m") {
            if !has_identifier(graph, child.id).await? {
                detach_owned(graph, child.id).await?;
            }
        }
        let del = query!("MATCH (n) WHERE id(n)=$id DETACH DELETE n".to_string())
            .param("id", PropertyValue::Integer(node_id));
        execute(graph, &del).await.context("[detach_owned]")?;
        Ok(())
    })
}

#[allow(dead_code)]
async fn has_identifier(graph: &Graph, node_id: i64) -> Result<bool> {
    let cy = "MATCH (n)-[:HAS_VALUE {name:'identifiers'}]->(:Identifier) WHERE id(n)=$id RETURN n LIMIT 1";
    let q = query!(cy.to_string()).param("id", PropertyValue::Integer(node_id));
    let result = execute(graph, &q).await.context("[has_identifier]")?;
    Ok(!result.nodes_for("n").is_empty())
}