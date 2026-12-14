/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Plugins (phase 4): packages, the plugin lifecycle, the WASM runtime,
//! hooks and functions.
//!
//! No plugin is privileged: stemma-default is simply the usual default, named in
//! `STEMMA_DEFAULT_PLUGINS` (a comma-separated list of plugin directories
//! or `.stemma` packages). Defaults are installed once, on the first start
//! against an empty database, and are approved automatically (D42). After
//! that, a `defaults_applied` flag stops them being installed again, so
//! removing a default plugin later sticks. On every start the default
//! plugins' stored packages are checked, and one whose file has gone
//! missing is put back from its folder.
//!
//! This module writes plugin bookkeeping (`:PluginRelease`, the flag)
//! directly, as the plugin lifecycle is one of the modules allowed to.

pub mod caps;
pub mod functions;
pub mod hooks;
pub mod lifecycle;
pub mod manifest;
pub mod package;
pub mod registry;
pub mod runtime;
pub mod scalars;
pub mod views;

pub use manifest::{Dependency, Manifest};

use crate::install::Publication;
use crate::schema::{self, PluginId};
use anyhow::{anyhow, bail, Context, Result};
use neo4rs::Graph;
use query_builder::neo4rs::execute;
use query_builder::query;
use query_builder::values::PropertyValue;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use stemma_scheme::Schema;

/// A plugin directory, read and parsed.
#[derive(Debug, Clone)]
pub struct PluginDir {
    pub path: PathBuf,
    pub manifest: Manifest,
    pub schema: Schema,
    pub views: serde_json::Value,
}

impl PluginDir {
    pub fn id(&self) -> PluginId {
        PluginId::new(self.manifest.id.clone())
    }
}

pub fn load_dir(path: &Path) -> Result<PluginDir> {
    let ctx = || format!("the plugin in {}", path.display());
    let read = |name: &str| {
        std::fs::read_to_string(path.join(name)).with_context(|| format!("couldn't read {name}")).with_context(ctx)
    };
    let manifest = Manifest::parse(&read("manifest.toml")?).with_context(ctx)?;
    let src = read("schema.scheme")?;
    let schema = stemma_scheme::parse(&src).map_err(|errors| {
        let lines: Vec<String> = errors.iter().map(|e| format!("  schema.scheme:{}", e.render(&src))).collect();
        anyhow!("{} has problems:\n{}", ctx(), lines.join("\n"))
    })?;
    manifest.check_dependencies(&schema).with_context(ctx)?;
    let views = match std::fs::read_to_string(path.join("views.json")) {
        Ok(text) => serde_json::from_str(&text).context("views.json isn't valid JSON").with_context(ctx)?,
        Err(_) => serde_json::json!({ "views": [] }),
    };
    Ok(PluginDir { path: path.to_path_buf(), manifest, schema, views })
}

