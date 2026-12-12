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
//! a payload variant. There is no more `inherit`/`IS_A`: every reference,
//! owned or not, is a plain `:HAS_VALUE {name}` edge, and a field's
//! ownership is instead tracked by `FieldDef::is_ref` — see below.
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
//! fresh owned object, a `via`-field edge, or an inline-created ref target
//! — is instead created against *the version its owning field is pinned
//! to* (`FieldTarget::Entity`/`Type`'s `version`, read off the schema
//! graph's own `HAS_FIELD` target). This matters because a field on an
//! old, already-published owner can point at an older target version than
//! whatever the schema's current version now is — e.g. `Person` v7's
//! `name` field may still point at `Name` v3, even though `Name` itself has
//! since moved on to v9. A create under that field must land its nested
//! `Name` on v3, not v9 or v7. Reading or editing an *existing* instance
//! looks its fields up under that instance's own `scheme` property
//! instead, so older instances stay readable even after later,
//! possibly-breaking schema edits.
//!
//! `auto`/`generate`: a scalar field marked `generate("name")` and absent
//! from the client's payload is filled in by `run_generator`, a small,
//! explicitly one-match-arm-per-name registry — adding a new generator
//! never touches anything else in this module. A non-scalar field marked
//! `auto` and absent from the payload is instead filled in by
//! constructing its target with no data from the caller: an empty create
//! body for an entity target (whose own required fields must themselves
//! be self-sufficient — checked once, eagerly, by `scheme!` itself at
//! generation time), or the type's own `default` variant for a type
//! target (`schema::default_variant`). `auto` combined with `via` isn't
//! supported — there is no sensible "auto-construct the target of an edge
//! with no data" — and is rejected outright rather than guessed at.
//!
//! Triggers: a native, denormalized edge for direct graph traversal,
//! fired right after whatever schema connection it names is made. Unlike
//! the previous port, firing is schema-driven rather than a hand-written
//! match table: `objects.rs` looks up matching `SchemeTrigger` nodes at
//! create time (`schema::trigger_for_edge` for a `via` field's edge,
//! `schema::triggers_on_entity` for a freshly created entity's own field
//! pairs) and fires generically off whatever it finds. Every native
//! trigger edge follows one fixed shape, regardless of which trigger
//! produced it: `(from)-[:LABEL {type?: kind, ref: reference_id}]->(to)`.
//! `type` is present only when the trigger carries a `HAS_KIND` with a
//! discriminant value actually available; `ref` is always the id of
//! whatever thing actually carries the connection's own data — the
//! materialized edge instance for a `via`-form trigger, or the entity
//! instance itself for an `on`-form trigger, there being no separate edge
//! node in that case. See `fire_native_edge`.
//!
//! A nested create takes the plugin of its owning field's target, never
//! its parent's, since a field may point at another plugin's entity.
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
//! Note also that `has_identifier`, which `detach_owned` leans on, still
//! checks the old hardcoded `identifiers`/`Identifier` shape rather than
//! walking a general `identify` chain — it was never touched by the port
//! to the new schema, being unreachable dead code today, and needs
//! generalizing (to the same chain `schema::identify_chain` builds)
//! before `remove` actually ships.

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
/// that plugin's current schema version. Returns the created node's
/// transient Neo4j id: an ephemeral handle, not a stable address (stable
/// `_id`s arrive in phase 2, D1). The caller should have the client
/// re-fetch by identifier if `entity` carries one.
pub async fn create_instance(graph: &Graph, plugin: &PluginId, entity: &str, payload: &Json) -> Result<i64> {
    let ctx = || format!("create_instance: failed to create a new '{entity}' (plugin '{plugin}')");
    let version = schema::current_version(graph, plugin).await.with_context(ctx)?;
    create_instance_at(graph, plugin, entity, payload, version).await.with_context(ctx)
}

