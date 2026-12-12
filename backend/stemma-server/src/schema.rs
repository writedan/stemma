/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Schema lookups, served from memory (D48).
//!
//! Every plugin's schema is published as numbered local *schemes*. A scheme
//! never changes once published, apart from its descriptions and display
//! labels (D41), so every published scheme is kept in memory, keyed by
//! `(plugin, scheme)`: loaded from the `:Scheme` nodes at startup
//! (`install::load_cache`) and added to whenever something is installed.
//! Lookups therefore never open a database connection, which matters once
//! they run inside a write transaction that already holds one (phase 2).
//!
//! Instances stay pinned to the scheme they were created under. A field's
//! target is pinned too: a field targeting another of the same plugin's
//! declarations pins the same scheme; one targeting a dependency pins the
//! scheme of that dependency it was validated against (`pins`); a `ref`
//! to another plugin's entity records only the entity's name, so it always
//! means that plugin's current scheme (D16). Host scalars live under
//! plugin `host`, scheme 0.
//!
//! An instance's identity is found by walking its entity's `identify`
//! fields down to a scalar; see [`resolve`].

use crate::scalars::{HostScalar, HOST_PLUGIN, HOST_SCHEME};
use anyhow::{anyhow, Context, Result};
use neo4rs::Graph;
use query_builder::neo4rs::execute;
use query_builder::{query, quote_name, values::{Node, PropertyValue}};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, LazyLock, RwLock};
use stemma_scheme::{
    EntityDecl, FieldDecl, QualifiedName, Schema, TriggerDecl, TypeDecl, VariantDecl, VariantPayload,
};

/// Identifies which plugin's schema/instances a lookup is scoped to.
/// Newtyped so its representation can change without every signature
/// changing with it. Canonical IDs are URL-like
/// (`github.com/writedan/stemma-gedcomx`); user schemas are `local:<name>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PluginId(String);

impl PluginId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn host() -> Self {
        Self(HOST_PLUGIN.to_string())
    }
}

impl std::fmt::Display for PluginId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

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

// =====================================================================
// The cache
// =====================================================================

/// One published local scheme (D45).
#[derive(Debug, Clone, PartialEq)]
pub struct Published {
    pub plugin: PluginId,
    pub scheme: i64,
    /// The plugin release version whose schema text this came from.
    pub source: String,
    /// `stemma_scheme::structural_hash` of `ir`.
    pub hash: String,
    /// The scheme of each dependency (by plugin ID) this was validated
    /// against.
    pub pins: BTreeMap<String, i64>,
    pub ir: Schema,
}

#[derive(Default)]
struct Cache {
    schemes: HashMap<(PluginId, i64), Arc<Published>>,
    current: HashMap<PluginId, i64>,
}

static CACHE: LazyLock<RwLock<Cache>> = LazyLock::new(|| RwLock::new(Cache::default()));

fn read_cache() -> std::sync::RwLockReadGuard<'static, Cache> {
    CACHE.read().unwrap_or_else(|e| e.into_inner())
}

fn write_cache() -> std::sync::RwLockWriteGuard<'static, Cache> {
    CACHE.write().unwrap_or_else(|e| e.into_inner())
}

/// Adds or replaces one scheme.
pub fn cache_insert(p: Published) {
    let mut c = write_cache();
    let cur = c.current.entry(p.plugin.clone()).or_insert(p.scheme);
    if p.scheme > *cur {
        *cur = p.scheme;
    }
    c.schemes.insert((p.plugin.clone(), p.scheme), Arc::new(p));
}

/// Replaces the whole cache, e.g. after reading every `:Scheme` node.
pub fn cache_replace(all: Vec<Published>) {
    {
        let mut c = write_cache();
        c.schemes.clear();
        c.current.clear();
    }
    for p in all {
        cache_insert(p);
    }
}

pub fn published(plugin: &PluginId, scheme: i64) -> Result<Arc<Published>> {
    read_cache()
        .schemes
        .get(&(plugin.clone(), scheme))
        .cloned()
        .ok_or_else(|| anyhow!("the schema for '{plugin}' (v{scheme}) isn't installed"))
}

/// The current scheme of every installed plugin.
pub fn installed_current() -> Vec<Arc<Published>> {
    let c = read_cache();
    let mut out: Vec<_> = c
        .current
        .iter()
        .filter_map(|(p, s)| c.schemes.get(&(p.clone(), *s)).cloned())
        .collect();
    out.sort_by(|a, b| a.plugin.cmp(&b.plugin));
    out
}

/// The highest scheme published for `plugin`. New top-level instances are
/// created against it.
pub fn current_version(plugin: &PluginId) -> Result<i64> {
    read_cache()
        .current
        .get(plugin)
        .copied()
        .ok_or_else(|| anyhow!("current_version: no schema has been published yet for '{plugin}'"))
}

