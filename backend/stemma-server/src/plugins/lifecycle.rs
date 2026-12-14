/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Installing, upgrading, approving, turning off and removing plugins
//! (4b, D5, D7, D9, D16, D32, D41, D42).
//!
//! **Install.** A package is checked (manifest, schema, WASM), its
//! dependencies must be installed in versions its ranges allow, and it may
//! not lead back to itself. A first install waits for approval, unless it
//! is a default plugin (D42); an upgrade waits only if it asks for more
//! capabilities.
//!
//! **Activate.** An upgrade is refused if a dependent's version range no
//! longer matches, or a dependent's schema no longer holds against the new
//! one; the refusal lists what breaks. The schema is published (a new
//! local scheme only for a structural change), dependents pinned to the old
//! scheme are published again with new pins, and the release's `schemes`
//! become every local scheme it can serve (D32): the current one, any with
//! the same structure, and any saved by a release its `[migrations] from`
//! covers. Earlier releases stay installed, `inactive`, to serve older
//! records.
//!
//! **Remove.** Refused while other plugins depend on it or its records are
//! merged into containers, and, without `purge`, while it has records.
//! With `purge` it is marked `uninstalling` and its records are deleted by
//! a job (`jobs::uninstall`); then its schema and releases go.
//!
//! This module writes plugin bookkeeping (`:PluginRelease`, its package's
//! `:BlobRef`, schema nodes on removal) directly, as the plugin lifecycle is
//! one of the modules allowed to.

use super::caps::Caps;
use super::package::{self, Package};
use super::registry::{self, Release, ReleaseState};
use super::{runtime, views};
use crate::install::{self, Publication};
use crate::schema::{self, PluginId, Published};
use crate::write::WriteError;
use neo4rs::Graph;
use query_builder::neo4rs::execute;
use query_builder::query;
use query_builder::values::{PropertyValue, RowValue};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

fn invalid(e: impl std::fmt::Display) -> WriteError {
    WriteError::Invalid(format!("{e:#}"))
}

fn refused(m: impl Into<String>) -> WriteError {
    WriteError::Conflict { message: m.into(), current_rev: None }
}

fn db(e: impl std::fmt::Display) -> WriteError {
    WriteError::Database(anyhow::anyhow!("{e:#}"))
}

/// What installing, approving or upgrading did.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub id: PluginId,
    pub version: String,
    pub state: String,
    pub scheme: Option<i64>,
    pub publication: Option<String>,
    pub republished: Vec<(PluginId, i64)>,
}

impl Outcome {
    pub fn publication(&self) -> Option<Publication> {
        let s = self.scheme?;
        Some(match self.publication.as_deref() {
            Some("new") => Publication::New { scheme: s },
            Some("metadata") => Publication::MetadataUpdated { scheme: s },
            _ => Publication::Unchanged { scheme: s },
        })
    }
}

/// The bytes of a stored package.
pub async fn package_bytes(hash: &str) -> anyhow::Result<Vec<u8>> {
    use futures::StreamExt;
    let mut read = crate::blobs::store().get(hash, None).await?;
    let mut out = Vec::with_capacity(read.len as usize);
    while let Some(chunk) = read.body.next().await {
        out.extend_from_slice(&chunk?);
    }
    Ok(out)
}