/// `STEMMA_DEFAULT_PLUGINS`, split on commas.
pub fn default_plugin_paths() -> Vec<PathBuf> {
    std::env::var("STEMMA_DEFAULT_PLUGINS")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// Orders plugins so each comes after the plugins it uses.
pub fn install_order(mut dirs: Vec<PluginDir>) -> Result<Vec<PluginDir>> {
    let mut ordered = Vec::new();
    let mut placed: BTreeSet<String> = BTreeSet::new();
    let ids: BTreeSet<String> = dirs.iter().map(|d| d.manifest.id.clone()).collect();
    while !dirs.is_empty() {
        let ready = dirs.iter().position(|d| {
            d.schema.uses.iter().all(|u| placed.contains(&u.plugin) || !ids.contains(&u.plugin))
        });
        match ready {
            Some(i) => {
                let d = dirs.remove(i);
                placed.insert(d.manifest.id.clone());
                ordered.push(d);
            }
            None => {
                let names: Vec<_> = dirs.iter().map(|d| d.manifest.id.as_str()).collect();
                bail!("the default plugins depend on each other in a circle: {}", names.join(", "));
            }
        }
    }
    Ok(ordered)
}

/// Installs a plugin directory as an approved release, as a default
/// plugin is (D42).
pub async fn install_dir(graph: &Graph, dir: &PluginDir) -> Result<Publication> {
    let id = dir.id();
    let bytes = package::pack_dir(&dir.path).with_context(|| format!("couldn't pack '{id}'"))?;
    let done = lifecycle::install(graph, bytes, true).await.map_err(|e| anyhow!("couldn't install '{id}': {e}"))?;
    done.publication().ok_or_else(|| anyhow!("'{id}' was installed but not activated"))
}

async fn defaults_applied(graph: &Graph) -> Result<bool> {
    let r = execute(graph, &query!("MATCH (s:StemmaState {key: 'defaultsApplied'}) RETURN s.value AS v")).await?;
    Ok(!r.rows.is_empty())
}

/// Installs the default plugins, once.
pub async fn apply_defaults(graph: &Graph) -> Result<Vec<(PluginId, Publication)>> {
    if defaults_applied(graph).await.context("couldn't check whether the default plugins are installed")? {
        return Ok(Vec::new());
    }
    let mut dirs = Vec::new();
    for path in default_plugin_paths() {
        if path.is_file() {
            let bytes = std::fs::read(&path).with_context(|| format!("couldn't read {}", path.display()))?;
            let pkg = package::read(&bytes).with_context(|| format!("the package {}", path.display()))?;
            dirs.push(PluginDir { path: path.clone(), manifest: pkg.manifest, schema: pkg.schema, views: pkg.views });
        } else {
            dirs.push(load_dir(&path)?);
        }
    }
    let mut done = Vec::new();
    for dir in install_order(dirs)? {
        let publication = if dir.path.is_file() {
            let bytes = std::fs::read(&dir.path)?;
            let id = dir.id();
            lifecycle::install(graph, bytes, true)
                .await
                .map_err(|e| anyhow!("couldn't install '{id}': {e}"))?
                .publication()
                .ok_or_else(|| anyhow!("'{id}' was installed but not activated"))?
        } else {
            install_dir(graph, &dir).await?
        };
        done.push((dir.id(), publication));
    }
    execute(
        graph,
        &query!("MERGE (s:StemmaState {key: 'defaultsApplied'}) SET s.value = true, s.plugins = $plugins")
            .param("plugins", PropertyValue::StringArray(done.iter().map(|(id, _)| id.as_str().to_string()).collect())),
    )
    .await
    .context("couldn't record that the default plugins are installed")?;
    Ok(done)
}

/// The bytes of the default plugin at `path`, a folder or a package.
fn default_package(path: &Path) -> Result<Vec<u8>> {
    if path.is_file() {
        std::fs::read(path).with_context(|| format!("couldn't read {}", path.display()))
    } else {
        package::pack_dir(path)
    }
}

/// Puts back the stored package of an installed default plugin whose file
/// has gone missing, as happens when the file folder is cleared but the
/// database is kept. Without its package the plugin can't run, and every
/// import or function of it fails.
///
/// A package is only put back when it is the same plugin, version,
/// manifest and schema as the installed one, so this never changes what
/// is installed; otherwise the server says what to do instead.
pub async fn repair_defaults(graph: &Graph) -> Result<Vec<PluginId>> {
    let mut fixed = Vec::new();
    for path in default_plugin_paths() {
        let bytes = match default_package(&path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("Couldn't check the default plugin in {}: {e:#}", path.display());
                continue;
            }
        };
        let pkg = match package::read(&bytes) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("Couldn't check the default plugin in {}: {e:#}", path.display());
                continue;
            }
        };
        let id = pkg.id();
        let version = pkg.manifest.semver();
        let Some(rel) = registry::releases(&id).into_iter().find(|r| r.version == version) else { continue };
        let Some(hash) = rel.package.clone() else { continue };
        if crate::blobs::store().stat(&hash).await.map_err(|e| anyhow!("{e}"))?.is_some() {
            continue;
        }
        let same_schema = schema::schemes_of(&id).iter().any(|p| p.hash == stemma_scheme::structural_hash(&pkg.schema));
        if pkg.wasm.is_none() && rel.has_wasm {
            eprintln!("The stored copy of the plugin '{}' is missing. Build it in {} and start the server again to put it back.", rel.name(), path.display());
            continue;
        }
        if rel.manifest_text.trim() != pkg.manifest_text.trim() || !same_schema {
            eprintln!(
                "The stored copy of the plugin '{}' is missing, and the one in {} has changed since it was installed, so it wasn't put back. Raise its version number to install it as an upgrade, or clear the database to start again.",
                rel.name(),
                path.display()
            );
            continue;
        }
        let stored = crate::blobs::put_bytes(bytes).await.map_err(|e| anyhow!("couldn't store the plugin '{}' again: {e}", rel.name()))?;
        lifecycle::repoint(graph, &rel, &stored.hash).await.map_err(|e| anyhow!("couldn't repair the plugin '{}': {e}", rel.name()))?;
        fixed.push(id);
    }
    Ok(fixed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/stemma-default");

    #[test]
    fn the_default_plugin_directory_loads() {
        let d = load_dir(Path::new(DEFAULT_DIR)).unwrap();
        assert_eq!(d.manifest.id, "github.com/writedan/stemma-default");
        assert_eq!(d.manifest.alias, "stemma");
        assert_eq!(d.manifest.name(), "Stemma's standard records");
        assert!(d.schema.entities.iter().any(|e| e.name == "Person"));
        assert!(d.views["views"].is_array());
    }

    fn manifest(deps: &str) -> Manifest {
        Manifest::parse(&format!(
            "id = \"github.com/x/y\"\nalias = \"y\"\nversion = \"1.0.0\"\nir_version = 1\n[dependencies]\n{deps}"
        ))
        .unwrap()
    }

    #[test]
    fn dependencies_must_match_use_lines() {
        let schema = stemma_scheme::parse("use g = \"github.com/x/g\" ^1;").unwrap();
        manifest("g = { id = \"github.com/x/g\", version = \"^1\" }").check_dependencies(&schema).unwrap();
        let e = manifest("g = { id = \"github.com/x/g\", version = \"^2\" }").check_dependencies(&schema).unwrap_err();
        assert!(e.to_string().contains("don't match"), "{e}");
        assert!(manifest("").check_dependencies(&schema).is_err());
        manifest("").check_dependencies(&stemma_scheme::parse("").unwrap()).unwrap();
    }

    #[test]
    fn manifests_are_checked() {
        assert!(Manifest::parse("id = \"host\"\nalias = \"h\"\nversion = \"1.0.0\"\nir_version = 1").is_err());
        assert!(Manifest::parse("id = \"local:x\"\nalias = \"h\"\nversion = \"1.0.0\"\nir_version = 1").is_err());
        assert!(Manifest::parse("id = \"a/b\"\nalias = \"h\"\nversion = \"one\"\nir_version = 1").is_err());
        assert!(Manifest::parse("id = \"a/b\"\nalias = \"h\"\nversion = \"1.0.0\"\nir_version = 2").is_err());
        assert_eq!(Manifest::parse("id = \"a/b\"\nalias = \"h\"\nversion = \"1.0.0\"\nir_version = 1").unwrap().name(), "h");
        assert_eq!(Manifest::parse("id = \"a/b\"\nalias = \"h\"\ntitle = \" \"\nversion = \"1.0.0\"\nir_version = 1").unwrap().name(), "h");
    }

    #[test]
    fn plugins_install_after_their_dependencies() {
        let dir = |id: &str, uses: &str| PluginDir {
            path: PathBuf::new(),
            manifest: Manifest::parse(&format!("id = \"{id}\"\nalias = \"a\"\nversion = \"1.0.0\"\nir_version = 1")).unwrap(),
            schema: stemma_scheme::parse(uses).unwrap(),
            views: serde_json::json!({}),
        };
        let order = install_order(vec![dir("b", "use a = \"a\" ^1;"), dir("a", ""), dir("c", "use b = \"b\" ^1;")]).unwrap();
        let ids: Vec<_> = order.iter().map(|d| d.manifest.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "c"]);
        assert!(install_order(vec![dir("a", "use b = \"b\" ^1;"), dir("b", "use a = \"a\" ^1;")]).is_err());
    }
}