/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! A plugin's `manifest.toml` (4a): who it is, what it depends on, what it
//! may touch, and what its WASM provides.
//!
//! Names of other plugins' entities and functions are written with the
//! aliases of the schema's `use` lines (`stemma::Person`); the plugin's own
//! are written bare (`Person`) or with its own alias.

use crate::read::MAX_DEPTH;
use crate::schema::{selection_depth, Selection};
use crate::write::Origin;
use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use stemma_scheme::Schema;

/// The generators the host provides (4h). Plugins may not reuse their names.
pub const HOST_GENERATORS: [&str; 3] = ["uuid", "uuidUrn", "now"];

/// A dependency as the manifest declares it: `alias = { id = "...",
/// version = "^1" }`. It must match the schema's `use alias = "id" ^1;`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    pub id: String,
    pub version: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capabilities {
    #[serde(default)]
    pub read: Vec<String>,
    #[serde(default)]
    pub write: Vec<String>,
    #[serde(default)]
    pub call: Vec<String>,
    #[serde(default)]
    pub hook: Vec<String>,
    #[serde(default)]
    pub relink: bool,
    #[serde(default)]
    pub import: bool,
    /// May the plugin read stored files and store new ones (D56)?
    #[serde(default)]
    pub files: bool,
    /// Generators written under `[capabilities]`, as in the spec's example;
    /// they are moved to the manifest's own `generators`.
    #[serde(default)]
    pub generators: Vec<String>,
}