/// Fills the registry from every `:PluginRelease`.
pub async fn load(graph: &Graph) -> anyhow::Result<()> {
    let q = query!("MATCH (r:PluginRelease) RETURN r");
    let rows = execute(graph, &q).await?.nodes_for("r");
    let mut all = Vec::new();
    for n in rows {
        let p = &n.properties;
        let s = |k: &str| match p.get(k) {
            Some(PropertyValue::String(v)) => Some(v.clone()),
            _ => None,
        };
        let (Some(id), Some(version)) = (s("id"), s("version")) else { continue };
        let manifest_text = s("manifest").unwrap_or_else(|| {
            format!("id = \"{id}\"\nalias = \"{}\"\nversion = \"{version}\"\nir_version = 1\n", s("alias").unwrap_or_else(|| "plugin".into()))
        });
        let Ok(manifest) = super::Manifest::parse(&manifest_text) else {
            eprintln!("the release {id}@{version} has a manifest that can't be read; skipping it");
            continue;
        };
        let schemes = match p.get("schemes") {
            Some(PropertyValue::IntegerArray(a)) => a.clone(),
            _ => Vec::new(),
        };
        let caps = Arc::new(Caps::from_manifest(&manifest));
        all.push(Release {
            id: PluginId::new(id),
            version: semver::Version::parse(&version).unwrap_or(semver::Version::new(0, 0, 0)),
            state: ReleaseState::parse(&s("state").unwrap_or_default()),
            approved: matches!(p.get("approved"), Some(PropertyValue::Boolean(true))),
            schemes,
            views: s("views").and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_else(|| serde_json::json!({ "views": [] })),
            package: s("package"),
            has_wasm: matches!(p.get("wasm"), Some(PropertyValue::Boolean(true))),
            caps,
            manifest,
            manifest_text,
        });
    }
    registry::replace_all(all);
    Ok(())
}

async fn save(graph: &Graph, r: &Release) -> Result<(), WriteError> {
    let q = query!(
        "MERGE (r:PluginRelease {id: $id, version: $version}) \
         SET r.state = $state, r.approved = $approved, r.alias = $alias, r.schemes = $schemes, r.views = $views, \
         r.manifest = $manifest, r.package = $package, r.wasm = $wasm"
    )
    .param("id", r.id.as_str())
    .param("version", r.version.to_string())
    .param("state", r.state.as_str())
    .param("approved", r.approved)
    .param("alias", r.manifest.alias.clone())
    .param("schemes", PropertyValue::IntegerArray(r.schemes.clone()))
    .param("views", serde_json::to_string(&r.views).unwrap_or_default())
    .param("manifest", r.manifest_text.clone())
    .param("package", r.package.clone().map(PropertyValue::String).unwrap_or(PropertyValue::Null))
    .param("wasm", r.has_wasm);
    execute(graph, &q).await.map_err(db)?;
    if let Some(h) = &r.package {
        let q = query!(
            "MATCH (r:PluginRelease {id: $id, version: $version}) MERGE (b:BlobRef {hash: $h}) MERGE (b)-[:USED_BY]->(r)"
        )
        .param("id", r.id.as_str())
        .param("version", r.version.to_string())
        .param("h", h.clone());
        execute(graph, &q).await.map_err(db)?;
    }
    registry::upsert(r.clone());
    schema::touch();
    Ok(())
}

/// An active, approved release of `pkg`, whose package is stored as
/// `hash`, without recording it anywhere.
pub fn release_from(pkg: &Package, hash: &str) -> Release {
    release_of(pkg, hash, ReleaseState::Active, true)
}

fn release_of(pkg: &Package, hash: &str, state: ReleaseState, approved: bool) -> Release {
    Release {
        id: pkg.id(),
        version: pkg.manifest.semver(),
        state,
        approved,
        schemes: Vec::new(),
        manifest: pkg.manifest.clone(),
        manifest_text: pkg.manifest_text.clone(),
        views: pkg.views.clone(),
        package: Some(hash.to_string()),
        has_wasm: pkg.wasm.is_some(),
        caps: Arc::new(Caps::from_manifest(&pkg.manifest)),
    }
}

/// Every plugin `id` depends on, directly or not.
fn depends_on(id: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut todo = vec![id.to_string()];
    while let Some(p) = todo.pop() {
        if let Some(r) = registry::head(&PluginId::new(p)) {
            for d in r.manifest.dependencies.values() {
                if out.insert(d.id.clone()) {
                    todo.push(d.id.clone());
                }
            }
        }
    }
    out
}