// =====================================================================
// Field definitions
// =====================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldTarget {
    Entity { plugin: PluginId, name: String, version: i64 },
    Type { plugin: PluginId, name: String, version: i64 },
    /// A scalar: one of the host's (`plugin` is `host`, `version` 0) or
    /// one a plugin declares. `format` is the declared format string (for
    /// a host scalar, its name).
    Scalar { plugin: PluginId, name: String, version: i64, format: String },
}

impl FieldTarget {
    /// The host scalar this field holds, if it holds one.
    pub fn host_scalar(&self) -> Option<HostScalar> {
        match self {
            FieldTarget::Scalar { plugin, name, .. } if plugin.as_str() == HOST_PLUGIN => HostScalar::from_name(name),
            _ => None,
        }
    }
}

/// A `ref within Owner.list` restriction. `scope` is exactly what the
/// schema says before the `.`: a declared entity's name, or a sibling
/// field's name. `list` is the owner's list field.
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
    pub identify: bool,
    pub auto: bool,
    pub kind: bool,
    pub is_ref: bool,
    pub within: Option<WithinRef>,
    pub generate: Option<String>,
    /// For a derived field, its path: forward hops are field names, inverse
    /// hops `^Entity.field`. Derived fields are never stored or accepted.
    pub derived: Option<Vec<String>>,
}

/// The plugin, name and pinned scheme of a `via` field's ultimate target.
#[derive(Debug, Clone)]
pub struct ViaTarget {
    pub plugin: PluginId,
    pub name: String,
    pub version: i64,
}

/// A trigger's label and, if it has a discriminant, the field to read it
/// from.
#[derive(Debug, Clone)]
pub struct TriggerInfo {
    pub label: String,
    pub kind_property: Option<String>,
}

#[derive(Debug, Clone)]
pub struct OnTriggerFields {
    pub from_field: String,
    pub to_field: String,
    pub info: TriggerInfo,
}

fn all_types(schema: &Schema) -> Vec<&TypeDecl> {
    fn walk<'a>(t: &'a TypeDecl, out: &mut Vec<&'a TypeDecl>) {
        out.push(t);
        for v in &t.variants {
            if let VariantPayload::Group { group } = &v.payload {
                walk(group, out);
            }
        }
    }
    let mut out = Vec::new();
    for t in &schema.types {
        walk(t, &mut out);
    }
    out
}

fn find_entity<'a>(p: &'a Published, name: &str) -> Option<&'a EntityDecl> {
    p.ir.entities.iter().find(|e| e.name == name)
}

/// Resolves a name written in `p`'s schema to the target it pins.
fn resolve_target(p: &Published, qn: &QualifiedName, is_ref: bool) -> Result<FieldTarget> {
    if qn.is_host() {
        return Ok(FieldTarget::Scalar {
            plugin: PluginId::host(),
            name: qn.name.clone(),
            version: HOST_SCHEME,
            format: qn.name.clone(),
        });
    }
    let (owner, version) = match &qn.ns {
        None => (p.plugin.clone(), p.scheme),
        Some(alias) => {
            let u = p
                .ir
                .uses
                .iter()
                .find(|u| &u.alias == alias)
                .ok_or_else(|| anyhow!("'{qn}' names an unknown plugin alias '{alias}'"))?;
            let id = PluginId::new(u.plugin.clone());
            let version = if is_ref {
                current_version(&id)?
            } else {
                *p.pins.get(&u.plugin).ok_or_else(|| anyhow!("'{qn}' has no pinned schema"))?
            };
            (id, version)
        }
    };
    let target = published(&owner, version)?;
    let name = qn.name.clone();
    if find_entity(&target, &name).is_some() {
        Ok(FieldTarget::Entity { plugin: owner, name, version })
    } else if all_types(&target.ir).iter().any(|t| t.name == name) {
        Ok(FieldTarget::Type { plugin: owner, name, version })
    } else if let Some(s) = target.ir.scalars.iter().find(|s| s.name == name) {
        Ok(FieldTarget::Scalar { plugin: owner, name, version, format: s.format.clone() })
    } else {
        Err(anyhow!("'{qn}' isn't declared in '{owner}' (v{version})"))
    }
}

fn field_def(p: &Published, f: &FieldDecl) -> Result<FieldDef> {
    Ok(FieldDef {
        name: f.name.clone(),
        target: resolve_target(p, &f.target, f.is_ref)?,
        many: f.many,
        optional: f.optional,
        via: f.via.is_some(),
        identify: f.identify,
        auto: f.auto,
        kind: f.kind,
        is_ref: f.is_ref,
        within: f.within.as_ref().map(|w| WithinRef { scope: w.scope.clone(), list: w.list.clone() }),
        generate: f.generate.clone(),
        derived: f.derive.as_ref().map(|hops| hops.iter().map(|h| h.path_step()).collect()),
    })
}

