/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Generic, schema-driven creation and editing of instance data.
//!
//! Instance encoding: a scalar field becomes a property on the owning node;
//! a `ref` field becomes a `:HAS_VALUE` edge; a `via Edge` field
//! materializes the edge as its own node (written with this same
//! machinery) linked by `:HAS_VALUE {name}`, which in turn points at its
//! target via a plain `:HAS_TARGET` edge (mirroring the schema graph's own
//! `HAS_FIELD`/`HAS_TARGET` shape); a `type`-valued field is a plain tag
//! property for a unit variant, or a `:HAS_VALUE`-linked `:Value` node for
//! a payload variant. Every reference, owned or not, is a plain
//! `:HAS_VALUE {name}` edge; a field's ownership is tracked by
//! `FieldDef::is_ref`.
//!
//! Ownership: a field with `is_ref == false` is *owned* — the container
//! has sole responsibility for the instance's lifecycle, and the client
//! may only create one inline (`resolve_owned`). A field with `is_ref ==
//! true` is a *reference* — the client may link an existing, identifiable
//! instance by `{"identifier": "..."}` (resolved via the target's own
//! `identify` chain — see `schema::resolve`) or supply `{"create": {...}}`
//! to make a fresh one (`resolve_ref`). A `ref` field additionally
//! restricted by `within Owner.list` may only be linked to an existing
//! member of that list — never created inline (`resolve_within`).
//!
//! Schema versioning: every instance node carries `plugin` and `scheme`
//! properties recording which published scheme it was created under. A
//! brand-new top-level instance is created against the plugin's current
//! scheme. A nested instance is created against *the scheme its owning
//! field is pinned to* (`FieldTarget::Entity`/`Type`'s `version`), which
//! can be older than the current one, or another plugin's. Reading or
//! editing an *existing* instance looks its fields up under that
//! instance's own `scheme`, so older instances stay readable after later
//! schema changes.
//!
//! Scalars: a field holding a host scalar (`host::date`, `host::uri`, ...)
//! is checked and normalized by that scalar (`scalars.rs`) before it is
//! stored; other scalars are stored as given.
//!
//! `auto`/`generate`: a scalar field marked `generate("name")` and absent
//! from the client's payload is filled in by `run_generator`. A non-scalar
//! field marked `auto` and absent from the payload is filled in by
//! constructing its target with no data from the caller: an empty create
//! body for an entity target, or the type's `default` variant for a type
//! target (one of them, for a list field). A required type field left out
//! also gets its type's default, as `stemma-scheme`'s constructibility rule
//! assumes. `stemma-scheme` checks at validation time that every `auto`
//! target can actually be built this way.
//!
//! Triggers: a native, denormalized edge for direct graph traversal,
//! fired right after the schema connection it names is made, in one fixed
//! shape: `(from)-[:LABEL {type?: kind, ref: reference_id}]->(to)`. See
//! `fire_native_edge`. (Phase 2 removes these, D36.)
//!
//! A nested create takes the plugin of its owning field's target, never
//! its parent's, since a field may point at another plugin's entity.
//!
//! Error messages throughout this module are written assuming they may be
//! shown to the end user verbatim. Each is prefixed with the name of the
//! function that raised it, followed by plain, schema-level language.
//!
//! Every name spliced into Cypher text goes through
//! `query_builder::quote_name`; values are always bound with `.param(...)`.
//!
//! TODO(atomicity): each step below is its own `execute()` call, so a
//! create or update that fails partway can leave partial data behind.
//! Phase 2's write path runs everything in one transaction.
//!
//! TODO(remove): `remove` isn't implemented; every `remove` is rejected.
//! `detach_owned` is kept for when it is.

use crate::schema::{self, FieldDef, FieldTarget, PluginId};
use anyhow::{anyhow, Result, Context};
use neo4rs::Graph;
use query_builder::neo4rs::execute;
use query_builder::{query, quote_name, values::{Node, PropertyValue, RowValue}};
use serde_json::{json, Map, Value as Json};
use std::borrow::Cow;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use uuid::Uuid;

// =====================================================================
// Create
// =====================================================================

/// Creates a new instance of `plugin`'s `entity`, per `payload`, against
/// that plugin's current scheme. Returns the created node's transient
/// Neo4j id: an ephemeral handle, not a stable address (stable `_id`s
/// arrive in phase 2, D1).
pub async fn create_instance(graph: &Graph, plugin: &PluginId, entity: &str, payload: &Json) -> Result<i64> {
    let ctx = || format!("create_instance: failed to create a new '{entity}' (plugin '{plugin}')");
    let version = schema::current_version(plugin).with_context(ctx)?;
    create_instance_at(graph, plugin, entity, payload, version).await.with_context(ctx)
}