/// Same as `create_instance`, but against an already-resolved schema
/// `version` rather than looking up the current one again. Used both for
/// the top-level create (which resolves `current_version` once) and for
/// every nested create underneath it, each of which resolves `version`
/// from its own owning field's pinned target version rather than
/// inheriting the version passed to its parent — see the module doc.
fn create_instance_at<'a>(
    graph: &'a Graph,
    plugin: &'a PluginId,
    entity: &'a str,
    payload: &'a Json,
    version: i64,
) -> Pin<Box<dyn Future<Output = Result<i64>> + Send + 'a>> {
    Box::pin(async move {
        let ctx = || format!("create_instance_at: failed to create a new '{entity}' (plugin '{plugin}', v{version})");
        if !schema::entity_exists(graph, plugin, entity, version).await.with_context(ctx)? {
            return Err(anyhow!("create_instance_at: '{entity}' is not a known entity type").context(ctx()));
        }
        let fields = schema::entity_fields(graph, plugin, entity, version).await.with_context(ctx)?;
        create_from_fields(graph, plugin, entity, "SchemeEntity", &fields, payload, version)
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
    create_from_fields(graph, plugin, variant, "SchemeType", fields, payload, version).await.with_context(ctx)
}

async fn create_from_fields(
    graph: &Graph,
    plugin: &PluginId,
    label: &str,
    scheme_kind: &str,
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

    // A `within` field whose scope names a sibling field (rather than a
    // declared entity outright) can only be resolved once that sibling
    // has itself been linked and its id known (see `resolve_within`), so
    // every `within` field is deferred to a second pass, after every
    // other non-scalar field has run and recorded its own resolved id
    // (single-valued fields only) into `siblings`.
    let mut siblings: HashMap<String, i64> = HashMap::new();
    let mut deferred: Vec<&FieldDef> = Vec::new();

    for f in fields {
        if matches!(f.target, FieldTarget::Scalar { .. }) {
            continue;
        }
        // Derived fields are never accepted from a client payload and
        // never persisted — see the module doc's `auto`/`generate`
        // paragraph and `scheme!`'s own note on `derive(...)`.
        if f.derived.is_some() {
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

    // Triggers only ever name a declared `entity`/`edge`, never a `type`
    // variant, so there is nothing to look up when creating one of those.
    if scheme_kind == "SchemeEntity" {
        for t in schema::triggers_on_entity(graph, plugin, label, version)
            .await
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
/// linked. `create_from_fields` uses the return value to populate
/// `siblings` for any later `within` field that names this one as its
/// (sibling-scoped) owner; a `via`/`type` field never participates in
/// that and always returns an empty list.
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
            None if f.auto => {
                if f.via {
                    return Err(anyhow!(
                        "'{}' marks `auto` together with `via`; there's no way to auto-construct \
                         the target of an edge with no data, so this combination isn't supported",
                        f.name
                    ));
                }
                match &f.target {
                    FieldTarget::Type { plugin: type_plugin, name: type_name, version: field_version } => {
                        let default = schema::default_variant(graph, type_plugin, type_name, *field_version)
                            .await?
                            .ok_or_else(|| {
                                anyhow!("'{}' marks `auto`, but '{type_name}' has no default variant", f.name)
                            })?;
                        Cow::Owned(json!(default))
                    }
                    _ => Cow::Owned(json!({})),
                }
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

/// Builds the literal `{name1:$p0, name2:$p1, ...}` property-map clause for
/// an entity/variant's scalar fields, plus the parameters to bind. Field
/// names come from the live schema; each is passed through `quote_name`
/// before being spliced into the map, so a name that doesn't lex as a bare
/// word (a space, a reserved word, ...) still produces valid Cypher rather
/// than silently mismatching or failing to parse.
///
/// A scalar field absent from the payload is filled in by `generate`, if
/// the field carries one, before falling back to the ordinary
/// required/optional handling — `auto` never applies here (a scalar has
/// no fields of its own to build; `scheme!` itself panics at generation
/// time on `auto` paired with a scalar target).
fn scalar_props_clause(
    fields: &[FieldDef],
    payload: &Map<String, Json>,
) -> Result<(String, Vec<(String, PropertyValue)>)> {
    let mut parts = Vec::new();
    let mut params = Vec::new();
    let mut i = 0usize;
    for f in fields.iter() {
        // A derived field is never accepted from a client payload — it
        // isn't stored at all, so there's nothing here to set even on
        // the rare derived field that happens to target a scalar.
        if f.derived.is_some() {
            continue;
        }
        let format = match &f.target {
            FieldTarget::Scalar { format, .. } => format,
            _ => continue,
        };
        let value = match payload.get(&f.name) {
            Some(v) => {
                if is_date_format(format) {
                    PropertyValue::String(
                        schema::validate_date(v)
                            .with_context(|| format!("scalar_props_clause: '{}' is not a valid date", f.name))?,
                    )
                } else {
                    json_to_property(v)
                        .with_context(|| format!("scalar_props_clause: '{}' has an invalid value", f.name))?
                }
            }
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

fn is_date_format(format: &str) -> bool {
    matches!(format, "stemma-date" | "date")
}

/// Registry of scalar-value generators, dispatched by the name a schema
/// field names in `generate("name")`. Adding a new one is exactly one
/// match arm here — nothing else in this module needs to know it exists.
fn run_generator(name: &str) -> Result<PropertyValue> {
    match name {
        "uuid" => Ok(PropertyValue::String(format!("urn:uuid:{}", Uuid::new_v4()))),
        other => Err(anyhow!("run_generator: unknown generator '{other}'")),
    }
}

/// Creates the bare node for `label` with its scalar properties, plus
/// `scheme` and `plugin` properties recording which schema it was
/// created under. There is deliberately no edge to the schema graph — see
/// the module doc.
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
/// creating inline where the field's shape calls for it. Returns the
/// linked ids in order. `version` is the version this field's target is
/// pinned to — the version any inline-created target should be stamped
/// with.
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

/// A `via Edge` field: materializes the edge as its own instance (so its own
/// fields — themselves possibly refs — reuse this same machinery), links
/// `owner -[:HAS_VALUE {name}]-> edge`, then `edge -[:HAS_TARGET]-> target`.
/// `edge_version` is the version this field pins the edge entity to; the
/// edge instance is stamped with it. The via target's own pinned version
/// (read from `schema::via_target`, which may differ from `edge_version`)
/// is what any inline-created target is stamped with instead. The via
/// target is always resolved as a reference (`resolve_ref`) regardless of
/// `def.is_ref` — `via` describes the *edge*'s own ownership by its
/// field, not the target's, and a via target has always meant "an
/// existing, independently-modeled thing", never something this edge
/// owns.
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
        let target = schema::via_target(graph, edge_plugin, edge_entity, edge_version).await.with_context(ctx)?;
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

/// A `type`-valued field: a bare string selects a unit variant (a plain tag
/// property); an object `{"variant": "...", "payload": {...}}` creates a
/// `:Value` node for a payload variant. `version` is the version this
/// field pins its `Type` group to — used both to validate the requested
/// variant exists there and to stamp any created `:Value` node.
fn link_type_value<'a>(
    graph: &'a Graph,
    owner_id: i64,
    def: &'a FieldDef,
    type_plugin: &'a PluginId,
    type_name: &'a str,
    version: i64,
    value: &'a Json,
) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>> {
    let _ = type_name; // kept for signature/context symmetry with the field def
    Box::pin(async move {
        let items = as_items(&def.name, def.many, value)?;
        for item in items {
            let (variant, payload) = parse_type_value(&def.name, item)?;
            let ctx = || format!("link_type_value: failed to set '{}' to '{variant}'", def.name);
            match schema::variant_fields(graph, type_plugin, &variant, version).await.with_context(ctx)? {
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

/// An owned (non-`ref`) field: the container has sole responsibility for
/// the instance's lifecycle, so there is no `{"identifier": ...}` form —
/// only an inline create, given either as `{"create": {...}}` or, for
/// convenience, as a bare object taken directly as the create body.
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

/// A `ref` field's value is either `{"identifier": "..."}` (link an
/// existing, identifiable instance, found via its `identify` chain),
/// `{"create": {...}}` (create one inline), or — for a non-identifiable
/// target, where `identifier` was never a valid form anyway — a bare
/// object, treated as an implicit `create` body. Any inline-created
/// instance is stamped with `version` — the version `entity` is pinned
/// to by the field being resolved, not any ambient "current" version.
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
        } else if !schema::is_identifiable(graph, plugin, entity, version)
            .await
            .with_context(|| format!("resolve_ref: failed to check '{entity}'"))?
        {
            // Non-identifiable target: there's no valid 'identifier' form
            // for it, so treat the bare object as the create body directly.
            create_instance_at(graph, plugin, entity, value, version)
                .await
                .with_context(|| format!("resolve_ref: failed to create '{entity}'"))
        } else {
            Err(anyhow!("resolve_ref: '{entity}' needs either an 'identifier' or a 'create' payload"))
        }
    })
}

/// A `ref within Owner.list` field: the target must already be a member
/// of the owner's list — never created inline, and never looked up
/// schema-wide the way a plain `ref` is. `within.scope` may name either:
///
/// - a declared entity outright (`Artifact.media`) — the owner instance
///   is left undetermined: any node reachable as *some* instance of that
///   entity's `list`, and matching the target's own `identify` chain, is
///   accepted;
/// - a sibling field of the entity being created (`artifact.media`) —
///   the owner instance is exactly whatever that sibling field resolved
///   to on *this* create, found in `siblings` (populated by
///   `create_from_fields` from an earlier, non-deferred pass over this
///   same entity's other fields; a `within` field is always processed
///   after every field that isn't one). If `siblings` has nothing under
///   that name — most notably when patching an *existing* instance via
///   `apply_patch`, which has no such sibling map to offer — this is a
///   clear error rather than a silent mis-scope: sibling-scoped `within`
///   is only supported at create time today.
///
/// Which of the two `within.scope` is decided by asking the schema
/// itself (`schema::entity_exists`) rather than by casing convention,
/// since the macro doesn't camelCase `withinScope` the way it does every
/// other stored field name.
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
        anyhow!(
            "'{entity}' is restricted by `within` and can only be linked by 'identifier', not created"
        )
        .context(ctx())
    })?;
    let candidate_id = schema::resolve(graph, plugin, entity, identifier).await.with_context(ctx)?.id;

    let is_entity_scope = schema::entity_exists(graph, plugin, &within.scope, version).await.with_context(ctx)?;

    let (cy, owner_id): (String, Option<i64>) = if is_entity_scope {
        (
            format!(
                "MATCH (owner:{} {{plugin:$plugin}})-[:HAS_VALUE {{name:$list}}]->(candidate) WHERE id(candidate)=$candidate RETURN candidate",
                quote_name(&within.scope)
            ),
            None,
        )
    } else {
        let camel_scope = to_camel_case_simple(&within.scope);
        let owner_id = *siblings.get(&camel_scope).ok_or_else(|| {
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

/// A best-effort mirror of `scheme!`'s own `to_camel_case`, used only to
/// match a `within` scope naming a snake_case sibling field against
/// `FieldDef::name`'s camelCase wire form — the macro camelCases every
/// other stored field name but leaves `withinScope` exactly as written,
/// so this reconstructs the same transform on the read side rather than
/// relying on the macro to have done it.
fn to_camel_case_simple(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    for (i, part) in s.split('_').enumerate() {
        if part.is_empty() {
            continue;
        }
        if i == 0 {
            result.push_str(&part.to_lowercase());
        } else {
            let mut chars = part.chars();
            if let Some(first) = chars.next() {
                result.extend(first.to_uppercase());
                result.push_str(chars.as_str());
            }
        }
    }
    result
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

/// The one shared shape every native trigger edge is written in:
/// `(from)-[:LABEL {type?: kind, ref: reference_id}]->(to)`. `label` is
/// schema-derived and spliced via `quote_name`; `kind` and `reference_id`
/// are always bound as params. See the module doc for what `reference_id`
/// means for each trigger shape.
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

/// Looks up and fires the `via`-form trigger (if any) declared for
/// `edge_entity` — see `scheme!`'s own `trigger LABEL via EdgeName`.
/// `reference_id` is `edge_id`: the materialized via-edge instance is
/// what actually carries this connection's own data, so it's what a
/// consumer walking the native edge back would want to land on.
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
    let Some(trigger) = schema::trigger_for_edge(graph, plugin, edge_entity, version)
        .await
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

/// Fires one `on`-form trigger already found for the entity currently
/// being created — see `schema::triggers_on_entity`, called once per
/// create in `create_from_fields` rather than once per trigger, so this
/// takes the already-resolved `OnTriggerFields` instead of looking it up
/// again. `reference_id` is `node_id`: there is no separate edge instance
/// for an `on`-form trigger, so the entity instance itself is what
/// carries the connection.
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
/// trigger names one at all (`kind_property`). Absent when the trigger
/// has no `HAS_KIND`, or has one with no field to read it from — either
/// way there's nothing to extract, so the native edge fires without a
/// `type`. Present but unreadable (the named property isn't a string on
/// `body`) is an error: the trigger clearly expects a discriminant here.
fn extract_kind(trigger: &schema::TriggerInfo, body: &Json) -> Result<Option<String>> {
    match &trigger.kind_property {
        None => Ok(None),
        Some(prop) => {
            let value = body.get(prop).and_then(|v| v.as_str()).ok_or_else(|| {
                anyhow!("'{}' needs '{prop}' to fire its '{}' trigger", trigger.label, trigger.label)
            })?;
            Ok(Some(value.to_string()))
        }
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
///
/// A `within` field's `add` only supports the capitalized/entity-scope
/// form here — the lowercase/sibling-scope form needs a same-create
/// sibling id that an update, patching one field of an *existing* owner,
/// has no equivalent of. See `resolve_within`.
pub async fn apply_patch(graph: &Graph, owner_id: i64, def: &FieldDef, patch: &FieldPatch) -> Result<PatchOutcome> {
    let ctx = || format!("apply_patch: failed to update '{}'", def.name);

    if def.derived.is_some() {
        return Err(anyhow!(
            "apply_patch: '{}' is derived and read-only — it can't be patched",
            def.name
        ));
    }

    let no_siblings: HashMap<String, i64> = HashMap::new();

    let one = |item: &Json| -> Json { if def.many { json!([item]) } else { item.clone() } };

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

        FieldTarget::Entity { plugin: target_plugin, name: target_entity, version: field_version } => {
            for item in &patch.add {
                link_ref(graph, owner_id, def, target_plugin, target_entity, *field_version, &one(item), &no_siblings)
                    .await
                    .with_context(ctx)?;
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
                match check_staleness(graph, target_plugin, target_entity, *field_version, ref_id, "SchemeEntity")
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

        FieldTarget::Type { plugin: type_plugin, name: type_name, version: field_version } => {
            for item in &patch.add {
                link_type_value(graph, owner_id, def, type_plugin, type_name, *field_version, &one(item))
                    .await
                    .with_context(ctx)?;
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
                match check_staleness(graph, type_plugin, &variant, *field_version, ref_id, "SchemeType")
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

/// Compares `node_id`'s own recorded `(plugin, scheme)` against
/// `(expected_plugin, expected_version)` (the identity the *owner's
/// current field* pins `type_name` to). Equal ->
/// `Fresh`, nothing further to do. Different -> `Stale`, carrying a fully
/// built `PatchOutcome::NeedsMigration` (old schema, current scalar
/// values shaped by the old schema, and the new schema), so the caller can
/// just propagate it straight back out without building it twice.
async fn check_staleness(
    graph: &Graph,
    expected_plugin: &PluginId,
    type_name: &str,
    expected_version: i64,
    node_id: i64,
    scheme_kind: &str,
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

    let old_fields = load_fields_for(graph, &actual_plugin, scheme_kind, type_name, actual_version)
        .await
        .with_context(|| format!("check_staleness: failed to read the fields of '{type_name}' (v{actual_version})"))?;
    let new_fields = load_fields_for(graph, expected_plugin, scheme_kind, type_name, expected_version)
        .await
        .with_context(|| format!("check_staleness: failed to read the fields of '{type_name}' (v{expected_version})"))?;

    Ok(Staleness::Stale(PatchOutcome::NeedsMigration {
        old_schema: schema_snapshot_json(actual_version, &old_fields),
        current_values: current_values_json(&node, &old_fields),
        new_schema: schema_snapshot_json(expected_version, &new_fields),
    }))
}

async fn load_fields_for(
    graph: &Graph,
    plugin: &PluginId,
    scheme_kind: &str,
    type_name: &str,
    version: i64,
) -> Result<Vec<FieldDef>> {
    if scheme_kind == "SchemeEntity" {
        schema::entity_fields(graph, plugin, type_name, version).await
    } else {
        Ok(schema::variant_fields(graph, plugin, type_name, version).await?.unwrap_or_default())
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
        FieldTarget::Scalar { plugin, format } => json!({
            "name": def.name,
            "kind": "scalar",
            "plugin": plugin,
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

/// Scalar-only in-place update, resolved against `node_id`'s *own*
/// `plugin` and `scheme` properties — not the current schema version — since an existing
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
    let (plugin, version) = node_identity(graph, node_id).await.with_context(ctx)?;
    let fields = load_fields_for(graph, &plugin, scheme_kind, type_name, version).await.with_context(ctx)?;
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
            FieldTarget::Scalar { format, .. } => {
                let prop = if is_date_format(format) {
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

/// Reads back the plugin and `scheme` version an existing instance was
/// created under, so its fields can be looked up against the schema it
/// actually conforms to rather than whatever happens to be current now.
async fn node_identity(graph: &Graph, node_id: i64) -> Result<(PluginId, i64)> {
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
/// `HAS_VALUE`/`HAS_TARGET` out of `node_id`, recurses into any child
/// that itself carries no identity, then detaches and deletes `node_id`.
/// Never descends into (or deletes) anything identifiable — the edge to
/// it is dropped by the caller, the identifiable node itself is left
/// alone.
///
/// Currently unused: `remove` isn't wired up yet (see the module-level
/// `TODO(remove)`), but this is the teardown it will need, so it's kept
/// here rather than deleted. See also the module-level note on
/// `has_identifier`, below, which this leans on and which still needs
/// generalizing to the new `identify`-chain model before `remove` ships.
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

/// Still checks the old, hardcoded `identifiers`/`Identifier` shape —
/// see the module-level `TODO(remove)`. Not exercised today since
/// `detach_owned` is itself dead code.
#[allow(dead_code)]
async fn has_identifier(graph: &Graph, node_id: i64) -> Result<bool> {
    let cy = "MATCH (n)-[:HAS_VALUE {name:'identifiers'}]->(:Identifier) WHERE id(n)=$id RETURN n LIMIT 1";
    let q = query!(cy.to_string()).param("id", PropertyValue::Integer(node_id));
    let result = execute(graph, &q).await.context("[has_identifier]")?;
    Ok(!result.nodes_for("n").is_empty())
}