fn check_dependencies(pkg: &Package) -> Result<(), WriteError> {
    let me = pkg.manifest.id.clone();
    let mut problems = Vec::new();
    for (alias, d) in &pkg.manifest.dependencies {
        let range = semver::VersionReq::parse(&d.version).map_err(invalid)?;
        match registry::head(&PluginId::new(d.id.clone())) {
            None => problems.push(format!("it needs '{}' ({alias}), which isn't installed", d.id)),
            Some(r) if r.state == ReleaseState::Uninstalling => problems.push(format!("it needs '{}', which is being removed", d.id)),
            Some(r) if !range.matches(&r.version) => {
                problems.push(format!("it needs '{}' {}, but version {} is installed", d.id, d.version, r.version))
            }
            Some(_) => {}
        }
        if d.id == me || depends_on(&d.id).contains(&me) {
            problems.push(format!("it and '{}' would depend on each other", d.id));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(refused(format!("The plugin can't be installed: {}.", problems.join("; "))))
    }
}

/// Checks the views and summaries of `rel` against `schema`, before
/// anything is published, under a name nothing else uses.
fn check_presentation(rel: &Release, schema: &stemma_scheme::Schema) -> Result<(), WriteError> {
    let probe = PluginId::new(format!("probe:{}", rel.id));
    let used: BTreeSet<&str> = schema.uses.iter().map(|u| u.plugin.as_str()).collect();
    let pins: BTreeMap<String, i64> = schema::installed_current()
        .iter()
        .filter(|p| used.contains(p.plugin.as_str()))
        .map(|p| (p.plugin.as_str().to_string(), p.scheme))
        .collect();
    schema::cache_insert(Published { plugin: probe.clone(), scheme: 1, source: rel.version.to_string(), hash: String::new(), pins, ir: schema.clone() });
    let r = (|| {
        views::check(&rel.views, &probe, &[1]).map_err(invalid)?;
        for s in &rel.manifest.summaries {
            schema::check_selection(&probe, &s.entity, None, 1, &s.select).map_err(|e| invalid(format!("the summary of {}: {e:#}", s.entity)))?;
        }
        Ok(())
    })();
    schema::cache_remove(&probe);
    r
}

/// Installs a package. `default` marks a default plugin on first start,
/// which is approved without asking (D42).
pub async fn install(graph: &Graph, bytes: Vec<u8>, default: bool) -> Result<Outcome, WriteError> {
    let pkg = package::read(&bytes).map_err(invalid)?;
    if let Some(w) = &pkg.wasm {
        runtime::prepare(w.clone()).await.map_err(|m| invalid(format!("plugin.wasm can't be used: {m}")))?;
    }
    let id = pkg.id();
    let version = pkg.manifest.semver();
    if registry::releases(&id).iter().any(|r| r.version == version && r.state != ReleaseState::PendingApproval) {
        return Err(refused(format!("Version {version} of this plugin is already installed.")));
    }
    let head = registry::head(&id);
    if let Some(h) = &head {
        match h.state {
            ReleaseState::Disabled => return Err(refused("This plugin is turned off. Turn it on before installing a new version.")),
            ReleaseState::Uninstalling => return Err(refused("This plugin is being removed.")),
            _ => {}
        }
        if version < h.version {
            return Err(refused(format!("Version {} is already installed, which is newer.", h.version)));
        }
    }
    check_dependencies(&pkg)?;
    install::check_schema(&id, &pkg.schema).map_err(invalid)?;
    let stored = crate::blobs::put_bytes(bytes).await.map_err(db)?;
    let approved = default || head.as_ref().is_some_and(|h| h.approved && !pkg.manifest.capabilities.wider_than(&h.manifest.capabilities));
    let rel = release_of(&pkg, &stored.hash, ReleaseState::PendingApproval, approved);
    check_presentation(&rel, &pkg.schema)?;
    if !approved {
        for old in registry::releases(&id).into_iter().filter(|r| r.state == ReleaseState::PendingApproval) {
            forget_release(graph, &old).await?;
        }
        save(graph, &rel).await?;
        return Ok(Outcome {
            id,
            version: version.to_string(),
            state: rel.state.as_str().into(),
            scheme: None,
            publication: None,
            republished: Vec::new(),
        });
    }
    activate(graph, rel, &pkg).await
}

/// Points `rel` at a package stored again under `hash`, after its old file
/// went missing (see `plugins::repair_defaults`).
pub async fn repoint(graph: &Graph, rel: &Release, hash: &str) -> Result<(), WriteError> {
    let q = query!("MATCH (b:BlobRef)-[u:USED_BY]->(r:PluginRelease {id: $id, version: $version}) DELETE u")
        .param("id", rel.id.as_str())
        .param("version", rel.version.to_string());
    execute(graph, &q).await.map_err(db)?;
    let mut fixed = rel.clone();
    fixed.package = Some(hash.to_string());
    save(graph, &fixed).await?;
    runtime::forget(&fixed.key());
    Ok(())
}

/// Approves the plugin's waiting release and activates it.
pub async fn approve(graph: &Graph, id: &PluginId) -> Result<Outcome, WriteError> {
    let pending = registry::pending(id).ok_or_else(|| WriteError::NotFound("Nothing is waiting for approval for this plugin.".into()))?;
    let hash = pending.package.clone().ok_or_else(|| WriteError::NotFound("The waiting release has no package.".into()))?;
    let pkg = package::read(&package_bytes(&hash).await.map_err(db)?).map_err(invalid)?;
    check_dependencies(&pkg)?;
    install::check_schema(id, &pkg.schema).map_err(invalid)?;
    let mut rel = (*pending).clone();
    rel.approved = true;
    activate(graph, rel, &pkg).await
}

async fn forget_release(graph: &Graph, r: &Release) -> Result<(), WriteError> {
    let q = query!("MATCH (r:PluginRelease {id: $id, version: $version}) DETACH DELETE r")
        .param("id", r.id.as_str())
        .param("version", r.version.to_string());
    execute(graph, &q).await.map_err(db)?;
    runtime::forget(&r.key());
    let mut all: Vec<Release> = Vec::new();
    for p in registry::heads().iter().map(|h| h.id.clone()).chain([r.id.clone()]).collect::<BTreeSet<_>>() {
        for x in registry::releases(&p) {
            if !(x.id == r.id && x.version == r.version) {
                all.push((*x).clone());
            }
        }
    }
    registry::replace_all(all);
    Ok(())
}

/// The local schemes `rel` can serve (D32).
fn schemes_for(rel: &Release, schema: &stemma_scheme::Schema) -> Vec<i64> {
    let hash = stemma_scheme::structural_hash(schema);
    let current = schema::current_version(&rel.id).ok();
    schema::schemes_of(&rel.id)
        .iter()
        .filter(|p| p.hash == hash || Some(p.scheme) == current || rel.manifest.migrates_from(&p.source))
        .map(|p| p.scheme)
        .collect()
}

/// What breaks for plugins that depend on `id` if it becomes `pkg`.
fn breaks(id: &PluginId, pkg: &Package) -> Vec<String> {
    let mut out = Vec::new();
    let version = pkg.manifest.semver();
    for d in registry::dependents(id) {
        let Some(dep) = d.manifest.dependencies.values().find(|x| x.id == id.as_str()) else { continue };
        if !semver::VersionReq::parse(&dep.version).is_ok_and(|r| r.matches(&version)) {
            out.push(format!("'{}' needs '{}' {}", d.name(), pkg.manifest.name(), dep.version));
            continue;
        }
        let Ok(cur) = schema::current_version(&d.id).and_then(|s| schema::published(&d.id, s)) else { continue };
        if let Err(e) = install::recheck_dependent(&cur, id, &pkg.schema) {
            out.push(format!("'{}' would no longer fit: {e:#}", d.name()));
        }
    }
    out
}

/// Publishes again every plugin pinned to an older scheme of `changed`,
/// and so on down (D16).
async fn republish_dependents(graph: &Graph, changed: &PluginId, out: &mut Vec<(PluginId, i64)>) -> Result<(), WriteError> {
    let mut todo = vec![changed.clone()];
    while let Some(p) = todo.pop() {
        let now = schema::current_version(&p).map_err(invalid)?;
        for d in registry::dependents(&p) {
            let Ok(cur) = schema::current_version(&d.id).and_then(|s| schema::published(&d.id, s)) else { continue };
            if cur.pins.get(p.as_str()) == Some(&now) {
                continue;
            }
            let scheme = install::republish(graph, &d.id).await.map_err(invalid)?;
            if let Some(head) = registry::head(&d.id) {
                let mut h = (*head).clone();
                if !h.schemes.contains(&scheme) {
                    h.schemes.push(scheme);
                }
                save(graph, &h).await?;
            }
            out.push((d.id.clone(), scheme));
            todo.push(d.id.clone());
        }
    }
    Ok(())
}

async fn activate(graph: &Graph, mut rel: Release, pkg: &Package) -> Result<Outcome, WriteError> {
    let id = rel.id.clone();
    let broken = breaks(&id, pkg);
    if !broken.is_empty() {
        return Err(refused(format!("This version can't be installed, because other plugins depend on this one: {}.", broken.join("; "))));
    }
    let was = registry::head(&id);
    let publication = install::publish(graph, &id, &pkg.schema, &rel.version.to_string()).await.map_err(invalid)?;
    let mut republished = Vec::new();
    if matches!(publication, Publication::New { .. }) && was.is_some() {
        republish_dependents(graph, &id, &mut republished).await?;
    }
    rel.schemes = schemes_for(&rel, &pkg.schema);
    views::check(&rel.views, &id, &rel.schemes).map_err(invalid)?;
    rel.state = ReleaseState::Active;
    rel.approved = true;
    if let Some(w) = &was {
        let mut old = (**w).clone();
        old.state = ReleaseState::Inactive;
        save(graph, &old).await?;
    }
    for p in registry::releases(&id).into_iter().filter(|r| r.state == ReleaseState::PendingApproval && r.version != rel.version) {
        forget_release(graph, &p).await?;
    }
    save(graph, &rel).await?;
    if !pkg.schema.scalars.is_empty() {
        let g = graph.clone();
        tokio::spawn(async move {
            if let Err(e) = crate::admin::reindex(&g, None).await {
                eprintln!("couldn't rebuild the search keys after installing a plugin: {e}");
            }
        });
    }
    let (scheme, kind) = match publication {
        Publication::New { scheme } => (scheme, "new"),
        Publication::MetadataUpdated { scheme } => (scheme, "metadata"),
        Publication::Unchanged { scheme } => (scheme, "unchanged"),
    };
    Ok(Outcome {
        id,
        version: rel.version.to_string(),
        state: rel.state.as_str().into(),
        scheme: Some(scheme),
        publication: Some(kind.into()),
        republished,
    })
}

/// Turns a plugin off (hooks and functions stop) or back on (4b).
pub async fn set_enabled(graph: &Graph, id: &PluginId, on: bool) -> Result<String, WriteError> {
    let head = registry::head(id).ok_or_else(|| WriteError::NotFound(format!("There is no plugin '{id}'.")))?;
    let mut h = (*head).clone();
    h.state = match (h.state, on) {
        (ReleaseState::Active | ReleaseState::Disabled, true) => ReleaseState::Active,
        (ReleaseState::Active | ReleaseState::Disabled, false) => ReleaseState::Disabled,
        _ => return Err(refused("This plugin is being removed.")),
    };
    save(graph, &h).await?;
    Ok(h.state.as_str().into())
}

/// How many top-level records `id` has.
pub async fn count_records(graph: &Graph, id: &PluginId) -> Result<i64, WriteError> {
    let q = query!("MATCH (n:Obj {_plugin: $p, _root: true}) RETURN count(n) AS c").param("p", id.as_str());
    let r = execute(graph, &q).await.map_err(db)?;
    Ok(r.rows.first().and_then(|row| match row.columns.get("c") {
        Some(RowValue::Scalar(PropertyValue::Integer(i))) => Some(*i),
        _ => None,
    }).unwrap_or(0))
}

/// Starts removing a plugin (D7). Returns the removal job, if records had
/// to be deleted first.
pub async fn uninstall(graph: &Graph, id: &PluginId, purge: bool) -> Result<Option<uuid::Uuid>, WriteError> {
    let head = registry::head(id).ok_or_else(|| WriteError::NotFound(format!("There is no plugin '{id}'.")))?;
    let dependents: Vec<String> = registry::dependents(id).iter().map(|d| d.name().to_string()).collect();
    if !dependents.is_empty() {
        return Err(refused(format!("Other plugins depend on this one: {}. Remove them first.", dependents.join(", "))));
    }
    let q = query!("MATCH (x:Obj)-[:MEMBER]->(n:Obj {_plugin: $p}) RETURN x._id AS id LIMIT 1").param("p", id.as_str());
    if !execute(graph, &q).await.map_err(db)?.rows.is_empty() {
        return Err(refused("Some of this plugin's records are merged with others. Unmerge them first."));
    }
    let records = count_records(graph, id).await?;
    if records > 0 && !purge {
        return Err(refused(format!("This plugin still has {records} records. Delete them first, or remove it with purge.")));
    }
    let mut h = (*head).clone();
    h.state = ReleaseState::Uninstalling;
    save(graph, &h).await?;
    if records == 0 {
        finish_uninstall(graph, id).await?;
        return Ok(None);
    }
    crate::jobs::uninstall::start(graph, id).await.map(Some)
}

/// Removes everything left of a plugin once its records are gone.
pub async fn finish_uninstall(graph: &Graph, id: &PluginId) -> Result<(), WriteError> {
    for q in [
        query!("MATCH (n:SchemeEntity {plugin: $p}) DETACH DELETE n"),
        query!("MATCH (n:SchemeType {plugin: $p}) DETACH DELETE n"),
        query!("MATCH (n:SchemeScalar {plugin: $p}) DETACH DELETE n"),
        query!("MATCH (n:SchemeHop {plugin: $p}) DETACH DELETE n"),
        query!("MATCH (n:SchemeTrigger {plugin: $p}) DETACH DELETE n"),
        query!("MATCH (n:Scheme {plugin: $p}) DETACH DELETE n"),
        query!("MATCH (n:PluginRelease {id: $p}) DETACH DELETE n"),
    ] {
        execute(graph, &q.param("p", id.as_str())).await.map_err(db)?;
    }
    for r in registry::releases(id) {
        runtime::forget(&r.key());
    }
    registry::remove_plugin(id);
    schema::cache_remove(id);
    Ok(())
}

/// What `GET /plugins` shows of one release.
pub fn describe(r: &Release) -> serde_json::Value {
    serde_json::json!({
        "id": r.id,
        "alias": r.manifest.alias,
        "title": r.name(),
        "version": r.version.to_string(),
        "state": r.state.as_str(),
        "approved": r.approved,
        "schemes": r.schemes,
        "hasCode": r.has_wasm,
        "package": r.package,
        "capabilities": {
            "read": r.manifest.capabilities.read,
            "write": r.manifest.capabilities.write,
            "call": r.manifest.capabilities.call,
            "hook": r.manifest.capabilities.hook,
            "relink": r.manifest.capabilities.relink,
            "import": r.manifest.capabilities.import,
        },
        "functions": r.manifest.functions.iter().map(|f| super::functions::describe(r, f)).collect::<Vec<_>>(),
    })
}