/// Same as `create_instance`, but against an already-resolved scheme
/// `version`, as nested creates need.
fn create_instance_at<'a>(
    graph: &'a Graph,
    plugin: &'a PluginId,
    entity: &'a str,
    payload: &'a Json,
    version: i64,
) -> Pin<Box<dyn Future<Output = Result<i64>> + Send + 'a>> {
    Box::pin(async move {
        let ctx = || format!("create_instance_at: failed to create a new '{entity}' (plugin '{plugin}', v{version})");
        if !schema::entity_exists(plugin, entity, version).with_context(ctx)? {
            return Err(anyhow!("create_instance_at: '{entity}' is not a known entity type").context(ctx()));
        }
        let fields = schema::entity_fields(plugin, entity, version).with_context(ctx)?;
        create_from_fields(graph, plugin, entity, true, &fields, payload, version)
            .await
            .with_context(ctx)
    })
}

async fn create_value_node(
    graph: &Graph,
    plugin: &PluginId,
    variant: &str,
    fields: &[FieldDef],
    payload: &Json,
    version: i64,
) -> Result<i64> {
    let ctx = || format!("create_value_node: failed to create a value of type '{variant}' (v{version})");
    create_from_fields(graph, plugin, variant, false, fields, payload, version).await.with_context(ctx)
}

async fn create_from_fields(
    graph: &Graph,
    plugin: &PluginId,
    label: &str,
    is_entity: bool,
    fields: &[FieldDef],
    payload: &Json,
    version: i64,
) -> Result<i64> {
    let empty = Map::new();
    let obj = payload.as_object().unwrap_or(&empty);

    let (props_clause, props_params) = scalar_props_clause(fields, obj)?;
    let node_id = create_node(graph, plugin, label, version, &props_clause, props_params)
        .await
        .with_context(|| format!("create_from_fields: failed to create '{label}'"))?;

    // A `within` field whose scope names a sibling field can only be
    // resolved once that sibling has been linked and its id is known (see
    // `resolve_within`), so every `within` field waits for a second pass.
    let mut siblings: HashMap<String, i64> = HashMap::new();
    let mut deferred: Vec<&FieldDef> = Vec::new();

    for f in fields {
        if matches!(f.target, FieldTarget::Scalar { .. }) || f.derived.is_some() {
            continue;
        }
        if f.within.is_some() {
            deferred.push(f);
            continue;
        }
        let ids = link_field(graph, node_id, f, obj, &siblings)
            .await
            .with_context(|| format!("create_from_fields: failed to set '{}' on '{label}'", f.name))?;
        if !f.many {
            if let Some(&id) = ids.first() {
                siblings.insert(f.name.clone(), id);
            }
        }
    }
    for f in deferred {
        link_field(graph, node_id, f, obj, &siblings)
            .await
            .with_context(|| format!("create_from_fields: failed to set '{}' on '{label}'", f.name))?;
    }

    if is_entity {
        for t in schema::triggers_on_entity(plugin, label, version)
            .with_context(|| format!("create_from_fields: failed to look up triggers on '{label}'"))?
        {
            fire_on_trigger(graph, node_id, &t, obj)
                .await
                .with_context(|| format!("create_from_fields: failed to finish creating '{label}'"))?;
        }
    }

    Ok(node_id)
}

/// Dispatches one non-scalar field to the right linking strategy — `via`,
/// plain reference/owned, or `type` — and returns the ids of whatever got
/// linked (empty for `via` and `type` fields).
fn link_field<'a>(
    graph: &'a Graph,
    owner_id: i64,
    f: &'a FieldDef,
    obj: &'a Map<String, Json>,
    siblings: &'a HashMap<String, i64>,
) -> Pin<Box<dyn Future<Output = Result<Vec<i64>>> + Send + 'a>> {
    Box::pin(async move {
        let value: Cow<'a, Json> = match obj.get(&f.name) {
            Some(v) => Cow::Borrowed(v),
            None if f.auto || (!f.optional && matches!(f.target, FieldTarget::Type { .. })) => {
                if f.via {
                    return Err(anyhow!(
                        "'{}' marks `auto` together with `via`; there's no way to auto-construct \
                         the target of an edge with no data, so this combination isn't supported",
                        f.name
                    ));
                }
                let one = match &f.target {
                    FieldTarget::Type { plugin: type_plugin, name: type_name, version: field_version } => {
                        match schema::default_variant(type_plugin, type_name, *field_version)? {
                            Some(default) => json!(default),
                            None => return Err(anyhow!("'{}' is required", f.name)),
                        }
                    }
                    _ => json!({}),
                };
                Cow::Owned(if f.many { json!([one]) } else { one })
            }
            None if !f.optional => return Err(anyhow!("'{}' is required", f.name)),
            None => return Ok(Vec::new()),
        };

        match &f.target {
            FieldTarget::Entity { plugin: edge_plugin, name: edge_entity, version: field_version } if f.via => {
                link_via(graph, owner_id, f, edge_plugin, edge_entity, *field_version, &value).await?;
                Ok(Vec::new())
            }
            FieldTarget::Entity { plugin: target_plugin, name: target_entity, version: field_version } => {
                link_ref(graph, owner_id, f, target_plugin, target_entity, *field_version, &value, siblings).await
            }
            FieldTarget::Type { plugin: type_plugin, name: type_name, version: field_version } => {
                link_type_value(graph, owner_id, f, type_plugin, type_name, *field_version, &value).await?;
                Ok(Vec::new())
            }
            FieldTarget::Scalar { .. } => unreachable!("scalar fields are filtered out by create_from_fields"),
        }
    })
}

