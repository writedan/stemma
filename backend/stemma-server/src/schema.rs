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
//! fields down to a scalar; see [`identify_chain`]. The values found there
//! are kept as `IdentKey`s by the write path (`write::ident`).

use crate::scalars::{HostScalar, HOST_PLUGIN, HOST_SCHEME};
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, LazyLock, RwLock};
use stemma_scheme::{
    EntityDecl, FieldDecl, QualifiedName, Schema, TypeDecl, VariantDecl, VariantPayload,
};

/// Identifies which plugin's schema/instances a lookup is scoped to.
/// Newtyped so its representation can change without every signature
/// changing with it. Canonical IDs are URL-like
/// (`github.com/writedan/stemma-default`); user schemas are `local:<name>`.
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

static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A number that changes whenever anything installed changes, so answers
/// built from the installed schemas (`GET /schema`) can be cached.
pub fn generation() -> u64 {
    GENERATION.load(std::sync::atomic::Ordering::SeqCst)
}

/// Marks everything built from the installed schemas as out of date.
pub fn touch() {
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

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
    touch();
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

/// Forgets every scheme of `plugin`, e.g. once it is removed.
pub fn cache_remove(plugin: &PluginId) {
    {
        let mut c = write_cache();
        c.schemes.retain(|(p, _), _| p != plugin);
        c.current.remove(plugin);
    }
    touch();
}

/// Every published scheme of `plugin`, oldest first.
pub fn schemes_of(plugin: &PluginId) -> Vec<Arc<Published>> {
    let c = read_cache();
    let mut out: Vec<Arc<Published>> = c.schemes.iter().filter(|((p, _), _)| p == plugin).map(|(_, v)| v.clone()).collect();
    out.sort_by_key(|p| p.scheme);
    out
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
    /// For a `via` field, the edge entity it goes through; `target` is
    /// where the edge points.
    pub edge: Option<FieldTarget>,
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

impl FieldDef {
    /// Whether the field owns what it points at: an owned entity, a `via`
    /// edge entity, or a type value. Owned nodes live and die with their
    /// owner; everything else is a reference.
    pub fn is_owned(&self) -> bool {
        self.derived.is_none()
            && match self.target {
                FieldTarget::Entity { .. } => self.via || !self.is_ref,
                FieldTarget::Type { .. } => true,
                FieldTarget::Scalar { .. } => false,
            }
    }

    pub fn is_scalar(&self) -> bool {
        matches!(self.target, FieldTarget::Scalar { .. })
    }
}

/// The plugin, name and pinned scheme of a `via` field's ultimate target.
#[derive(Debug, Clone)]
pub struct ViaTarget {
    pub plugin: PluginId,
    pub name: String,
    pub version: i64,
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

/// Where `ext` points: the plugin it names, through `from`'s `use` lines.
fn extension_target(from: &Published, ext: &stemma_scheme::TypeExtension) -> Option<PluginId> {
    match &ext.target.ns {
        None => Some(from.plugin.clone()),
        Some(alias) => from.ir.uses.iter().find(|u| &u.alias == alias).map(|u| PluginId::new(u.plugin.clone())),
    }
}

fn find_choice_mut<'a>(t: &'a mut TypeDecl, name: &str) -> Option<&'a mut VariantDecl> {
    for v in t.variants.iter_mut() {
        if v.name == name {
            return Some(v);
        }
        if let VariantPayload::Group { group } = &mut v.payload {
            if let Some(found) = find_choice_mut(group, name) {
                return Some(found);
            }
        }
    }
    None
}

fn find_group_mut<'a>(t: &'a mut TypeDecl, name: &str) -> Option<&'a mut TypeDecl> {
    if t.name == name {
        return Some(t);
    }
    for v in t.variants.iter_mut() {
        if let VariantPayload::Group { group } = &mut v.payload {
            if let Some(found) = find_group_mut(group, name) {
                return Some(found);
            }
        }
    }
    None
}

/// Adds `entries` to `here` (D54): an entry naming a choice already there
/// adds its spellings, and its children under it (making a plain choice a
/// group that can still be chosen); any other entry is a new choice.
pub fn merge_choices(here: &mut TypeDecl, entries: &[VariantDecl]) {
    for e in entries {
        match find_choice_mut(here, &e.name) {
            Some(existing) => {
                for sp in &e.spellings {
                    if !existing.spellings.contains(sp) {
                        existing.spellings.push(sp.clone());
                    }
                }
                if let VariantPayload::Group { group: added } = &e.payload {
                    if matches!(existing.payload, VariantPayload::Unit) {
                        existing.payload = VariantPayload::Group {
                            group: Box::new(TypeDecl {
                                name: format!("{}Type", existing.name),
                                display: existing.display.clone(),
                                description: None,
                                exhaustive: false,
                                variants: Vec::new(),
                            }),
                        };
                    }
                    if let VariantPayload::Group { group } = &mut existing.payload {
                        merge_choices(group, &added.variants);
                    }
                }
            }
            None => here.variants.push(e.clone()),
        }
    }
}