pub fn entity_exists(plugin: &PluginId, name: &str, version: i64) -> Result<bool> {
    Ok(find_entity(&*published(plugin, version)?, name).is_some())
}

pub fn entity_fields(plugin: &PluginId, name: &str, version: i64) -> Result<Vec<FieldDef>> {
    let p = published(plugin, version)?;
    let e = find_entity(&p, name)
        .ok_or_else(|| anyhow!("entity_fields: '{name}' is not a known entity (plugin '{plugin}', v{version})"))?;
    e.fields.iter().map(|f| field_def(&p, f)).collect()
}

/// Whether `entity` can be found by an identifier.
pub fn is_identifiable(plugin: &PluginId, entity: &str, version: i64) -> Result<bool> {
    Ok(entity_fields(plugin, entity, version)?.iter().any(|f| f.identify))
}

fn variant_def(p: &Published, v: &VariantDecl) -> Result<Option<Vec<FieldDef>>> {
    match &v.payload {
        VariantPayload::Unit | VariantPayload::Group { .. } => Ok(None),
        VariantPayload::Struct { fields } | VariantPayload::Tuple { fields } => Ok(Some(
            fields
                .iter()
                .map(|vf| {
                    Ok(FieldDef {
                        name: vf.name.clone(),
                        target: resolve_target(p, &vf.target, vf.is_ref)?,
                        many: false,
                        optional: false,
                        via: false,
                        identify: false,
                        auto: false,
                        kind: false,
                        is_ref: vf.is_ref,
                        within: None,
                        generate: None,
                        derived: None,
                    })
                })
                .collect::<Result<Vec<_>>>()?,
        )),
    }
}

fn find_variant<'a>(t: &'a TypeDecl, name: &str) -> Option<&'a VariantDecl> {
    for v in &t.variants {
        if v.name == name && !matches!(v.payload, VariantPayload::Group { .. }) {
            return Some(v);
        }
        if let VariantPayload::Group { group } = &v.payload {
            if let Some(found) = find_variant(group, name) {
                return Some(found);
            }
        }
    }
    None
}

/// The payload fields of `variant`, one of the choices of `type_name` (in
/// any of its groups). `None` for a bare choice with no payload.
pub fn type_variant_fields(plugin: &PluginId, type_name: &str, variant: &str, version: i64) -> Result<Option<Vec<FieldDef>>> {
    let p = published(plugin, version)?;
    let t = all_types(&p.ir)
        .into_iter()
        .find(|t| t.name == type_name)
        .ok_or_else(|| anyhow!("'{type_name}' is not a known type (plugin '{plugin}', v{version})"))?;
    let v = find_variant(t, variant).ok_or_else(|| {
        let mut names = Vec::new();
        collect_variant_names(t, &mut names);
        anyhow!("'{variant}' isn't one of the choices for '{type_name}'. The choices are: {}", names.join(", "))
    })?;
    variant_def(&p, v)
}

fn collect_variant_names(t: &TypeDecl, out: &mut Vec<String>) {
    for v in &t.variants {
        match &v.payload {
            VariantPayload::Group { group } => collect_variant_names(group, out),
            _ => out.push(v.name.clone()),
        }
    }
}

/// The payload fields of the variant called `name`, wherever it is declared
/// in the plugin. Prefer [`type_variant_fields`] when the type is known:
/// two types may have variants with the same name.
pub fn variant_fields(plugin: &PluginId, name: &str, version: i64) -> Result<Option<Vec<FieldDef>>> {
    let p = published(plugin, version)?;
    let types = all_types(&p.ir);
    if types.iter().any(|t| t.name == name) {
        return Ok(None);
    }
    for t in types {
        if let Some(v) = t.variants.iter().find(|v| v.name == name) {
            return variant_def(&p, v);
        }
    }
    Err(anyhow!("variant_fields: '{name}' is not a known type or variant (plugin '{plugin}', v{version})"))
}

/// The ultimate target of the `via` field that goes through `edge_entity`.
pub fn via_target(plugin: &PluginId, edge_entity: &str, version: i64) -> Result<ViaTarget> {
    let p = published(plugin, version)?;
    let edge_qn = QualifiedName::local(edge_entity);
    let field = p
        .ir
        .entities
        .iter()
        .flat_map(|e| e.fields.iter())
        .find(|f| f.via.as_ref() == Some(&edge_qn))
        .ok_or_else(|| anyhow!("via_target: no field goes via '{edge_entity}' (plugin '{plugin}', v{version})"))?;
    match resolve_target(&p, &field.target, field.is_ref)? {
        FieldTarget::Entity { plugin, name, version } | FieldTarget::Type { plugin, name, version } => {
            Ok(ViaTarget { plugin, name, version })
        }
        FieldTarget::Scalar { .. } => Err(anyhow!("via_target: '{edge_entity}' leads to a scalar")),
    }
}

