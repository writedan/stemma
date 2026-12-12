/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Schema lookups against the live `SchemeEntity`/`SchemeType`/`SchemeScalar` graph.
//!
//! The schema itself is versioned: a schema edit publishes a fresh set of
//! `SchemeEntity`/`SchemeType`/`SchemeScalar` nodes stamped with a new
//! `scheme` integer, rather than mutating the previous version's nodes in
//! place. This lets instances (see `objects.rs`) stay pinned to whichever
//! version they were created under, even after later, possibly-breaking
//! schema edits — every lookup here is therefore keyed by `{name,
//! scheme:$version}`, never by name alone. Callers creating brand-new
//! top-level instances should look up `current_version` once and thread
//! it through; callers reading or editing an *existing* instance should
//! read that instance's own `scheme` property and look its fields up
//! under that version instead.
//!
//! **Plugin scoping.** Every one of those three schema-node kinds is
//! additionally scoped by `plugin` (see `PluginId`, below): a raw Neo4j
//! label is shared across plugins (two plugins may declare an entity
//! both named `Person`), so `(plugin, name, scheme)` — not `(name,
//! scheme)` — is the real identity of a schema node, and every lookup in
//! this module takes a `plugin` argument accordingly. This applies
//! equally to `SchemeScalar`: a scalar is exactly as much a per-plugin,
//! versioned schema artifact as an entity or type is, and two plugins
//! declaring a same-named scalar (`LanguageTag`, say) must never be
//! conflated into the same node, or one plugin's redefinition of a
//! shared-looking name could silently corrupt another's.
//!
//! For now `scheme!` always publishes version 1, under a single
//! bootstrapping plugin identity; schema *editing*, and installation of
//! a second, real plugin, land later. Everything below is already
//! written against the general "N plugins, N versions" model rather than
//! hardcoding either, so that later work is additive rather than a
//! rewrite.
//!
//! A `HAS_FIELD` edge points at one specific, versioned, plugin-owned
//! `SchemeEntity`/`SchemeType`/`SchemeScalar` node, and that node already
//! carries its own `plugin`/`scheme` properties — so "which plugin and
//! version does this field pin its target to" is just that target node's
//! own `plugin`/`scheme`, not something that needs its own edge property.
//! `FieldTarget::Entity`/`Type`/`Scalar` all carry that identity alongside
//! whatever else they need, for exactly this reason: a field on an *old*
//! owner (e.g. `Person` v3's `name` field) can pin a target version older
//! than whatever the schema's current version now is, and callers
//! creating or resolving that field's value must create/resolve against
//! the pinned identity, not the current one.
//!
//! There is no more `inherit`/`IS_A` in the grammar: a field's target is
//! resolved by name alone, and an instance's identity is instead found by
//! walking whichever field(s) are marked `identify`, down to a terminal
//! scalar value — see `resolve` and `identify_chain`, below.

use anyhow::{anyhow, Context, Result};
use neo4rs::Graph;
use query_builder::neo4rs::execute;
use query_builder::{query, quote_name, values::{Node, PropertyValue, RowValue}};
use std::collections::HashMap;
use serde::{Deserialize, Serialize};
use stemma_date::DateRepr;
use serde_json::Value as Json;

/// Identifies which plugin's schema/instances a lookup is scoped to.
/// Newtyped specifically so its internal representation — a bare GitHub
/// URL string today, per the plugin-identity design (§1) — can change (a
/// private per-user id shape, later; something else entirely after that)
/// without every call site's signature changing along with it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PluginId(String);

impl PluginId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The single bootstrapping plugin identity used until real plugin
    /// installation exists. Every route and call site goes through this
    /// rather than hardcoding the string "core" directly, so that
    /// removing this function later, once installation is real, is a
    /// one-line audit of its call sites rather than a text search.
    pub fn core() -> Self {
        Self("core".to_string())
    }
}

impl std::fmt::Display for PluginId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

// A bare wire string maps straight to/from the newtype, with no format
// validation yet — what a "local"/private plugin id looks like, as
// opposed to a public GitHub URL, is still an open question upstream of
// this module, so this stays deliberately permissive until that's settled.
impl<'de> Deserialize<'de> for PluginId {
    fn deserialize<D>(d: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        Ok(PluginId(String::deserialize(d)?))
    }
}