impl Capabilities {
    /// Whether `self` asks for anything `other` doesn't, so an upgrade
    /// from `other` to `self` needs approving again (4b).
    pub fn wider_than(&self, other: &Capabilities) -> bool {
        let more = |a: &[String], b: &[String]| a.iter().any(|x| !b.contains(x));
        more(&self.read, &other.read)
            || more(&self.write, &other.write)
            || more(&self.call, &other.call)
            || more(&self.hook, &other.hook)
            || (self.relink && !other.relink)
            || (self.import && !other.import)
            || (self.files && !other.files)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FunctionKind {
    Query,
    Command,
    Import,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Param {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FunctionDecl {
    pub name: String,
    pub kind: FunctionKind,
    #[serde(default)]
    pub params: Vec<Param>,
    pub returns: Option<String>,
    pub display: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HookOp {
    Create,
    Patch,
    Delete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Before,
    After,
}

fn all_origins() -> Vec<String> {
    ["user", "function", "hook", "import", "migration"].map(String::from).to_vec()
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HookDecl {
    pub entity: String,
    pub ops: Vec<HookOp>,
    #[serde(default)]
    pub fields: Vec<String>,
    pub phase: Phase,
    #[serde(default = "all_origins")]
    pub origins: Vec<String>,
    #[serde(default)]
    pub batch: bool,
}

impl HookDecl {
    pub fn wants_origin(&self, o: Origin) -> bool {
        self.origins.iter().any(|x| x == o.as_str())
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SummaryDecl {
    pub entity: String,
    #[serde(default)]
    pub select: Selection,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Migrations {
    #[serde(default)]
    pub from: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    pub alias: String,
    /// The name people see in messages, in plain words. The alias is used
    /// when there is none.
    #[serde(default)]
    pub title: Option<String>,
    pub version: String,
    pub ir_version: u32,
    #[serde(default)]
    pub dependencies: BTreeMap<String, Dependency>,
    #[serde(default)]
    pub capabilities: Capabilities,
    #[serde(default)]
    pub generators: Vec<String>,
    #[serde(default)]
    pub functions: Vec<FunctionDecl>,
    #[serde(default)]
    pub hooks: Vec<HookDecl>,
    #[serde(default)]
    pub summaries: Vec<SummaryDecl>,
    #[serde(default)]
    pub migrations: Migrations,
}

fn is_name(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Manifest> {
        let mut m: Manifest = toml::from_str(text).context("manifest.toml can't be read")?;
        let moved = std::mem::take(&mut m.capabilities.generators);
        m.generators.extend(moved);
        if m.id.trim().is_empty() {
            bail!("the manifest's `id` is empty");
        }
        if m.id == crate::scalars::HOST_PLUGIN || m.id.starts_with("local:") {
            bail!("`{}` is reserved and can't be a plugin's ID", m.id);
        }
        if m.id.contains("::") {
            bail!("a plugin's ID can't contain `::`");
        }
        if !is_name(&m.alias) {
            bail!("the alias `{}` should be a single word of letters and digits", m.alias);
        }
        if m.title.as_deref().is_some_and(|t| t.trim().is_empty()) {
            m.title = None;
        }
        semver::Version::parse(&m.version).with_context(|| format!("`{}` isn't a valid version", m.version))?;
        if m.ir_version != stemma_scheme::IR_VERSION {
            bail!("the plugin is written for schema version {}, but this server understands version {}", m.ir_version, stemma_scheme::IR_VERSION);
        }
        for (alias, d) in &m.dependencies {
            semver::VersionReq::parse(&d.version)
                .with_context(|| format!("dependency `{alias}`'s version `{}` isn't a valid range", d.version))?;
        }
        for r in &m.migrations.from {
            semver::VersionReq::parse(r).with_context(|| format!("`[migrations] from` has `{r}`, which isn't a valid range"))?;
        }
        Ok(m)
    }

    /// The name people see: the title, or else the alias.
    pub fn name(&self) -> &str {
        self.title.as_deref().map(str::trim).unwrap_or(&self.alias)
    }

    pub fn semver(&self) -> semver::Version {
        semver::Version::parse(&self.version).unwrap_or(semver::Version::new(0, 0, 0))
    }

    /// The manifest's `[dependencies]` must say exactly what the schema's
    /// `use` headers say.
    pub fn check_dependencies(&self, schema: &Schema) -> Result<()> {
        let declared: BTreeSet<(String, String, String)> = self
            .dependencies
            .iter()
            .map(|(a, d)| (a.clone(), d.id.clone(), d.version.clone()))
            .collect();
        let used: BTreeSet<(String, String, String)> = schema
            .uses
            .iter()
            .map(|u| (u.alias.clone(), u.plugin.clone(), u.range.clone()))
            .collect();
        if declared == used {
            return Ok(());
        }
        let show = |s: &BTreeSet<(String, String, String)>| {
            if s.is_empty() {
                "nothing".to_string()
            } else {
                s.iter().map(|(a, i, v)| format!("{a} = \"{i}\" {v}")).collect::<Vec<_>>().join(", ")
            }
        };
        Err(anyhow!(
            "the manifest's [dependencies] ({}) don't match the schema's `use` lines ({})",
            show(&declared),
            show(&used)
        ))
    }

    /// Whether `migrate` can convert records saved by release `version`.
    pub fn migrates_from(&self, version: &str) -> bool {
        let Ok(v) = semver::Version::parse(version) else { return false };
        self.migrations.from.iter().filter_map(|r| semver::VersionReq::parse(r).ok()).any(|r| r.matches(&v))
    }

    /// The plugin ID an alias in this manifest stands for: its own alias,
    /// or one of its dependencies'.
    pub fn plugin_for_alias(&self, alias: &str) -> Option<String> {
        if alias == self.alias {
            return Some(self.id.clone());
        }
        self.dependencies.get(alias).map(|d| d.id.clone())
    }

    /// Splits `alias::Name` (or a bare own `Name`) into a plugin ID and a
    /// name. A full plugin ID (one with a `/` or `.`) may be used in place of
    /// an alias, so a plugin can name one it doesn't depend on, such as one
    /// whose entities it hooks.
    pub fn qualify(&self, name: &str) -> Result<(String, String)> {
        match name.rsplit_once("::") {
            None => Ok((self.id.clone(), name.to_string())),
            Some((ns, rest)) => {
                let plugin = self
                    .plugin_for_alias(ns)
                    .or_else(|| (ns.contains('/') || ns.contains('.')).then(|| ns.to_string()))
                    .ok_or_else(|| anyhow!("`{ns}` in `{name}` isn't this plugin, one it uses, or a plugin ID"))?;
                Ok((plugin, rest.to_string()))
            }
        }
    }

    /// Checks everything that can be checked without the database: what a
    /// package without WASM may declare, names, kinds and patterns.
    pub fn check(&self, schema: &Schema, has_wasm: bool) -> Result<()> {
        if !has_wasm {
            let mut extra = Vec::new();
            if !schema.scalars.is_empty() {
                extra.push("scalars");
            }
            if !self.summaries.is_empty() {
                extra.push("summaries");
            }
            if !self.functions.is_empty() {
                extra.push("functions");
            }
            if !self.hooks.is_empty() {
                extra.push("hooks");
            }
            if !self.generators.is_empty() {
                extra.push("generators");
            }
            if !self.migrations.from.is_empty() {
                extra.push("migrations");
            }
            if !extra.is_empty() {
                bail!("the plugin declares {} but has no plugin.wasm to provide them", extra.join(", "));
            }
        }
        let mut seen = BTreeSet::new();
        for g in &self.generators {
            if HOST_GENERATORS.contains(&g.as_str()) {
                bail!("the generator `{g}` is one of the host's; choose another name");
            }
            if !is_name(g) || !seen.insert(g) {
                bail!("the generator `{g}` is named badly or twice");
            }
        }
        for e in &schema.entities {
            for f in &e.fields {
                if let Some(g) = &f.generate {
                    if !HOST_GENERATORS.contains(&g.as_str()) && !self.generators.contains(g) {
                        bail!("`{}.{}` uses the generator `{g}`, which neither the host nor this plugin provides", e.name, f.name);
                    }
                }
            }
        }
        let mut names = BTreeSet::new();
        for f in &self.functions {
            if !is_name(&f.name) || !names.insert(&f.name) {
                bail!("the function `{}` is named badly or twice", f.name);
            }
            if f.kind == FunctionKind::Import && !self.capabilities.import {
                bail!("`{}` is an import, so the manifest needs `capabilities.import = true`", f.name);
            }
            let mut params = BTreeSet::new();
            for p in &f.params {
                if !is_name(&p.name) || !params.insert(&p.name) {
                    bail!("`{}` has a parameter named badly or twice: `{}`", f.name, p.name);
                }
                self.check_type(schema, &p.ty).with_context(|| format!("the parameter `{}` of `{}`", p.name, f.name))?;
            }
            if let Some(r) = &f.returns {
                self.check_type(schema, r).with_context(|| format!("what `{}` returns", f.name))?;
            }
        }
        for h in &self.hooks {
            if h.ops.is_empty() {
                bail!("a hook on `{}` lists no ops", h.entity);
            }
            if h.batch && h.phase == Phase::Before {
                bail!("a hook on `{}` runs before writes, so it can't be batched", h.entity);
            }
            for o in &h.origins {
                if !all_origins().contains(o) {
                    bail!("a hook on `{}` names the origin `{o}`, which doesn't exist", h.entity);
                }
            }
            let (plugin, entity) = self.qualify(&h.entity)?;
            if plugin == self.id {
                if entity != "*" && !schema.entities.iter().any(|e| e.name == entity) {
                    bail!("a hook names `{}`, which this plugin doesn't declare", h.entity);
                }
            } else if !self.capabilities.hook.iter().any(|g| glob_covers(self, g, &plugin, &entity)) {
                bail!("a hook on `{}` needs `capabilities.hook` to include it", h.entity);
            }
        }
        for s in &self.summaries {
            if !schema.entities.iter().any(|e| e.name == s.entity) {
                bail!("a summary names `{}`, which this plugin doesn't declare", s.entity);
            }
            if selection_depth(&s.select) > MAX_DEPTH {
                bail!("the summary of `{}` reads more than {MAX_DEPTH} levels deep", s.entity);
            }
        }
        for list in [&self.capabilities.read, &self.capabilities.write, &self.capabilities.hook, &self.capabilities.call] {
            for g in list {
                let (plugin, _) = self.qualify(g)?;
                if plugin == self.id {
                    bail!("`{g}` names this plugin's own entities, which it may always use");
                }
            }
        }
        Ok(())
    }

    /// A function's parameter or result type: `json`, a host scalar
    /// (`host::string`), an entity (`Person`, `alias::Person`), or a list of
    /// one of those (`[Person]`).
    fn check_type(&self, schema: &Schema, ty: &str) -> Result<()> {
        if let Some(inner) = ty.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
            return self.check_type(schema, inner.trim());
        }
        if ty == "json" || crate::scalars::HostScalar::from_name(ty).is_some() && ty.starts_with("host::") {
            return Ok(());
        }
        let (plugin, name) = self.qualify(ty)?;
        if plugin == self.id && !schema.entities.iter().any(|e| e.name == name) {
            bail!("`{ty}` isn't one of this plugin's entities");
        }
        Ok(())
    }
}

/// Whether the capability pattern `glob` (`alias::Entity` or `alias::*`)
/// covers `plugin`'s `entity`.
pub fn glob_covers(m: &Manifest, glob: &str, plugin: &str, entity: &str) -> bool {
    match m.qualify(glob) {
        Ok((p, e)) => p == plugin && (e == "*" || e == entity),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "id = \"github.com/x/y\"\nalias = \"y\"\nversion = \"1.0.0\"\nir_version = 1\n";

    fn manifest(rest: &str) -> Result<Manifest> {
        Manifest::parse(&format!("{HEAD}{rest}"))
    }

    fn schema(src: &str) -> Schema {
        stemma_scheme::parse(src).unwrap()
    }

    #[test]
    fn the_full_example_reads() {
        let m = Manifest::parse(
            r#"
id = "github.com/writedan/stemma-default"
alias = "stemma"
version = "1.0.0"
ir_version = 1

[dependencies]

[capabilities]
read = []
write = []
call = []
hook = []
relink = true
import = true

generators = []

[[functions]]
name = "merge"
kind = "command"
params = [ { name = "a", type = "stemma::Person" }, { name = "b", type = "stemma::Person" } ]
returns = "stemma::Person"
display = "Merge people"

[[functions]]
name = "importGedcomX"
kind = "import"

[[hooks]]
entity = "stemma::*"
ops = ["create", "patch", "delete"]
fields = []
phase = "after"
origins = ["user", "function"]
batch = true

[[summaries]]
entity = "Person"
select = [ { field = "names", select = [ { field = "nameForms", select = ["fullText"] } ] } ]

[migrations]
from = ["^1.0"]
"#,
        )
        .unwrap();
        assert_eq!(m.functions.len(), 2);
        assert!(m.hooks[0].batch && m.hooks[0].wants_origin(Origin::User) && !m.hooks[0].wants_origin(Origin::Hook));
        assert!(m.migrates_from("1.4.2") && !m.migrates_from("2.0.0"));
        assert_eq!(m.qualify("stemma::Person").unwrap(), ("github.com/writedan/stemma-default".into(), "Person".into()));
        let gx = schema("entity Person { names: [host::string] identify }");
        m.check(&gx, true).unwrap();
        let e = m.check(&gx, false).unwrap_err();
        assert!(e.to_string().contains("no plugin.wasm"), "{e}");
    }

    #[test]
    fn mistakes_are_caught() {
        let s = schema("entity Thing { id: host::string identify }");
        assert!(manifest("generators = [\"uuid\"]").unwrap().check(&s, true).is_err());
        assert!(manifest("[[functions]]\nname = \"go\"\nkind = \"import\"").unwrap().check(&s, true).is_err());
        assert!(manifest("[[hooks]]\nentity = \"Nope\"\nops = [\"create\"]\nphase = \"after\"").unwrap().check(&s, true).is_err());
        assert!(manifest("[[hooks]]\nentity = \"Thing\"\nops = [\"create\"]\nphase = \"before\"\nbatch = true").unwrap().check(&s, true).is_err());
        assert!(manifest("[[summaries]]\nentity = \"Other\"").unwrap().check(&s, true).is_err());
        assert!(manifest("colour = \"red\"").is_err());
        assert!(manifest("[migrations]\nfrom = [\"one\"]").is_err());
        let generated = schema("entity Thing { id: host::string identify generate(\"serial\") }");
        assert!(manifest("").unwrap().check(&generated, true).is_err());
        manifest("generators = [\"serial\"]").unwrap().check(&generated, true).unwrap();
    }

    #[test]
    fn foreign_hooks_need_the_capability() {
        let deps = "[dependencies]\ng = { id = \"github.com/x/g\", version = \"^1\" }\n";
        let s = schema("use g = \"github.com/x/g\" ^1;\nentity Thing { id: host::string identify }");
        let hook = "[[hooks]]\nentity = \"g::Person\"\nops = [\"patch\"]\nphase = \"after\"\n";
        assert!(manifest(&format!("{deps}{hook}")).unwrap().check(&s, true).is_err());
        let ok = format!("[capabilities]\nhook = [\"g::*\"]\n{deps}{hook}");
        manifest(&ok).unwrap().check(&s, true).unwrap();
        let by_id = "[capabilities]\nhook = [\"github.com/x/other::Note\"]\n[[hooks]]\nentity = \"github.com/x/other::Note\"\nops = [\"create\"]\nphase = \"after\"\n";
        manifest(by_id).unwrap().check(&s, true).unwrap();
        assert!(manifest("[[hooks]]\nentity = \"nobody::Note\"\nops = [\"create\"]\nphase = \"after\"").unwrap().check(&s, true).is_err());
    }

    #[test]
    fn wider_capabilities_are_noticed() {
        let a = Capabilities { read: vec!["g::Person".into()], ..Default::default() };
        let b = Capabilities { read: vec!["g::Person".into(), "g::Place".into()], ..Default::default() };
        assert!(b.wider_than(&a));
        assert!(!a.wider_than(&b));
        assert!(Capabilities { relink: true, ..Default::default() }.wider_than(&Capabilities::default()));
    }
}