/// The type `type_name` of `p` (a type or a group in one), with the choices
/// every installed plugin adds to it merged in (D54).
fn effective_type(p: &Published, type_name: &str) -> Option<TypeDecl> {
    let root = p.ir.types.iter().find(|t| t.name == type_name || all_types_of(t).iter().any(|g| g.name == type_name))?;
    let mut merged = root.clone();
    for other in installed_current() {
        for ext in &other.ir.extends {
            if extension_target(&other, ext).as_ref() != Some(&p.plugin) {
                continue;
            }
            if let Some(group) = find_group_mut(&mut merged, &ext.target.name) {
                merge_choices(group, &ext.variants);
            }
        }
    }
    find_group_mut(&mut merged, type_name).map(|t| t.clone())
}

fn all_types_of(t: &TypeDecl) -> Vec<&TypeDecl> {
    let mut out = vec![t];
    for v in &t.variants {
        if let VariantPayload::Group { group } = &v.payload {
            out.extend(all_types_of(group));
        }
    }
    out
}

fn type_of(plugin: &PluginId, type_name: &str, version: i64) -> Result<(Arc<Published>, TypeDecl)> {
    let p = published(plugin, version)?;
    let t = effective_type(&p, type_name).ok_or_else(|| anyhow!("'{type_name}' is not a known type (plugin '{plugin}', v{version})"))?;
    Ok((p, t))
}

/// The whole of `type_name`, with every installed extension: what a
/// person can choose from.
pub fn choices_of(plugin: &PluginId, type_name: &str, version: i64) -> Result<TypeDecl> {
    type_of(plugin, type_name, version).map(|(_, t)| t)
}

/// The group `name` in `t`, if `t` is open and has one: a group a person may
/// choose as a whole ("Christian", details unknown).
fn choosable_group<'a>(t: &'a TypeDecl, name: &str) -> Option<&'a VariantDecl> {
    if t.exhaustive {
        return None;
    }
    for v in &t.variants {
        if let VariantPayload::Group { group } = &v.payload {
            if v.name == name {
                return Some(v);
            }
            if let Some(found) = choosable_group(group, name) {
                return Some(found);
            }
        }
    }
    None
}

fn fold(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn find_by_words<'a>(t: &'a TypeDecl, words: &str) -> Option<&'a VariantDecl> {
    for v in &t.variants {
        let hit = fold(&v.name) == words
            || v.display.as_deref().is_some_and(|d| fold(d) == words)
            || v.spellings.iter().any(|sp| fold(sp) == words);
        if hit {
            return Some(v);
        }
        if let VariantPayload::Group { group } = &v.payload {
            if let Some(found) = find_by_words(group, words) {
                return Some(found);
            }
        }
    }
    None
}

/// The choice of `type_name` that `input` names: its name, or, ignoring
/// capitals and spacing, its label or one of its spellings (D55). Input
/// naming nothing is returned as it is, to be refused with the list of
/// choices.
pub fn resolve_choice(plugin: &PluginId, type_name: &str, input: &str, version: i64) -> Result<String> {
    let (_, t) = type_of(plugin, type_name, version)?;
    if find_variant(&t, input).is_some() || choosable_group(&t, input).is_some() {
        return Ok(input.to_string());
    }
    Ok(find_by_words(&t, &fold(input)).map(|v| v.name.clone()).unwrap_or_else(|| input.to_string()))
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
        edge: match &f.via {
            Some(qn) => Some(resolve_target(p, qn, false)?),
            None => None,
        },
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
                        via: false,
                        edge: None,
                        identify: false,
                        auto: false,
                        kind: false,
                        is_ref: vf.is_ref,
                        optional: vf.optional,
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
    let (p, t) = type_of(plugin, type_name, version)?;
    if let Some(v) = find_variant(&t, variant) {
        return variant_def(&p, v);
    }
    if choosable_group(&t, variant).is_some() {
        return Ok(None);
    }
    let mut names = Vec::new();
    collect_variant_names(&t, &mut names);
    Err(anyhow!("'{variant}' isn't one of the choices for '{type_name}'. The choices are: {}", names.join(", ")))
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

/// The fields of a stored node: an entity's fields, or, for a type value
/// node (`ty` is its type), its variant's payload fields.
pub fn node_fields(plugin: &PluginId, entity: &str, ty: Option<&str>, version: i64) -> Result<Vec<FieldDef>> {
    match ty {
        None => entity_fields(plugin, entity, version),
        Some(t) => Ok(type_variant_fields(plugin, t, entity, version)?.unwrap_or_default()),
    }
}

/// `name` and, if it is a group, every choice inside it: what a search
/// filter `[type = name]` matches.
pub fn variant_names_under(plugin: &PluginId, type_name: &str, name: &str, version: i64) -> Result<Vec<String>> {
    fn find<'a>(t: &'a TypeDecl, name: &str) -> Option<&'a VariantDecl> {
        for v in &t.variants {
            if v.name == name {
                return Some(v);
            }
            if let VariantPayload::Group { group } = &v.payload {
                if group.name == name {
                    return Some(v);
                }
                if let Some(found) = find(group, name) {
                    return Some(found);
                }
            }
        }
        None
    }
    let (_, t) = type_of(plugin, type_name, version)?;
    let mut out = vec![name.to_string()];
    if let Some(v) = find(&t, name) {
        if let VariantPayload::Group { group } = &v.payload {
            out.push(group.name.clone());
            collect_variant_names(group, &mut out);
        }
    }
    Ok(out)
}

