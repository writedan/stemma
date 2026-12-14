/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! What a plugin may touch (D8, 4f), resolved from its manifest's
//! `[capabilities]` to plugin IDs.
//!
//! A plugin may always read and write its own entities. Anything else needs
//! a matching pattern: `alias::Entity` or `alias::*`. Being allowed to write
//! an entity includes being allowed to read it.

use super::manifest::Manifest;
use crate::schema::PluginId;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Pattern {
    plugin: String,
    name: String,
}

impl Pattern {
    fn covers(&self, plugin: &str, name: &str) -> bool {
        self.plugin == plugin && (self.name == "*" || self.name == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caps {
    pub plugin: PluginId,
    read: Vec<Pattern>,
    write: Vec<Pattern>,
    call: Vec<Pattern>,
    hook: Vec<Pattern>,
    pub relink: bool,
    pub import: bool,
    pub files: bool,
}

fn patterns(m: &Manifest, list: &[String]) -> Vec<Pattern> {
    list.iter()
        .filter_map(|g| m.qualify(g).ok())
        .map(|(plugin, name)| Pattern { plugin, name })
        .collect()
}

impl Caps {
    pub fn from_manifest(m: &Manifest) -> Caps {
        Caps {
            plugin: PluginId::new(m.id.clone()),
            read: patterns(m, &m.capabilities.read),
            write: patterns(m, &m.capabilities.write),
            call: patterns(m, &m.capabilities.call),
            hook: patterns(m, &m.capabilities.hook),
            relink: m.capabilities.relink,
            import: m.capabilities.import,
            files: m.capabilities.files,
        }
    }

    /// No capabilities beyond the plugin's own entities.
    pub fn own_only(plugin: PluginId) -> Caps {
        Caps { plugin, read: Vec::new(), write: Vec::new(), call: Vec::new(), hook: Vec::new(), relink: false, import: false, files: false }
    }

    pub fn is_own(&self, plugin: &PluginId) -> bool {
        &self.plugin == plugin
    }

    pub fn can_read(&self, plugin: &PluginId, entity: &str) -> bool {
        self.is_own(plugin) || self.read.iter().chain(&self.write).any(|p| p.covers(plugin.as_str(), entity))
    }

    pub fn can_write(&self, plugin: &PluginId, entity: &str) -> bool {
        self.is_own(plugin) || self.write.iter().any(|p| p.covers(plugin.as_str(), entity))
    }

    pub fn can_call(&self, plugin: &PluginId, function: &str) -> bool {
        self.is_own(plugin) || self.call.iter().any(|p| p.covers(plugin.as_str(), function))
    }

    pub fn can_hook(&self, plugin: &PluginId, entity: &str) -> bool {
        self.is_own(plugin) || self.hook.iter().any(|p| p.covers(plugin.as_str(), entity))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(extra: &str) -> Caps {
        let m = Manifest::parse(&format!(
            "id = \"github.com/x/dna\"\nalias = \"dna\"\nversion = \"1.0.0\"\nir_version = 1\n\
             [dependencies]\ng = {{ id = \"github.com/x/g\", version = \"^1\" }}\n[capabilities]\n{extra}"
        ))
        .unwrap();
        Caps::from_manifest(&m)
    }

    #[test]
    fn own_entities_are_always_allowed() {
        let c = caps("");
        let own = PluginId::new("github.com/x/dna");
        let g = PluginId::new("github.com/x/g");
        assert!(c.can_read(&own, "Sample") && c.can_write(&own, "Sample"));
        assert!(!c.can_read(&g, "Person") && !c.can_write(&g, "Person"));
    }

    #[test]
    fn patterns_name_entities_or_everything() {
        let c = caps("read = [\"g::Person\"]\nwrite = [\"g::Name\"]\ncall = [\"g::merge\"]\nhook = [\"g::*\"]");
        let g = PluginId::new("github.com/x/g");
        assert!(c.can_read(&g, "Person") && c.can_read(&g, "Name"));
        assert!(!c.can_read(&g, "Place"));
        assert!(c.can_write(&g, "Name") && !c.can_write(&g, "Person"));
        assert!(c.can_call(&g, "merge") && !c.can_call(&g, "split"));
        assert!(c.can_hook(&g, "Anything"));
    }
}
