/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Plugins (phase 4): packages, the plugin lifecycle, the WASM runtime,
//! hooks and functions.
//!
//! No plugin is privileged: GEDCOM-X is simply the usual default, named in
//! `STEMMA_DEFAULT_PLUGINS` (a comma-separated list of plugin directories
//! or `.stemma` packages). Defaults are installed once, on the first start
//! against an empty database, and are approved automatically (D42). After
//! that, a `defaults_applied` flag stops them being installed again, so
//! removing a default plugin later sticks.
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
use crate::schema::PluginId;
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

#[cfg(test)]
mod tests {
    use super::*;

    const GEDCOMX_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/gedcomx");

    #[test]
    fn the_gedcomx_directory_loads() {
        let d = load_dir(Path::new(GEDCOMX_DIR)).unwrap();
        assert_eq!(d.manifest.id, "github.com/writedan/stemma-gedcomx");
        assert_eq!(d.manifest.alias, "gedcomx");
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