impl Serialize for PluginId {
    fn serialize<S>(&self, s: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        self.0.serialize(s)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldTarget {
    Entity { plugin: PluginId, name: String, version: i64 },
    Type { plugin: PluginId, name: String, version: i64 },
    /// A declared scalar. `plugin` names whichever plugin declared it —
    /// see the module doc's note on why a scalar needs this exactly as
    /// much as an entity or type does. `format` is the scalar's own
    /// `format` string (`"date"`, `"uri"`, ...), which a client or server
    /// may consult when it wants to validate or render the field's value.
    Scalar { plugin: PluginId, format: String },
}

/// A `ref within Owner.list` restriction on a field. `scope` is exactly
/// the text the schema author wrote before the `.` — either a declared
/// entity's name, or a sibling field's own (snake_case) name; which of
/// the two it is isn't decided here, but at the point something actually
/// resolves against it (see `objects.rs::resolve_within`), since telling
/// them apart needs a runtime schema lookup (is `scope` a known entity?).
/// `list` is the camelCase wire name of the owner's list field this one
/// is restricted to membership in.
#[derive(Debug, Clone)]
pub struct WithinRef {
    pub scope: String,
    pub list: String,
}

#[derive(Debug, Clone)]
pub struct FieldDef {
    pub name: String,
    pub target: FieldTarget,
    pub many: bool,
    pub optional: bool,
    pub via: bool,
    /// This is the one field, at most, through which an instance of the
    /// owning entity/edge is looked up by identity. See `identify_chain`.
    pub identify: bool,
    /// A value absent from the client's create payload is not an error
    /// for this field: it is instead filled in by constructing the
    /// target with no data from the caller — see `scheme!`'s own `auto`,
    /// and `objects.rs`'s handling of it.
    pub auto: bool,
    /// This is the field that discriminates what an edge instance
    /// represents (only ever true on one field of an `edge`'s own body).
    pub kind: bool,
    /// Not owned by its container: the client may link an existing,
    /// identifiable instance (by `{"identifier": ...}`, resolved via the
    /// target's own `identify` chain) or supply `{"create": {...}}` to
    /// make a fresh one. `is_ref == false` means the field is owned
    /// instead — the container has sole responsibility for the
    /// instance's lifecycle, and only an inline create is legal.
    pub is_ref: bool,
    /// Present only alongside `is_ref`: narrows which existing instances
    /// this field may resolve against — see `scheme!`'s own
    /// `within Owner.list`.
    pub within: Option<WithinRef>,
    /// Present only on a scalar field: the name of the generator that
    /// fills in a value absent from the client's payload — see
    /// `scheme!`'s own `generate("name")`, and `objects.rs::run_generator`.
    pub generate: Option<String>,
    /// Present only on a derived field: the flat, human-legible summary
    /// of the `derive(...)` path this field is computed from (a forward
    /// hop is a camelCase field name, an inverse hop is
    /// `^Entity.fieldName`). A derived field is never accepted from, or
    /// required in, a create/update payload — callers should skip it
    /// entirely rather than trying to resolve or validate it.
    pub derived: Option<Vec<String>>,
}

/// The plugin, name, and pinned schema version of a `via` field's
/// ultimate target (what a `HAS_TARGET` edge, from the edge entity,
/// points at). Returned as a struct rather than a bare `String` because
/// the target may be pinned to a different plugin and/or version than
/// the edge entity itself — callers resolving or creating the target
/// must use `plugin`/`version` here, not the edge's own.
#[derive(Debug, Clone)]
pub struct ViaTarget {
    pub plugin: PluginId,
    pub name: String,
    pub version: i64,
}

/// A trigger found on the schema graph, as read back for firing purposes:
/// its native-edge label, and, if it carries a `HAS_KIND`, the camelCase
/// name of the field a caller should read the discriminant value from.
/// `kind_property` is `None` both when the trigger has no `HAS_KIND` at
/// all, and when it has one but no field on the owning side happens to
/// hold that type (see `scheme!`'s own note on the `on`-form's bare
/// `(kind = TypeName)`) — either way, there is nothing to extract a
/// discriminant value from, so the two cases are handled identically by
/// callers: fire the native edge without a `type` property.
#[derive(Debug, Clone)]
pub struct TriggerInfo {
    pub label: String,
    pub kind_property: Option<String>,
}

/// One `on`-form trigger declared directly on some entity, together with
/// the pair of fields it connects — see `triggers_on_entity`.
#[derive(Debug, Clone)]
pub struct OnTriggerFields {
    pub from_field: String,
    pub to_field: String,
    pub info: TriggerInfo,
}

/// The current (highest published) schema version for `plugin`. New
/// top-level instances of `plugin`'s entities are always created against
/// this; existing instances, and any field whose target is pinned to an
/// older version, are read/created against that pinned version instead —
/// see the module doc.
///
/// Assumes a schema publish stamps every `SchemeEntity`/`SchemeType`
/// node it writes with the same `scheme` value, so the max over either
/// label agrees; we only need to check one.
pub async fn current_version(graph: &Graph, plugin: &PluginId) -> Result<i64> {
    let ctx = || format!("current_version: failed to determine the current schema version for '{plugin}'");
    let q = query!("MATCH (s:SchemeEntity {plugin:$plugin}) RETURN max(s.scheme) AS v")
        .param("plugin", PropertyValue::String(plugin.as_str().to_string()));
    let result = execute(graph, &q).await.with_context(ctx)?;
    result
        .rows
        .into_iter()
        .next()
        .and_then(|r| match r.columns.get("v") {
            Some(RowValue::Scalar(PropertyValue::Integer(v))) => Some(*v),
            _ => None,
        })
        .ok_or_else(|| anyhow!("current_version: no schema has been published yet for '{plugin}'").context(ctx()))
}

pub async fn entity_exists(graph: &Graph, plugin: &PluginId, name: &str, version: i64) -> Result<bool> {
    let ctx = || format!("entity_exists: failed to check whether '{name}' is a known entity (plugin '{plugin}', v{version})");
    let q = query!("MATCH (e:SchemeEntity {name:$name, scheme:$scheme, plugin:$plugin}) RETURN e")
        .param("name", PropertyValue::String(name.to_string()))
        .param("scheme", PropertyValue::Integer(version))
        .param("plugin", PropertyValue::String(plugin.as_str().to_string()));
    let result = execute(graph, &q).await.with_context(ctx)?;
    Ok(!result.nodes_for("e").is_empty())
}

/// Whether `entity` carries an `identify`-marked field under
/// `(plugin, version)` (i.e. can be referenced by `{"identifier": "..."}`
/// rather than only inline `{"create": {...}}`). Note this only makes
/// sense for entities — variants (`SchemeType`) never carry `identify`
/// and are never identifiable.
pub async fn is_identifiable(graph: &Graph, plugin: &PluginId, entity: &str, version: i64) -> Result<bool> {
    let ctx = || format!("is_identifiable: failed to check whether '{entity}' is identifiable (plugin '{plugin}', v{version})");
    let fields = entity_fields(graph, plugin, entity, version).await.with_context(ctx)?;
    Ok(fields.iter().any(|f| f.identify))
}

pub async fn entity_fields(graph: &Graph, plugin: &PluginId, name: &str, version: i64) -> Result<Vec<FieldDef>> {
    load_fields(graph, plugin, "SchemeEntity", name, version)
        .await
        .with_context(|| format!("entity_fields: failed to read the fields of '{name}' (plugin '{plugin}', v{version})"))
}

pub async fn variant_fields(graph: &Graph, plugin: &PluginId, name: &str, version: i64) -> Result<Option<Vec<FieldDef>>> {
    let ctx = || format!("variant_fields: failed to read the fields of '{name}' (plugin '{plugin}', v{version})");
    let exists_q = query!("MATCH (t:SchemeType {name:$name, scheme:$scheme, plugin:$plugin}) RETURN t")
        .param("name", PropertyValue::String(name.to_string()))
        .param("scheme", PropertyValue::Integer(version))
        .param("plugin", PropertyValue::String(plugin.as_str().to_string()));
    let exists = execute(graph, &exists_q).await.with_context(ctx)?;
    if exists.nodes_for("t").is_empty() {
        return Err(anyhow!("'{name}' is not a known type or variant").context(ctx()));
    }
    let fields = load_fields(graph, plugin, "SchemeType", name, version).await.with_context(ctx)?;
    Ok(if fields.is_empty() { None } else { Some(fields) })
}

/// The plugin, name, and pinned version of a `via` edge entity's
/// `HAS_TARGET`, at the edge entity's own `(plugin, version)`. The
/// returned `ViaTarget`'s own plugin/version are read off the target
/// node itself, which may differ from the edge's — callers must
/// resolve/create the target against `ViaTarget::plugin`/`::version`,
/// not the edge's.
pub async fn via_target(graph: &Graph, plugin: &PluginId, edge_entity: &str, version: i64) -> Result<ViaTarget> {
    let ctx = || format!("via_target: failed to find the target of '{edge_entity}' (plugin '{plugin}', v{version})");
    let q = query!(
        "MATCH (e:SchemeEntity {name:$name, scheme:$scheme, plugin:$plugin})-[:HAS_TARGET]->(t) \
         RETURN t.name AS name, t.scheme AS scheme, t.plugin AS plugin"
    )
    .param("name", PropertyValue::String(edge_entity.to_string()))
    .param("scheme", PropertyValue::Integer(version))
    .param("plugin", PropertyValue::String(plugin.as_str().to_string()));
    let result = execute(graph, &q).await.with_context(ctx)?;
    let row = result.rows.into_iter().next().ok_or_else(|| {
        anyhow!("'{edge_entity}' is not set up correctly in the schema").context(ctx())
    })?;
    Ok(ViaTarget {
        plugin: PluginId::new(column_string(&row.columns, "plugin").with_context(ctx)?),
        name: column_string(&row.columns, "name").with_context(ctx)?,
        version: column_int(&row.columns, "scheme").with_context(ctx)?,
    })
}

/// The trigger, if any, declared `via` this edge entity — see `scheme!`'s
/// own `trigger LABEL via EdgeName` form. An edge may be named by at most
/// one trigger (enforced at generation time), so there is at most one
/// result.
pub async fn trigger_for_edge(graph: &Graph, plugin: &PluginId, edge_entity: &str, version: i64) -> Result<Option<TriggerInfo>> {
    let ctx = || format!("trigger_for_edge: failed to look up the trigger on '{edge_entity}' (plugin '{plugin}', v{version})");
    let q = query!(
        "MATCH (t:SchemeTrigger {scheme:$scheme, plugin:$plugin})-[:ON_EDGE]->(:SchemeEntity {name:$name, scheme:$scheme, plugin:$plugin}) \
         OPTIONAL MATCH (t)-[k:HAS_KIND]->() \
         RETURN t.name AS label, k.property AS kindProperty"
    )
    .param("name", PropertyValue::String(edge_entity.to_string()))
    .param("scheme", PropertyValue::Integer(version))
    .param("plugin", PropertyValue::String(plugin.as_str().to_string()));
    let result = execute(graph, &q).await.with_context(ctx)?;
    Ok(result.rows.into_iter().next().map(|r| TriggerInfo {
        label: column_string(&r.columns, "label").unwrap_or_default(),
        kind_property: column_string(&r.columns, "kindProperty").ok(),
    }))
}

/// Every `on`-form trigger declared directly on `entity` — see `scheme!`'s
/// own `trigger LABEL on Entity from field1 to field2` form. Unlike
/// `trigger_for_edge` (which a caller already knows the one edge it
/// cares about for), a caller creating a fresh `entity` instance doesn't
/// yet know which field pairs might be triggers, so this returns all of
/// them, each with its own field pair.
pub async fn triggers_on_entity(graph: &Graph, plugin: &PluginId, entity: &str, version: i64) -> Result<Vec<OnTriggerFields>> {
    let ctx = || format!("triggers_on_entity: failed to look up triggers on '{entity}' (plugin '{plugin}', v{version})");
    let q = query!(
        "MATCH (t:SchemeTrigger {scheme:$scheme, plugin:$plugin, entity:$entity})-[fr:FROM]->(), (t)-[tg:TO]->() \
         OPTIONAL MATCH (t)-[k:HAS_KIND]->() \
         RETURN t.name AS label, fr.field AS fromField, tg.field AS toField, k.property AS kindProperty"
    )
    .param("entity", PropertyValue::String(entity.to_string()))
    .param("scheme", PropertyValue::Integer(version))
    .param("plugin", PropertyValue::String(plugin.as_str().to_string()));
    let result = execute(graph, &q).await.with_context(ctx)?;
    result
        .rows
        .into_iter()
        .map(|r| {
            Ok(OnTriggerFields {
                from_field: column_string(&r.columns, "fromField")?,
                to_field: column_string(&r.columns, "toField")?,
                info: TriggerInfo {
                    label: column_string(&r.columns, "label")?,
                    kind_property: column_string(&r.columns, "kindProperty").ok(),
                },
            })
        })
        .collect::<Result<Vec<_>>>()
        .with_context(ctx)
}

/// The name of the variant marked `default` directly under `type_name`
/// (within `plugin`) — the same `default`-marked `HAS_TYPE` edge the
/// macro's own `is_auto_generatable` relies on at generation time to
/// prove an `auto` field is buildable, read back here at *runtime* so an
/// `auto`-filled `type`-valued field actually knows which variant to
/// construct.
pub async fn default_variant(graph: &Graph, plugin: &PluginId, type_name: &str, version: i64) -> Result<Option<String>> {
    let ctx = || format!("default_variant: failed to find the default variant of '{type_name}' (plugin '{plugin}', v{version})");
    let q = query!(
        "MATCH (:SchemeType {name:$name, scheme:$scheme, plugin:$plugin})-[:HAS_TYPE {default:true}]->(v) RETURN v.name AS name"
    )
    .param("name", PropertyValue::String(type_name.to_string()))
    .param("scheme", PropertyValue::Integer(version))
    .param("plugin", PropertyValue::String(plugin.as_str().to_string()));
    let result = execute(graph, &q).await.with_context(ctx)?;
    result
        .rows
        .into_iter()
        .next()
        .map(|r| column_string(&r.columns, "name"))
        .transpose()
        .with_context(ctx)
}

/// `owner_label` is always one of the two literals passed by
/// `entity_fields`/`variant_fields` below, never client input — spliced via
/// `quote_name` anyway, since a label position accepts any name and this
/// keeps every splice point in the module following the same rule.
async fn load_fields(graph: &Graph, plugin: &PluginId, owner_label: &str, name: &str, version: i64) -> Result<Vec<FieldDef>> {
    let ctx = || format!("load_fields: failed to read the fields of '{name}' (plugin '{plugin}', v{version})");
    let cy = format!(
        "MATCH (owner:{} {{name:$name, scheme:$scheme, plugin:$plugin}})-[r:HAS_FIELD]->(target) \
         RETURN r.name AS fieldName, r.cardinality AS cardinality, r.optional AS optional, \
                r.via AS via, r.identify AS identify, r.auto AS auto, r.kind AS kind, \
                r.ref AS isRef, r.within AS within, r.withinScope AS withinScope, \
                r.withinList AS withinList, r.generate AS generate, r.derived AS derived, \
                r.path AS path, labels(target) AS targetLabels, target.name AS targetName, \
                target.format AS targetFormat, target.scheme AS targetScheme, target.plugin AS targetPlugin",
        quote_name(owner_label)
    );
    let q = query!(cy)
        .param("name", PropertyValue::String(name.to_string()))
        .param("scheme", PropertyValue::Integer(version))
        .param("plugin", PropertyValue::String(plugin.as_str().to_string()));
    let result = execute(graph, &q).await.with_context(ctx)?;

    let mut fields = Vec::new();
    for row in result.rows {
        fields.push(field_from_row(&row.columns).with_context(ctx)?);
    }
    Ok(fields)
}

fn bool_col(cols: &HashMap<String, RowValue>, key: &str) -> bool {
    matches!(cols.get(key), Some(RowValue::Scalar(PropertyValue::Boolean(true))))
}

fn field_from_row(cols: &HashMap<String, RowValue>) -> Result<FieldDef> {
    let name = column_string(cols, "fieldName")?;
    let cardinality = column_string(cols, "cardinality").unwrap_or_else(|_| "one".into());
    let optional = bool_col(cols, "optional");
    let via = bool_col(cols, "via");
    let identify = bool_col(cols, "identify");
    let auto = bool_col(cols, "auto");
    let kind = bool_col(cols, "kind");
    let is_ref = bool_col(cols, "isRef");
    let generate = column_string(cols, "generate").ok();

    let within = if bool_col(cols, "within") {
        Some(WithinRef {
            scope: column_string(cols, "withinScope")?,
            list: column_string(cols, "withinList")?,
        })
    } else {
        None
    };

    let derived = if bool_col(cols, "derived") {
        Some(match cols.get("path") {
            Some(RowValue::Scalar(PropertyValue::StringArray(a))) => a.clone(),
            _ => Vec::new(),
        })
    } else {
        None
    };

    let target_labels: Vec<String> = match cols.get("targetLabels") {
        Some(RowValue::Scalar(PropertyValue::StringArray(a))) => a.clone(),
        _ => vec![],
    };
    let target_name = column_string(cols, "targetName").ok();
    let target_format = column_string(cols, "targetFormat").ok();
    let target_plugin = column_string(cols, "targetPlugin").ok();

    let target = if target_labels.iter().any(|l| l == "SchemeEntity") {
        FieldTarget::Entity {
            plugin: PluginId::new(
                target_plugin.ok_or_else(|| anyhow!("field_from_row: an entity target is missing its plugin"))?,
            ),
            name: target_name.ok_or_else(|| anyhow!("field_from_row: an entity target is missing its name"))?,
            version: column_int(cols, "targetScheme")
                .with_context(|| "field_from_row: an entity target is missing its schema version".to_string())?,
        }
    } else if target_labels.iter().any(|l| l == "SchemeType") {
        FieldTarget::Type {
            plugin: PluginId::new(
                target_plugin.ok_or_else(|| anyhow!("field_from_row: a type target is missing its plugin"))?,
            ),
            name: target_name.ok_or_else(|| anyhow!("field_from_row: a type target is missing its name"))?,
            version: column_int(cols, "targetScheme")
                .with_context(|| "field_from_row: a type target is missing its schema version".to_string())?,
        }
    } else {
        // Neither SchemeEntity nor SchemeType among the target's labels
        // means this is a SchemeScalar node — itself a per-plugin,
        // per-version schema artifact exactly like an entity or type
        // (see the module doc), so its `plugin` is required here too,
        // not just its `format`.
        FieldTarget::Scalar {
            plugin: PluginId::new(
                target_plugin.ok_or_else(|| anyhow!("field_from_row: a scalar target is missing its plugin"))?,
            ),
            format: target_format.or(target_name).unwrap_or_default(),
        }
    };

    Ok(FieldDef {
        name,
        target,
        many: cardinality == "many",
        optional,
        via,
        identify,
        auto,
        kind,
        is_ref,
        within,
        generate,
        derived,
    })
}

fn column_string(cols: &HashMap<String, RowValue>, key: &str) -> Result<String> {
    match cols.get(key) {
        Some(RowValue::Scalar(PropertyValue::String(s))) => Ok(s.clone()),
        _ => Err(anyhow!("column_string: expected '{key}' to be text")),
    }
}

fn column_int(cols: &HashMap<String, RowValue>, key: &str) -> Result<i64> {
    match cols.get(key) {
        Some(RowValue::Scalar(PropertyValue::Integer(i))) => Ok(*i),
        _ => Err(anyhow!("column_int: expected '{key}' to be an integer")),
    }
}

/// The `identify` chain from `entity` down to the scalar that actually
/// carries its identity value — e.g. `Person.subject identify` ->
/// `Subject.identifiers identify` -> `Identifier.value identify` yields
/// `hops: [("subject", <Subject's plugin>), ("identifiers", <Identifier's plugin>)]`,
/// `terminal_property: "value"`. `hops` are camelCase wire names paired
/// with the plugin owning the entity that hop lands on — needed so
/// `resolve`'s walk can filter every intermediate node by its own
/// plugin, not just match on a shared label (see the module doc's note
/// on why a bare label can't narrow anything on its own).
///
/// Built against `entity`'s *current* schema shape: unlike an instance's
/// own data, which fields a lookup walks isn't something that needs
/// pinning to any particular version — an `identify` chain is expected
/// to be stable schema metadata, not something that changes underneath
/// existing instances the way an ordinary field's shape might.
///
/// Note: this walk has no cycle guard (unlike a `derive` path, which
/// `scheme!` itself checks for exactly this at generation time). A
/// schema that declared a cyclic `identify` chain would hang here rather
/// than error cleanly; that's a schema-authoring bug this function
/// doesn't defend against today.
struct IdentifyChain {
    hops: Vec<(String, PluginId)>,
    terminal_property: String,
}

async fn identify_chain(graph: &Graph, plugin: &PluginId, entity: &str, version: i64) -> Result<IdentifyChain> {
    let mut hops = Vec::new();
    let mut current_plugin = plugin.clone();
    let mut current_entity = entity.to_string();
    let mut current_version = version;
    loop {
        let fields = entity_fields(graph, &current_plugin, &current_entity, current_version).await?;
        let f = fields.iter().find(|f| f.identify).ok_or_else(|| {
            anyhow!("'{current_entity}' (plugin '{current_plugin}') has no `identify` field and can't be looked up by identifier")
        })?;
        match &f.target {
            FieldTarget::Entity { plugin: p, name, version: v } => {
                hops.push((f.name.clone(), p.clone()));
                current_plugin = p.clone();
                current_entity = name.clone();
                current_version = *v;
            }
            FieldTarget::Scalar { .. } => {
                return Ok(IdentifyChain { hops, terminal_property: f.name.clone() })
            }
            FieldTarget::Type { .. } => {
                return Err(anyhow!(
                    "'{current_entity}'s identify field '{}' targets a type, which is never identifiable",
                    f.name
                ))
            }
        }
    }
}

/// Finds an identifiable instance of `entity` by one of its `identify`
/// chain's values (see `identify_chain`), scoped to `plugin`'s own
/// `(plugin, scheme)` space: a raw Neo4j label is shared across plugins
/// (§1), so an unscoped identifier lookup could otherwise resolve into a
/// different plugin's same-named entity. Cross-plugin lookup is a
/// distinct, explicit capability for later (a plugin declaring a field
/// that targets another plugin's entity, or a merger's cross-plugin
/// identify-chain equivalence), not something this default path falls
/// into silently.
///
/// Matching is by label + plugin + identify-chain value; an instance's
/// own schema version isn't relevant until you go on to read or edit its
/// fields.
pub async fn resolve(graph: &Graph, plugin: &PluginId, entity: &str, identifier: &str) -> Result<Node> {
    let ctx = || format!("resolve: failed to find '{entity}' '{identifier}' (plugin '{plugin}')");
    let version = current_version(graph, plugin).await.with_context(ctx)?;
    let chain = identify_chain(graph, plugin, entity, version).await.with_context(ctx)?;

    let mut cy = format!("MATCH (owner:{} {{plugin:$p0}})", quote_name(entity));
    let mut params: Vec<(String, PropertyValue)> =
        vec![("p0".to_string(), PropertyValue::String(plugin.as_str().to_string()))];
    let mut prev_var = "owner".to_string();
    for (i, (hop, hop_plugin)) in chain.hops.iter().enumerate() {
        let var = format!("h{i}");
        let name_param = format!("hop{i}");
        let plugin_param = format!("hopPlugin{i}");
        cy.push_str(&format!("-[:HAS_VALUE {{name:${name_param}}}]->({var} {{plugin:${plugin_param}}})"));
        params.push((name_param, PropertyValue::String(hop.clone())));
        params.push((plugin_param, PropertyValue::String(hop_plugin.as_str().to_string())));
        prev_var = var;
    }
    cy.push_str(&format!(
        " WHERE {}.{} = $identifier RETURN owner",
        prev_var,
        quote_name(&chain.terminal_property)
    ));

    let mut q = query!(cy).param("identifier", PropertyValue::String(identifier.to_string()));
    for (k, v) in params {
        q = q.param(&k, v);
    }

    let result = execute(graph, &q).await.with_context(ctx)?;
    result
        .nodes_for("owner")
        .into_iter()
        .next()
        .ok_or_else(|| anyhow!("no '{entity}' found for identifier '{identifier}' (plugin '{plugin}')").context(ctx()))
}

pub type Selection = Vec<SelectionItem>;

#[derive(Debug, Clone, Deserialize)]
pub struct RefSelection {
    pub field: String,
    pub select: Selection,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ViaSelection {
    pub field: String,
    pub select: Selection,
    pub edge: Selection,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum SelectionItem {
    Leaf(String),
    Via(ViaSelection),
    Ref(RefSelection),
}

impl SelectionItem {
    pub fn field_name(&self) -> &str {
        match self {
            SelectionItem::Leaf(f) => f,
            SelectionItem::Ref(r) => &r.field,
            SelectionItem::Via(v) => &v.field,
        }
    }
}

/// Validates a `stemma-date` value and returns its canonical form.
pub fn validate_date(value: &Json) -> Result<String> {
    let s = value
        .as_str()
        .ok_or_else(|| anyhow!("validate_date: a date field must be given as a string"))?;
    let parsed: DateRepr = serde_json::from_value(Json::String(s.to_string()))
        .map_err(|e| anyhow!(e))
        .with_context(|| format!("validate_date: '{s}' is not a valid date"))?;
    let canonical = serde_json::to_value(&parsed)
        .with_context(|| "validate_date: failed to normalize the date".to_string())?;
    match canonical {
        Json::String(canonical) => Ok(canonical),
        _ => unreachable!("DateRepr always serializes to a string"),
    }
}