/// The search keys `plugin` declares on `entity` at `version`.
pub fn searches(plugin: &PluginId, entity: &str, version: i64) -> Result<Vec<stemma_scheme::SearchKey>> {
    let p = published(plugin, version)?;
    Ok(p.ir.searches.iter().filter(|s| s.entity == entity).flat_map(|s| s.keys.clone()).collect())
}

/// The label a person sees for the choice `variant` of `type_name`: its
/// `display` text, or else its name.
pub fn variant_label(plugin: &PluginId, type_name: &str, variant: &str, version: i64) -> String {
    let found = type_of(plugin, type_name, version).ok().and_then(|(_, t)| {
        find_variant(&t, variant).or_else(|| choosable_group(&t, variant)).and_then(|v| v.display.clone())
    });
    found.unwrap_or_else(|| variant.to_string())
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
pub struct IdentifyChain {
    pub hops: Vec<(String, PluginId)>,
    pub terminal_property: String,
    pub terminal: FieldTarget,
}

pub fn identify_chain(plugin: &PluginId, entity: &str, version: i64) -> Result<IdentifyChain> {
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
            FieldTarget::Scalar { .. } => {
                return Ok(IdentifyChain { hops, terminal_property: f.name.clone(), terminal: f.target.clone() })
            }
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

/// How many levels deep a selection goes.
pub fn selection_depth(s: &Selection) -> usize {
    s.iter()
        .map(|i| match i {
            SelectionItem::Leaf(_) => 1,
            SelectionItem::Ref(r) => 1 + selection_depth(&r.select),
            SelectionItem::Via(v) => 1 + selection_depth(&v.select).max(selection_depth(&v.edge)),
        })
        .max()
        .unwrap_or(0)
}

/// What a selection item must look like to read `def`, for messages.
pub fn expected_shape(def: &FieldDef) -> &'static str {
    match (&def.target, def.via) {
        (FieldTarget::Scalar { .. }, _) | (FieldTarget::Type { .. }, _) => "just its name",
        (FieldTarget::Entity { .. }, true) => "just its name, or {field, select, edge}",
        (FieldTarget::Entity { .. }, false) => "just its name, or {field, select}",
    }
}

/// Checks `selection` against the schema of a node of `entity` (a choice
/// of type `ty`, for a type value node) at `version`, without reading any
/// data: every field exists, and each is asked for in a shape it can be
/// read in. A bare entity field is read collapsed.
pub fn check_selection(plugin: &PluginId, entity: &str, ty: Option<&str>, version: i64, selection: &Selection) -> Result<()> {
    let fields = node_fields(plugin, entity, ty, version)?;
    for item in selection {
        let name = item.field_name();
        let def = fields.iter().find(|f| f.name == name).ok_or_else(|| anyhow!("A {entity} has no field called '{name}'."))?;
        let bad = || anyhow!("To read '{entity}.{name}', ask for {}.", expected_shape(def));
        match (&def.target, item) {
            (_, SelectionItem::Leaf(_)) => {}
            (FieldTarget::Entity { plugin, name, version }, SelectionItem::Ref(r)) if !def.via => {
                check_selection(plugin, name, None, *version, &r.select)?
            }
            (FieldTarget::Entity { plugin, name, version }, SelectionItem::Via(v)) if def.via => {
                check_selection(plugin, name, None, *version, &v.select)?;
                if let Some(FieldTarget::Entity { plugin, name, version }) = &def.edge {
                    check_selection(plugin, name, None, *version, &v.edge)?;
                }
            }
            _ => return Err(bad()),
        }
    }
    Ok(())
}

/// The entities reading `selection` from a node of `entity` touches,
/// besides the node itself: every field's target, the edge of a `via`
/// field, and the entities a derived field's path passes through (4f).
pub fn selection_entities(plugin: &PluginId, entity: &str, ty: Option<&str>, version: i64, selection: &Selection) -> Result<Vec<(PluginId, String)>> {
    let fields = node_fields(plugin, entity, ty, version)?;
    let mut out = Vec::new();
    for item in selection {
        let name = item.field_name();
        let def = fields.iter().find(|f| f.name == name).ok_or_else(|| anyhow!("A {entity} has no field called '{name}'."))?;
        if let Some(path) = &def.derived {
            for hop in path {
                if let Some((e, _)) = hop.strip_prefix('^').and_then(|h| h.split_once('.')) {
                    out.push((plugin.clone(), e.to_string()));
                }
            }
        }
        if let Some(FieldTarget::Entity { plugin: ep, name: en, version: ev }) = &def.edge {
            out.push((ep.clone(), en.clone()));
            if let SelectionItem::Via(v) = item {
                out.extend(selection_entities(ep, en, None, *ev, &v.edge)?);
            }
        }
        if let FieldTarget::Entity { plugin: tp, name: tn, version: tv } = &def.target {
            out.push((tp.clone(), tn.clone()));
            let sub = match item {
                SelectionItem::Ref(r) => Some(&r.select),
                SelectionItem::Via(v) => Some(&v.select),
                SelectionItem::Leaf(_) => None,
            };
            if let Some(sub) = sub {
                out.extend(selection_entities(tp, tn, None, *tv, sub)?);
            }
        }
    }
    out.sort();
    out.dedup();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::write::search::tests::load_default;

    #[test]
    fn selections_name_what_they_touch() {
        let gx = load_default();
        let sel: Selection = serde_json::from_value(serde_json::json!([{ "field": "names", "select": ["nameForms"] }, "facts"])).unwrap();
        let touched: Vec<String> = selection_entities(&gx, "Person", None, 1, &sel).unwrap().into_iter().map(|(_, e)| e).collect();
        assert!(touched.contains(&"Name".to_string()) && touched.contains(&"NameForm".to_string()) && touched.contains(&"Fact".to_string()), "{touched:?}");
        assert!(selection_entities(&gx, "Person", None, 1, &Vec::new()).unwrap().is_empty());
    }

    fn sel(v: serde_json::Value) -> Selection {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn selections_are_checked_against_the_schema() {
        let gx = load_default();
        let ok = |v| check_selection(&gx, "Person", None, 1, &sel(v));
        ok(serde_json::json!(["names", "facts"])).unwrap();
        ok(serde_json::json!([{ "field": "names", "select": [{ "field": "nameForms", "select": ["fullText"] }] }])).unwrap();
        ok(serde_json::json!([{ "field": "events", "select": ["type", "place"], "edge": ["type"] }])).unwrap();
        let e = ok(serde_json::json!(["nickname"])).unwrap_err();
        assert!(e.to_string().contains("no field called 'nickname'"), "{e}");
        let e = ok(serde_json::json!([{ "field": "names", "select": ["nope"] }])).unwrap_err();
        assert!(e.to_string().contains("A Name has no field called 'nope'"), "{e}");
        let e = ok(serde_json::json!([{ "field": "events", "select": [] }])).unwrap_err();
        assert!(e.to_string().contains("edge"), "{e}");
        check_selection(&gx, "Event", None, 1, &sel(serde_json::json!([{ "field": "place", "select": ["names"] }]))).unwrap();
    }

    #[test]
    fn depth_counts_the_deepest_branch() {
        assert_eq!(selection_depth(&sel(serde_json::json!(["a", "b"]))), 1);
        assert_eq!(selection_depth(&sel(serde_json::json!([{ "field": "a", "select": [{ "field": "b", "select": ["c"] }] }]))), 3);
        assert_eq!(selection_depth(&Vec::new()), 0);
    }

    #[test]
    fn choices_are_labelled_for_people() {
        let gx = load_default();
        assert_eq!(variant_label(&gx, "FactType", "Birth", 1), "Birth");
        assert_eq!(variant_label(&gx, "RelationshipType", "AncestorDescendant", 1), "Ancestor-Descendant");
        assert_eq!(variant_label(&gx, "NoSuchType", "Birth", 1), "Birth");
    }
}