/// Checks and converts one scalar value: host scalars are validated and
/// normalized by the host; other scalars are stored as given.
fn scalar_property(def: &FieldDef, v: &Json) -> Result<PropertyValue> {
    match def.target.host_scalar() {
        Some(h) => h.to_property(v).map_err(|e| anyhow!("'{}': {}", def.name, e.message)),
        None => json_to_property(v).with_context(|| format!("'{}' has an invalid value", def.name)),
    }
}

/// Builds the literal `{name1:$p0, name2:$p1, ...}` property-map clause for
/// an entity/variant's scalar fields, plus the parameters to bind. A
/// scalar field absent from the payload is filled in by `generate`, if the
/// field carries one.
fn scalar_props_clause(
    fields: &[FieldDef],
    payload: &Map<String, Json>,
) -> Result<(String, Vec<(String, PropertyValue)>)> {
    let mut parts = Vec::new();
    let mut params = Vec::new();
    let mut i = 0usize;
    for f in fields.iter() {
        if f.derived.is_some() || !matches!(f.target, FieldTarget::Scalar { .. }) {
            continue;
        }
        let value = match payload.get(&f.name) {
            Some(v) => scalar_property(f, v).context("scalar_props_clause")?,
            None if f.generate.is_some() => {
                let gen_name = f.generate.as_deref().expect("just checked is_some");
                run_generator(gen_name)
                    .with_context(|| format!("scalar_props_clause: '{}' failed to auto-generate", f.name))?
            }
            None if !f.optional => return Err(anyhow!("scalar_props_clause: '{}' is required", f.name)),
            None => continue,
        };
        let pname = format!("p{i}");
        i += 1;
        parts.push(format!("{}:${}", quote_name(&f.name), pname));
        params.push((pname, value));
    }
    Ok((format!("{{{}}}", parts.join(", ")), params))
}

/// The host's generators, by the name a schema gives in `generate("...")`.
/// `uuid` is a bare UUID; `uuidUrn` the same as `urn:uuid:...`; `now` the
/// current time in milliseconds since 1970 (UTC). Plugin generators arrive
/// with the WASM runtime (phase 4).
fn run_generator(name: &str) -> Result<PropertyValue> {
    match name {
        "uuid" => Ok(PropertyValue::String(Uuid::new_v4().to_string())),
        "uuidUrn" => Ok(PropertyValue::String(format!("urn:uuid:{}", Uuid::new_v4()))),
        "now" => Ok(PropertyValue::Integer(chrono::Utc::now().timestamp_millis())),
        other => Err(anyhow!("run_generator: unknown generator '{other}'")),
    }
}

/// Creates the bare node for `label` with its scalar properties, plus the
/// `scheme` and `plugin` it was created under.
async fn create_node(
    graph: &Graph,
    plugin: &PluginId,
    label: &str,
    version: i64,
    props_clause: &str,
    props_params: Vec<(String, PropertyValue)>,
) -> Result<i64> {
    let cy = format!(
        "CREATE (n:{} {props_clause}) SET n.scheme = $scheme, n.plugin = $plugin RETURN n",
        quote_name(label)
    );
    let mut q = query!(cy)
        .param("scheme", PropertyValue::Integer(version))
        .param("plugin", PropertyValue::String(plugin.as_str().to_string()));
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

/// A reference (`is_ref`) or owned field: link one or many targets,
/// creating inline where the field's shape calls for it. `version` is the
/// scheme this field's target is pinned to.
fn link_ref<'a>(
    graph: &'a Graph,
    owner_id: i64,
    def: &'a FieldDef,
    target_plugin: &'a PluginId,
    target_entity: &'a str,
    version: i64,
    value: &'a Json,
    siblings: &'a HashMap<String, i64>,
) -> Pin<Box<dyn Future<Output = Result<Vec<i64>>> + Send + 'a>> {
    Box::pin(async move {
        let items = as_items(&def.name, def.many, value)?;
        let mut ids = Vec::with_capacity(items.len());
        for item in items {
            let target_id = match (&def.within, def.is_ref) {
                (Some(w), true) => resolve_within(graph, target_plugin, target_entity, item, w, siblings, version)
                    .await
                    .with_context(|| format!("link_ref: failed to resolve '{}'", def.name))?,
                (None, true) => resolve_ref(graph, target_plugin, target_entity, item, version)
                    .await
                    .with_context(|| format!("link_ref: failed to resolve '{}'", def.name))?,
                (_, false) => resolve_owned(graph, target_plugin, target_entity, item, version)
                    .await
                    .with_context(|| format!("link_ref: failed to resolve '{}'", def.name))?,
            };
            relate(graph, "HAS_VALUE", owner_id, target_id, Some(&def.name))
                .await
                .with_context(|| format!("link_ref: failed to link '{}'", def.name))?;
            ids.push(target_id);
        }
        Ok(ids)
    })
}

