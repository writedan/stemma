/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Every installed release, kept in memory (D5, D32, D48), and which one
//! answers each kind of call (4b "Dispatch").
//!
//! * Hooks, functions and generators go to the plugin's active release.
//!   A disabled plugin still generates, but runs no hooks or functions.
//! * Formatting, parsing, input hints, search keys and summaries go to the
//!   newest release that serves the scheme of the value or record (its
//!   `schemes` list), so records saved under an older scheme are still
//!   shown by a release that understands them.
//!
//! The registry is filled from the `:PluginRelease` nodes at startup and
//! changed only by the plugin lifecycle (`lifecycle`).

use super::caps::Caps;
use super::manifest::{Manifest, Phase};
use crate::schema::PluginId;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, LazyLock, RwLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseState {
    PendingApproval,
    Active,
    Inactive,
    Disabled,
    Uninstalling,
}

impl ReleaseState {
    pub fn as_str(self) -> &'static str {
        match self {
            ReleaseState::PendingApproval => "pending_approval",
            ReleaseState::Active => "active",
            ReleaseState::Inactive => "inactive",
            ReleaseState::Disabled => "disabled",
            ReleaseState::Uninstalling => "uninstalling",
        }
    }

    pub fn parse(s: &str) -> ReleaseState {
        match s {
            "pending_approval" => ReleaseState::PendingApproval,
            "inactive" => ReleaseState::Inactive,
            "disabled" => ReleaseState::Disabled,
            "uninstalling" => ReleaseState::Uninstalling,
            _ => ReleaseState::Active,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Release {
    pub id: PluginId,
    pub version: semver::Version,
    pub state: ReleaseState,
    pub approved: bool,
    pub schemes: Vec<i64>,
    pub manifest: Manifest,
    pub manifest_text: String,
    pub views: serde_json::Value,
    /// The hash of the package in the file store.
    pub package: Option<String>,
    pub has_wasm: bool,
    pub caps: Arc<Caps>,
}

impl Release {
    /// Names the release, for caches and messages.
    pub fn key(&self) -> String {
        format!("{}@{}", self.id, self.version)
    }

    /// The name people see: the manifest's title, or else its alias.
    pub fn name(&self) -> &str {
        self.manifest.name()
    }

    /// Whether this is the plugin's current release, whatever its state.
    pub fn is_head(&self) -> bool {
        matches!(self.state, ReleaseState::Active | ReleaseState::Disabled | ReleaseState::Uninstalling)
    }
}

#[derive(Default)]
struct Registry {
    releases: HashMap<PluginId, Vec<Arc<Release>>>,
}

static REGISTRY: LazyLock<RwLock<Registry>> = LazyLock::new(|| RwLock::new(Registry::default()));

fn read() -> std::sync::RwLockReadGuard<'static, Registry> {
    REGISTRY.read().unwrap_or_else(|e| e.into_inner())
}

fn write() -> std::sync::RwLockWriteGuard<'static, Registry> {
    REGISTRY.write().unwrap_or_else(|e| e.into_inner())
}

pub fn replace_all(all: Vec<Release>) {
    let mut r = write();
    r.releases.clear();
    for rel in all {
        r.releases.entry(rel.id.clone()).or_default().push(Arc::new(rel));
    }
    for list in r.releases.values_mut() {
        list.sort_by(|a, b| a.version.cmp(&b.version));
    }
}

/// Adds a release, or replaces the one with the same version.
pub fn upsert(rel: Release) {
    let mut r = write();
    let list = r.releases.entry(rel.id.clone()).or_default();
    list.retain(|x| x.version != rel.version);
    list.push(Arc::new(rel));
    list.sort_by(|a, b| a.version.cmp(&b.version));
}

pub fn remove_plugin(id: &PluginId) {
    write().releases.remove(id);
}

/// Every release of `id`, oldest first.
pub fn releases(id: &PluginId) -> Vec<Arc<Release>> {
    read().releases.get(id).cloned().unwrap_or_default()
}

/// The plugin's current release: active, disabled or being removed.
pub fn head(id: &PluginId) -> Option<Arc<Release>> {
    releases(id).into_iter().rev().find(|r| r.is_head())
}

/// The release that runs hooks and functions, if the plugin is on.
pub fn active(id: &PluginId) -> Option<Arc<Release>> {
    head(id).filter(|r| r.state == ReleaseState::Active)
}

/// The newest release that serves `scheme` of `id`.
pub fn serving(id: &PluginId, scheme: i64) -> Option<Arc<Release>> {
    releases(id)
        .into_iter()
        .rev()
        .filter(|r| r.state != ReleaseState::PendingApproval)
        .find(|r| r.schemes.contains(&scheme))
}

pub fn pending(id: &PluginId) -> Option<Arc<Release>> {
    releases(id).into_iter().rev().find(|r| r.state == ReleaseState::PendingApproval)
}

/// Every release waiting for approval.
pub fn all_pending() -> Vec<Arc<Release>> {
    let r = read();
    let mut out: Vec<Arc<Release>> = r.releases.values().flatten().filter(|x| x.state == ReleaseState::PendingApproval).cloned().collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

pub fn is_uninstalling(id: &PluginId) -> bool {
    head(id).is_some_and(|r| r.state == ReleaseState::Uninstalling)
}

/// The current release of every installed plugin.
pub fn heads() -> Vec<Arc<Release>> {
    let r = read();
    let mut out: Vec<Arc<Release>> = r.releases.values().filter_map(|l| l.iter().rev().find(|x| x.is_head()).cloned()).collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// Active releases in dependency order, ties broken by plugin ID: the
/// order hooks run in (4g).
pub fn in_dependency_order() -> Vec<Arc<Release>> {
    let active: Vec<Arc<Release>> = heads().into_iter().filter(|r| r.state == ReleaseState::Active).collect();
    let ids: BTreeSet<String> = active.iter().map(|r| r.id.to_string()).collect();
    let mut placed: BTreeSet<String> = BTreeSet::new();
    let mut left: BTreeMap<String, Arc<Release>> = active.into_iter().map(|r| (r.id.to_string(), r)).collect();
    let mut out = Vec::new();
    while !left.is_empty() {
        let ready: Vec<String> = left
            .iter()
            .filter(|(_, r)| r.manifest.dependencies.values().all(|d| placed.contains(&d.id) || !ids.contains(&d.id)))
            .map(|(k, _)| k.clone())
            .collect();
        let next = if ready.is_empty() { vec![left.keys().next().cloned().unwrap_or_default()] } else { ready };
        for k in next {
            if let Some(r) = left.remove(&k) {
                placed.insert(k);
                out.push(r);
            }
        }
    }
    out
}

/// Whether any active plugin hooks writes in `phase`.
pub fn any_hooks(phase: Phase) -> bool {
    heads()
        .iter()
        .any(|r| r.state == ReleaseState::Active && r.manifest.hooks.iter().any(|h| h.phase == phase))
}

/// Plugins whose current schema uses `id`.
pub fn dependents(id: &PluginId) -> Vec<Arc<Release>> {
    heads()
        .into_iter()
        .filter(|r| r.manifest.dependencies.values().any(|d| d.id == id.as_str()))
        .collect()
}