/// The trigger, if any, declared `via` this edge entity.
pub fn trigger_for_edge(plugin: &PluginId, edge_entity: &str, version: i64) -> Result<Option<TriggerInfo>> {
    let p = published(plugin, version)?;
    let kind_property = find_entity(&p, edge_entity)
        .and_then(|e| e.fields.iter().find(|f| f.kind))
        .map(|f| f.name.clone());
    Ok(p.ir.triggers.iter().find_map(|t| match t {
        TriggerDecl::Via { label, edge } if edge.ns.is_none() && edge.name == edge_entity => {
            Some(TriggerInfo { label: label.clone(), kind_property: kind_property.clone() })
        }
        _ => None,
    }))
}

/// Every `on`-form trigger declared on `entity`.
pub fn triggers_on_entity(plugin: &PluginId, entity: &str, version: i64) -> Result<Vec<OnTriggerFields>> {
    let p = published(plugin, version)?;
    let decl = find_entity(&p, entity);
    Ok(p.ir
        .triggers
        .iter()
        .filter_map(|t| match t {
            TriggerDecl::On { label, entity: e, from, to, kind } if e == entity => Some(OnTriggerFields {
                from_field: from.clone(),
                to_field: to.clone(),
                info: TriggerInfo {
                    label: label.clone(),
                    kind_property: kind.as_ref().and_then(|k| {
                        decl.and_then(|d| d.fields.iter().find(|f| &f.target == k)).map(|f| f.name.clone())
                    }),
                },
            }),
            _ => None,
        })
        .collect())
}

/// The name of the default choice of `type_name`.
pub fn default_variant(plugin: &PluginId, type_name: &str, version: i64) -> Result<Option<String>> {
    let p = published(plugin, version)?;
    let t = all_types(&p.ir)
        .into_iter()
        .find(|t| t.name == type_name)
        .ok_or_else(|| anyhow!("default_variant: '{type_name}' is not a known type (plugin '{plugin}', v{version})"))?;
    Ok(t.variants.iter().find(|v| v.default).map(|v| match &v.payload {
        VariantPayload::Group { group } => group.name.clone(),
        _ => v.name.clone(),
    }))
}

// =====================================================================
// Identity
// =====================================================================

/// The `identify` chain from an entity to the scalar holding its
/// identifier: the hops (with the plugin each lands in) and the scalar's
/// property name.
struct IdentifyChain {
    hops: Vec<(String, PluginId)>,
    terminal_property: String,
}

fn identify_chain(plugin: &PluginId, entity: &str, version: i64) -> Result<IdentifyChain> {
    let mut hops = Vec::new();
    let (mut cur_plugin, mut cur_entity, mut cur_version) = (plugin.clone(), entity.to_string(), version);
    for _ in 0..32 {
        let fields = entity_fields(&cur_plugin, &cur_entity, cur_version)?;
        let f = fields.iter().find(|f| f.identify).ok_or_else(|| {
            anyhow!("'{cur_entity}' (plugin '{cur_plugin}') has no `identify` field and can't be looked up by identifier")
        })?;
        match &f.target {
            FieldTarget::Entity { plugin: p, name, version: v } => {
                hops.push((f.name.clone(), p.clone()));
                cur_plugin = p.clone();
                cur_entity = name.clone();
                cur_version = *v;
            }
            FieldTarget::Scalar { .. } => return Ok(IdentifyChain { hops, terminal_property: f.name.clone() }),
            FieldTarget::Type { .. } => {
                return Err(anyhow!(
                    "'{cur_entity}'s identify field '{}' targets a type, which is never identifiable",
                    f.name
                ))
            }
        }
    }
    Err(anyhow!("'{entity}'s identify chain is too long"))
}

/// Finds an instance of `plugin`'s `entity` by one of its identifiers.
/// Scoped to `plugin`: the same entity name in another plugin is never
/// matched.
pub async fn resolve(graph: &Graph, plugin: &PluginId, entity: &str, identifier: &str) -> Result<Node> {
    let ctx = || format!("resolve: failed to find '{entity}' '{identifier}' (plugin '{plugin}')");
    let version = current_version(plugin).with_context(ctx)?;
    let chain = identify_chain(plugin, entity, version).with_context(ctx)?;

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
    cy.push_str(&format!(" WHERE {}.{} = $identifier RETURN owner", prev_var, quote_name(&chain.terminal_property)));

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

// =====================================================================
// Selections
// =====================================================================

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