/// A `via Edge` field: materializes the edge as its own instance, links
/// `owner -[:HAS_VALUE {name}]-> edge`, then `edge -[:HAS_TARGET]-> target`.
/// The edge is created at the field's pinned scheme; the target is always
/// resolved as a reference, at its own pinned scheme.
fn link_via<'a>(
    graph: &'a Graph,
    owner_id: i64,
    def: &'a FieldDef,
    edge_plugin: &'a PluginId,
    edge_entity: &'a str,
    edge_version: i64,
    value: &'a Json,
) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>> {
    Box::pin(async move {
        let ctx = || format!("link_via: failed to set '{}'", def.name);
        let target = schema::via_target(edge_plugin, edge_entity, edge_version).with_context(ctx)?;
        let items = as_items(&def.name, def.many, value)?;
        for item in items {
            let edge_body = item.get("edge").cloned().unwrap_or_else(|| json!({}));
            let target_body = item
                .get("target")
                .ok_or_else(|| anyhow!("link_via: '{}' needs a 'target'", def.name))?;

            let edge_id = create_instance_at(graph, edge_plugin, edge_entity, &edge_body, edge_version)
                .await
                .with_context(ctx)?;
            let target_id = resolve_ref(graph, &target.plugin, &target.name, target_body, target.version)
                .await
                .with_context(ctx)?;

            relate(graph, "HAS_VALUE", owner_id, edge_id, Some(&def.name)).await.with_context(ctx)?;
            relate(graph, "HAS_TARGET", edge_id, target_id, None).await.with_context(ctx)?;
            fire_via_triggers(graph, edge_plugin, edge_entity, owner_id, edge_id, target_id, &edge_body, edge_version)
                .await
                .with_context(ctx)?;
        }
        Ok(())
    })
}

