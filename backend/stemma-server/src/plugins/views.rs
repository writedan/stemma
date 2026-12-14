/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! A plugin's views (3e): which fields of a record to show, in what order,
//! and how much of each to read. Clients use them to lay out a record
//! without knowing its plugin.
//!
//! ```json
//! { "views": [ { "entity": "Person", "name": "default",
//!                "order": ["names", "facts"],
//!                "select": [ { "field": "names", "select": [ { "field": "nameForms", "select": ["fullText"] } ] },
//!                            "facts" ] } ] }
//! ```
//!
//! Views carry no scheme number (D45): they belong to the release that
//! ships them, and are checked against every local scheme it serves when it
//! is activated.

use crate::schema::{self, PluginId, Selection};
use anyhow::{anyhow, bail, Result};
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Views {
    #[serde(default)]
    pub views: Vec<View>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct View {
    pub entity: String,
    pub name: String,
    #[serde(default)]
    pub order: Vec<String>,
    #[serde(default)]
    pub select: Selection,
}

/// Reads `views.json` and checks every view against `plugin`'s schemes in
/// `schemes`.
pub fn check(json: &serde_json::Value, plugin: &PluginId, schemes: &[i64]) -> Result<Views> {
    let views: Views = serde_json::from_value(json.clone()).map_err(|e| anyhow!("views.json can't be read: {e}"))?;
    let mut names = BTreeSet::new();
    for v in &views.views {
        let what = format!("the view '{}' of {}", v.name, v.entity);
        if v.name.trim().is_empty() {
            bail!("a view of {} has no name", v.entity);
        }
        if !names.insert((v.entity.clone(), v.name.clone())) {
            bail!("{what} is declared twice");
        }
        if schema::selection_depth(&v.select) > crate::read::MAX_DEPTH {
            bail!("{what} reads more than {} levels deep", crate::read::MAX_DEPTH);
        }
        for &scheme in schemes {
            if !schema::entity_exists(plugin, &v.entity, scheme)? {
                bail!("{what}: '{}' isn't one of this plugin's kinds of record", v.entity);
            }
            let fields = schema::entity_fields(plugin, &v.entity, scheme)?;
            let mut seen = BTreeSet::new();
            for f in &v.order {
                if !fields.iter().any(|d| &d.name == f) {
                    bail!("{what}: its order names '{f}', which a {} doesn't have", v.entity);
                }
                if !seen.insert(f) {
                    bail!("{what}: its order names '{f}' twice");
                }
            }
            schema::check_selection(plugin, &v.entity, None, scheme, &v.select).map_err(|e| anyhow!("{what}: {e}"))?;
        }
    }
    Ok(views)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::write::search::tests::load_default;
    use serde_json::json;

    #[test]
    fn the_default_views_are_valid() {
        let gx = load_default();
        let dir = crate::plugins::load_dir(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/stemma-default"))).unwrap();
        let views = check(&dir.views, &gx, &[1]).unwrap();
        for entity in ["Person", "Relationship", "Event", "Place", "Group", "Artifact", "Source", "Agent"] {
            assert!(views.views.iter().any(|v| v.entity == entity && v.name == "default"), "{entity} has no default view");
        }
    }

    #[test]
    fn the_default_manifest_and_summaries_are_valid() {
        let gx = load_default();
        let dir = crate::plugins::load_dir(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/stemma-default"))).unwrap();
        dir.manifest.check(&dir.schema, true).unwrap();
        assert!(dir.manifest.capabilities.relink && dir.manifest.capabilities.import);
        for s in &dir.manifest.summaries {
            schema::check_selection(&gx, &s.entity, None, 1, &s.select).unwrap_or_else(|e| panic!("the summary of {}: {e}", s.entity));
        }
    }

    #[test]
    fn bad_views_are_refused_with_a_reason() {
        let gx = load_default();
        let refused = |j: serde_json::Value| check(&j, &gx, &[1]).unwrap_err().to_string();
        assert!(refused(json!({ "views": [ { "entity": "Unicorn", "name": "default" } ] })).contains("Unicorn"));
        assert!(refused(json!({ "views": [ { "entity": "Person", "name": "default", "order": ["height"] } ] })).contains("height"));
        assert!(refused(json!({ "views": [ { "entity": "Person", "name": "default", "select": ["height"] } ] })).contains("height"));
        let twice = json!({ "views": [ { "entity": "Person", "name": "a" }, { "entity": "Person", "name": "a" } ] });
        assert!(refused(twice).contains("twice"));
        assert!(refused(json!({ "views": [ { "entity": "Person", "name": "a", "colour": "red" } ] })).contains("colour"));
    }
}