/// A `type`-valued field: a bare string selects a variant without a
/// payload (a plain tag property); `{"variant": "...", "payload": {...}}`
/// creates a `:Value` node for a variant with one. The variant must be one
/// of `type_name`'s choices at the field's pinned scheme.
fn link_type_value<'a>(
    graph: &'a Graph,
    owner_id: i64,
    def: &'a FieldDef,
    type_plugin: &'a PluginId,
    type_name: &'a str,
    version: i64,
    value: &'a Json,
) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>> {
    Box::pin(async move {
        let items = as_items(&def.name, def.many, value)?;
        for item in items {
            let (variant, payload) = parse_type_value(&def.name, item)?;
            let ctx = || format!("link_type_value: failed to set '{}' to '{variant}'", def.name);
            match schema::type_variant_fields(type_plugin, type_name, &variant, version).with_context(ctx)? {
                None => set_tag_property(graph, owner_id, &def.name, &variant, def.many).await.with_context(ctx)?,
                Some(variant_fields) => {
                    let payload = payload.cloned().unwrap_or_else(|| json!({}));
                    let value_id = create_value_node(graph, type_plugin, &variant, &variant_fields, &payload, version)
                        .await
                        .with_context(ctx)?;
                    relate(graph, "HAS_VALUE", owner_id, value_id, Some(&def.name)).await.with_context(ctx)?;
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

/// An owned (non-`ref`) field: only an inline create is allowed, given as
/// `{"create": {...}}` or as the bare create body.
fn resolve_owned<'a>(
    graph: &'a Graph,
    plugin: &'a PluginId,
    entity: &'a str,
    value: &'a Json,
    version: i64,
) -> Pin<Box<dyn Future<Output = Result<i64>> + Send + 'a>> {
    Box::pin(async move {
        if value.get("identifier").is_some() {
            return Err(anyhow!(
                "resolve_owned: '{entity}' is owned by its container and can't be linked by 'identifier' \
                 — give a 'create' payload (or the object itself) instead"
            ));
        }
        let body = value.get("create").unwrap_or(value);
        create_instance_at(graph, plugin, entity, body, version)
            .await
            .with_context(|| format!("resolve_owned: failed to create '{entity}'"))
    })
}

/// A `ref` field's value is `{"identifier": "..."}` (link an existing,
/// identifiable instance), `{"create": {...}}` (create one inline), or, for
/// a non-identifiable target, a bare object taken as the create body.
fn resolve_ref<'a>(
    graph: &'a Graph,
    plugin: &'a PluginId,
    entity: &'a str,
    value: &'a Json,
    version: i64,
) -> Pin<Box<dyn Future<Output = Result<i64>> + Send + 'a>> {
    Box::pin(async move {
        if let Some(identifier) = value.get("identifier").and_then(|v| v.as_str()) {
            Ok(schema::resolve(graph, plugin, entity, identifier)
                .await
                .with_context(|| format!("resolve_ref: couldn't find '{entity}' '{identifier}'"))?
                .id)
        } else if let Some(body) = value.get("create") {
            create_instance_at(graph, plugin, entity, body, version)
                .await
                .with_context(|| format!("resolve_ref: failed to create '{entity}'"))
        } else if !schema::is_identifiable(plugin, entity, version)
            .with_context(|| format!("resolve_ref: failed to check '{entity}'"))?
        {
            create_instance_at(graph, plugin, entity, value, version)
                .await
                .with_context(|| format!("resolve_ref: failed to create '{entity}'"))
        } else {
            Err(anyhow!("resolve_ref: '{entity}' needs either an 'identifier' or a 'create' payload"))
        }
    })
}

/// A `ref within Owner.list` field: the target must already be a member of
/// the owner's list. `within.scope` names either a declared entity (any
/// instance of it may be the owner) or a sibling field of the entity being
/// created (the owner is whatever that sibling resolved to, found in
/// `siblings`; so sibling-scoped `within` only works at create time).
async fn resolve_within(
    graph: &Graph,
    plugin: &PluginId,
    entity: &str,
    value: &Json,
    within: &schema::WithinRef,
    siblings: &HashMap<String, i64>,
    version: i64,
) -> Result<i64> {
    let ctx = || format!("resolve_within: failed to resolve '{entity}' within '{}.{}'", within.scope, within.list);

    let identifier = value.get("identifier").and_then(|v| v.as_str()).ok_or_else(|| {
        anyhow!("'{entity}' is restricted by `within` and can only be linked by 'identifier', not created").context(ctx())
    })?;
    let candidate_id = schema::resolve(graph, plugin, entity, identifier).await.with_context(ctx)?.id;

    let is_entity_scope = schema::entity_exists(plugin, &within.scope, version).with_context(ctx)?;

    let (cy, owner_id): (String, Option<i64>) = if is_entity_scope {
        (
            format!(
                "MATCH (owner:{} {{plugin:$plugin}})-[:HAS_VALUE {{name:$list}}]->(candidate) WHERE id(candidate)=$candidate RETURN candidate",
                quote_name(&within.scope)
            ),
            None,
        )
    } else {
        let scope = stemma_scheme::to_camel_case(&within.scope);
        let owner_id = *siblings.get(&scope).ok_or_else(|| {
            anyhow!(
                "'{entity}' is `within {}.{}`, but the sibling field '{}' has no resolved id available \
                 in this operation — sibling-scoped `within` is only resolvable on the same create that \
                 also resolves that sibling field",
                within.scope, within.list, within.scope
            )
            .context(ctx())
        })?;
        (
            "MATCH (owner)-[:HAS_VALUE {name:$list}]->(candidate) WHERE id(owner)=$owner AND id(candidate)=$candidate RETURN candidate"
                .to_string(),
            Some(owner_id),
        )
    };

    let mut q = query!(cy)
        .param("list", PropertyValue::String(within.list.clone()))
        .param("candidate", PropertyValue::Integer(candidate_id));
    match owner_id {
        Some(oid) => q = q.param("owner", PropertyValue::Integer(oid)),
        None => q = q.param("plugin", PropertyValue::String(plugin.as_str().to_string())),
    }
    let result = execute(graph, &q).await.with_context(ctx)?;
    result
        .nodes_for("candidate")
        .into_iter()
        .next()
        .map(|n| n.id)
        .ok_or_else(|| {
            anyhow!("'{entity}' '{identifier}' exists, but isn't a member of '{}.{}'", within.scope, within.list)
                .context(ctx())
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

/// Sets (or, for many-valued fields, appends to) a variant tag property.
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

pub(crate) fn property_to_json(v: PropertyValue) -> Json {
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
        PropertyValue::Map(m) => Json::Object(m.into_iter().map(|(k, v)| (k, property_to_json(v))).collect()),
        PropertyValue::MapArray(ms) => Json::Array(
            ms.into_iter()
                .map(|m| Json::Object(m.into_iter().map(|(k, v)| (k, property_to_json(v))).collect()))
                .collect(),
        ),
    }
}

// =====================================================================
// Triggers — denormalized native edges for direct graph traversal
// =====================================================================

async fn fire_native_edge(
    graph: &Graph,
    label: &str,
    from_id: i64,
    to_id: i64,
    kind: Option<&str>,
    reference_id: i64,
) -> Result<()> {
    let cy = if kind.is_some() {
        format!(
            "MATCH (a),(b) WHERE id(a)=$from AND id(b)=$to MERGE (a)-[:{} {{type:$kind, ref:$ref}}]->(b)",
            quote_name(label)
        )
    } else {
        format!(
            "MATCH (a),(b) WHERE id(a)=$from AND id(b)=$to MERGE (a)-[:{} {{ref:$ref}}]->(b)",
            quote_name(label)
        )
    };
    let mut q = query!(cy)
        .param("from", PropertyValue::Integer(from_id))
        .param("to", PropertyValue::Integer(to_id))
        .param("ref", PropertyValue::Integer(reference_id));
    if let Some(k) = kind {
        q = q.param("kind", PropertyValue::String(k.to_string()));
    }
    execute(graph, &q).await.context("[fire_native_edge]")?;
    Ok(())
}

/// Fires the `via`-form trigger (if any) declared for `edge_entity`. The
/// materialized edge instance is the trigger edge's `ref`.
async fn fire_via_triggers(
    graph: &Graph,
    plugin: &PluginId,
    edge_entity: &str,
    owner_id: i64,
    edge_id: i64,
    target_id: i64,
    edge_body: &Json,
    version: i64,
) -> Result<()> {
    let Some(trigger) = schema::trigger_for_edge(plugin, edge_entity, version)
        .with_context(|| format!("fire_via_triggers: failed to look up the trigger on '{edge_entity}'"))?
    else {
        return Ok(());
    };

    let kind = extract_kind(&trigger, edge_body)
        .with_context(|| format!("fire_via_triggers: failed to fire '{}'", trigger.label))?;

    fire_native_edge(graph, &trigger.label, owner_id, target_id, kind.as_deref(), edge_id)
        .await
        .with_context(|| format!("fire_via_triggers: failed to finish firing '{}'", trigger.label))
}

/// Fires one `on`-form trigger for the entity just created; the entity
/// itself is the trigger edge's `ref`.
async fn fire_on_trigger(
    graph: &Graph,
    node_id: i64,
    t: &schema::OnTriggerFields,
    payload: &Map<String, Json>,
) -> Result<()> {
    let kind = extract_kind(&t.info, &Json::Object(payload.clone()))
        .with_context(|| format!("fire_on_trigger: failed to fire '{}'", t.info.label))?;

    let from_id = related_one_id(graph, node_id, &t.from_field, "HAS_VALUE")
        .await
        .with_context(|| format!("fire_on_trigger: failed to look up '{}'", t.from_field))?;
    let to_id = related_one_id(graph, node_id, &t.to_field, "HAS_VALUE")
        .await
        .with_context(|| format!("fire_on_trigger: failed to look up '{}'", t.to_field))?;

    fire_native_edge(graph, &t.info.label, from_id, to_id, kind.as_deref(), node_id)
        .await
        .with_context(|| format!("fire_on_trigger: failed to finish firing '{}'", t.info.label))
}

/// Reads the discriminant value for `trigger` out of `body`, if the
/// trigger has one and `body` sets it.
fn extract_kind(trigger: &schema::TriggerInfo, body: &Json) -> Result<Option<String>> {
    match &trigger.kind_property {
        None => Ok(None),
        Some(prop) => match body.get(prop) {
            None | Some(Json::Null) => Ok(None),
            Some(v) => v
                .as_str()
                .map(|s| Some(s.to_string()))
                .ok_or_else(|| anyhow!("'{}' needs '{prop}' to be a name to fire its trigger", trigger.label)),
        },
    }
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
    /// Not supported yet; any non-empty `remove` is rejected.
    #[serde(default)]
    pub remove: Vec<Json>,
    /// Objects carrying a `_ref` plus the scalar fields to change.
    #[serde(default)]
    pub update: Vec<Json>,
}

/// The result of applying a patch to one field.
#[derive(Debug)]
pub enum PatchOutcome {
    Applied,
    /// An `update` item targeted a sub-entity/variant whose own scheme no
    /// longer matches what the owner's field expects. Nothing was written.
    /// The client should show `current_values` (shaped by `old_schema`)
    /// against `new_schema` and let the person re-submit.
    NeedsMigration {
        old_schema: Json,
        current_values: Json,
        new_schema: Json,
    },
}

/// Applies a `FieldPatch` to one field of an already-resolved owner node.
/// `def` must come from the *owner's own* scheme. Anything an `add` creates
/// is created at the field's pinned scheme; an `update` of an existing
/// sub-entity is refused with `NeedsMigration` if its scheme no longer
/// matches the field's pin.
pub async fn apply_patch(graph: &Graph, owner_id: i64, def: &FieldDef, patch: &FieldPatch) -> Result<PatchOutcome> {
    let ctx = || format!("apply_patch: failed to update '{}'", def.name);

    if def.derived.is_some() {
        return Err(anyhow!("apply_patch: '{}' is derived and read-only — it can't be patched", def.name));
    }

    let no_siblings: HashMap<String, i64> = HashMap::new();
    let one = |item: &Json| -> Json { if def.many { json!([item]) } else { item.clone() } };
    let no_remove = || anyhow!("apply_patch: removing values from '{}' isn't supported yet", def.name);

    match &def.target {
        FieldTarget::Scalar { .. } => Err(anyhow!(
            "apply_patch: '{}' can't be updated this way yet — re-send the whole object instead",
            def.name
        )),

        FieldTarget::Entity { plugin: edge_plugin, name: edge_entity, version: field_version } if def.via => {
            for item in &patch.add {
                link_via(graph, owner_id, def, edge_plugin, edge_entity, *field_version, &one(item))
                    .await
                    .with_context(ctx)?;
            }
            if !patch.remove.is_empty() {
                return Err(no_remove());
            }
            if !patch.update.is_empty() {
                return Err(anyhow!(
                    "apply_patch: '{}' can't be edited in place yet — remove it and add it again instead",
                    def.name
                ));
            }
            Ok(PatchOutcome::Applied)
        }

        FieldTarget::Entity { plugin: target_plugin, name: target_entity, version: field_version } => {
            for item in &patch.add {
                link_ref(graph, owner_id, def, target_plugin, target_entity, *field_version, &one(item), &no_siblings)
                    .await
                    .with_context(ctx)?;
            }
            if !patch.remove.is_empty() {
                return Err(no_remove());
            }
            for u in &patch.update {
                let ref_id = u
                    .get("_ref")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| anyhow!("apply_patch: updating '{}' needs a '_ref'", def.name))?;
                match check_staleness(graph, target_plugin, target_entity, *field_version, ref_id, true)
                    .await
                    .with_context(ctx)?
                {
                    Staleness::Fresh => update_scalars(graph, target_entity, ref_id, u, true).await.with_context(ctx)?,
                    Staleness::Stale(outcome) => return Ok(outcome),
                }
            }
            Ok(PatchOutcome::Applied)
        }

        FieldTarget::Type { plugin: type_plugin, name: type_name, version: field_version } => {
            for item in &patch.add {
                link_type_value(graph, owner_id, def, type_plugin, type_name, *field_version, &one(item))
                    .await
                    .with_context(ctx)?;
            }
            if !patch.remove.is_empty() {
                return Err(no_remove());
            }
            for u in &patch.update {
                let ref_id = u
                    .get("_ref")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| anyhow!("apply_patch: updating '{}' needs a '_ref'", def.name))?;
                let variant = labels_of(graph, ref_id).await.with_context(ctx)?;
                match check_staleness(graph, type_plugin, &variant, *field_version, ref_id, false)
                    .await
                    .with_context(ctx)?
                {
                    Staleness::Fresh => update_scalars(graph, &variant, ref_id, u, false).await.with_context(ctx)?,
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

/// Compares `node_id`'s own `(plugin, scheme)` with the pin its owner's
/// field expects. Different means `Stale`, with a ready-made
/// `NeedsMigration`.
async fn check_staleness(
    graph: &Graph,
    expected_plugin: &PluginId,
    type_name: &str,
    expected_version: i64,
    node_id: i64,
    is_entity: bool,
) -> Result<Staleness> {
    let (actual_plugin, actual_version) = node_identity(graph, node_id)
        .await
        .with_context(|| format!("check_staleness: failed to determine the schema version of '{type_name}'"))?;

    if actual_plugin == *expected_plugin && actual_version == expected_version {
        return Ok(Staleness::Fresh);
    }

    let node = fetch_node(graph, node_id)
        .await
        .with_context(|| format!("check_staleness: failed to read '{type_name}'"))?;

    let old_fields = load_fields_for(&actual_plugin, is_entity, type_name, actual_version)
        .with_context(|| format!("check_staleness: failed to read the fields of '{type_name}' (v{actual_version})"))?;
    let new_fields = load_fields_for(expected_plugin, is_entity, type_name, expected_version)
        .with_context(|| format!("check_staleness: failed to read the fields of '{type_name}' (v{expected_version})"))?;

    Ok(Staleness::Stale(PatchOutcome::NeedsMigration {
        old_schema: schema_snapshot_json(actual_version, &old_fields),
        current_values: current_values_json(&node, &old_fields),
        new_schema: schema_snapshot_json(expected_version, &new_fields),
    }))
}

fn load_fields_for(plugin: &PluginId, is_entity: bool, type_name: &str, version: i64) -> Result<Vec<FieldDef>> {
    if is_entity {
        schema::entity_fields(plugin, type_name, version)
    } else {
        Ok(schema::variant_fields(plugin, type_name, version)?.unwrap_or_default())
    }
}

/// The node's current scalar values, shaped by `fields`.
fn current_values_json(node: &Node, fields: &[FieldDef]) -> Json {
    let mut out = Map::new();
    out.insert("_ref".into(), json!(node.id));
    for f in fields {
        if let FieldTarget::Scalar { .. } = &f.target {
            if let Some(v) = node.properties.get(&f.name) {
                out.insert(f.name.clone(), property_to_json(v.clone()));
            }
        }
    }
    Json::Object(out)
}

fn field_def_json(def: &FieldDef) -> Json {
    match &def.target {
        FieldTarget::Scalar { plugin, name, version, format } => json!({
            "name": def.name,
            "kind": "scalar",
            "plugin": plugin,
            "scalar": name,
            "scalarVersion": version,
            "format": format,
            "many": def.many,
            "optional": def.optional,
        }),
        FieldTarget::Entity { plugin, name, version } => json!({
            "name": def.name,
            "kind": "entity",
            "target_plugin": plugin,
            "target": name,
            "target_version": version,
            "many": def.many,
            "optional": def.optional,
            "via": def.via,
            "ref": def.is_ref,
            "identify": def.identify,
        }),
        FieldTarget::Type { plugin, name, version } => json!({
            "name": def.name,
            "kind": "type",
            "target_plugin": plugin,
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

/// Scalar-only in-place update, against `node_id`'s own scheme. Callers
/// must check `check_staleness` first.
async fn update_scalars(graph: &Graph, type_name: &str, node_id: i64, patch: &Json, is_entity: bool) -> Result<()> {
    let ctx = || format!("update_scalars: failed to read the fields of '{type_name}'");
    let (plugin, version) = node_identity(graph, node_id).await.with_context(ctx)?;
    let fields = load_fields_for(&plugin, is_entity, type_name, version).with_context(ctx)?;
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
        if !matches!(def.target, FieldTarget::Scalar { .. }) || def.derived.is_some() {
            return Err(anyhow!(
                "update_scalars: '{key}' on '{type_name}' can't be updated this way yet — remove and re-add it instead"
            ));
        }
        let prop = scalar_property(def, value).context("update_scalars")?;
        let cy = format!("MATCH (n) WHERE id(n)=$id SET n.{} = $value", quote_name(key));
        let q = query!(cy)
            .param("id", PropertyValue::Integer(node_id))
            .param("value", prop);
        execute(graph, &q)
            .await
            .with_context(|| format!("update_scalars: failed to update '{key}' on '{type_name}'"))?;
    }
    Ok(())
}

/// The plugin and scheme an existing instance was created under.
pub(crate) async fn node_identity(graph: &Graph, node_id: i64) -> Result<(PluginId, i64)> {
    let cy = "MATCH (n) WHERE id(n)=$id RETURN n.scheme AS scheme, n.plugin AS plugin";
    let q = query!(cy.to_string()).param("id", PropertyValue::Integer(node_id));
    let result = execute(graph, &q).await.context("[node_identity]")?;
    let row = result
        .rows
        .into_iter()
        .next()
        .ok_or_else(|| anyhow!("node_identity: nothing found for _ref {node_id}"))?;
    let version = match row.columns.get("scheme") {
        Some(RowValue::Scalar(PropertyValue::Integer(v))) => *v,
        _ => return Err(anyhow!("node_identity: _ref {node_id} has no schema version")),
    };
    let plugin = match row.columns.get("plugin") {
        Some(RowValue::Scalar(PropertyValue::String(p))) => PluginId::new(p.clone()),
        _ => return Err(anyhow!("node_identity: _ref {node_id} has no recorded plugin")),
    };
    Ok((plugin, version))
}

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

/// Recursively tears down a non-identifiable owned subtree. Unused until
/// `remove` is implemented; `has_identifier` still checks the old fixed
/// `identifiers` shape and must follow the `identify` chain before then.
#[allow(dead_code)]
fn detach_owned(graph: &Graph, node_id: i64) -> Pin<Box<dyn Future<Output = Result<()>> + Send + '_>> {
    Box::pin(async move {
        let cy = "MATCH (n)-[:HAS_VALUE|HAS_TARGET]->(m) WHERE id(n)=$id RETURN m";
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generators_follow_4h() {
        let PropertyValue::String(bare) = run_generator("uuid").unwrap() else { panic!() };
        assert!(Uuid::parse_str(&bare).is_ok() && !bare.starts_with("urn:"));
        let PropertyValue::String(urn) = run_generator("uuidUrn").unwrap() else { panic!() };
        assert!(urn.starts_with("urn:uuid:") && Uuid::parse_str(&urn[9..]).is_ok());
        assert!(matches!(run_generator("now").unwrap(), PropertyValue::Integer(ms) if ms > 1_700_000_000_000));
        assert!(run_generator("nope").is_err());
    }

    fn host_field(name: &str, scalar: &str) -> FieldDef {
        FieldDef {
            name: name.into(),
            target: FieldTarget::Scalar {
                plugin: PluginId::host(),
                name: scalar.into(),
                version: 0,
                format: scalar.into(),
            },
            many: false,
            optional: true,
            via: false,
            identify: false,
            auto: false,
            kind: false,
            is_ref: false,
            within: None,
            generate: None,
            derived: None,
        }
    }

    #[test]
    fn host_scalars_are_checked_before_storing() {
        let fields = vec![host_field("date", "date"), host_field("site", "uri"), host_field("n", "int")];
        let ok = json!({ "date": "A+1855", "site": "HTTPS://Example.com", "n": 3 });
        let (_, params) = scalar_props_clause(&fields, ok.as_object().unwrap()).unwrap();
        assert_eq!(params[0].1, PropertyValue::String("A+1855".into()));
        assert_eq!(params[1].1, PropertyValue::String("https://example.com".into()));
        assert_eq!(params[2].1, PropertyValue::Integer(3));
        for bad in [json!({ "date": "21 March 1900" }), json!({ "site": "example.com" }), json!({ "n": "3" })] {
            assert!(scalar_props_clause(&fields, bad.as_object().unwrap()).is_err(), "{bad}");
        }
    }
}