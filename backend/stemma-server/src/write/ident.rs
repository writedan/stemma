/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Identifier keys (2a, D25): `(:IdentKey {k: "<plugin>|<entity>|<value>"})-[:IDENTIFIES]->(root)`.
//!
//! A root's keys are the values at the end of its entity's `identify`
//! chain. They are brought up to date inside each op that could change
//! them, not at commit, so a lookup later in the same transaction finds
//! them. The unique constraint on `k` catches two transactions claiming the
//! same identifier at once; the loser is retried, and the retry's check
//! reports the duplicate.

use super::nodes::{self, str_col, NodeRec};
use super::tree::{self, Tree};
use super::{ObjId, WriteCtx, WriteError};
use crate::schema::{self, PluginId};
use query_builder::query;
use query_builder::values::PropertyValue;
use std::collections::BTreeSet;

pub fn key(plugin: &PluginId, entity: &str, value: &str) -> String {
    format!("{plugin}|{entity}|{value}")
}

/// The identifier values of `tree`'s top node, which must be a root.
pub fn values(tree: &Tree) -> Result<Vec<String>, WriteError> {
    let top = &tree.nodes[&tree.top];
    let chain = schema::identify_chain(&top.plugin, &top.entity, top.scheme)?;
    let mut cur = vec![tree.top];
    for (hop, _) in &chain.hops {
        cur = cur.iter().flat_map(|id| tree.children_in(*id, hop)).collect();
    }
    let mut out = Vec::new();
    for id in cur {
        out.extend(scalar_values(tree.nodes[&id].props.get(&chain.terminal_property)));
    }
    Ok(out)
}

/// Normalizes an identifier the way it is stored, so a lookup by
/// `HTTPS://Example.com/a` finds `https://example.com/a`.
pub fn normalize(plugin: &PluginId, entity: &str, value: &str) -> Result<String, WriteError> {
    let version = schema::current_version(plugin)?;
    let chain = schema::identify_chain(plugin, entity, version)?;
    match chain.terminal.host_scalar() {
        Some(h) => match h.validate(&serde_json::Value::String(value.to_string())) {
            Ok(serde_json::Value::String(s)) => Ok(s),
            _ => Ok(value.to_string()),
        },
        None => Ok(value.to_string()),
    }
}

/// Brings the keys of `root` up to date with its identifier values. When
/// the identifier is on the root itself, only the root is read.
pub async fn sync(c: &mut WriteCtx, root: ObjId) -> Result<(), WriteError> {
    let top = nodes::read(c, root).await?;
    if !top.root || !schema::is_identifiable(&top.plugin, &top.entity, top.scheme)? {
        return Ok(());
    }
    let chain = schema::identify_chain(&top.plugin, &top.entity, top.scheme)?;
    let found = if chain.hops.is_empty() {
        scalar_values(top.props.get(&chain.terminal_property))
    } else {
        values(&tree::load(c, root).await?)?
    };
    let mut want = BTreeSet::new();
    for v in found {
        if !want.insert(key(&top.plugin, &top.entity, &v)) {
            return Err(WriteError::Invalid(format!("The identifier \"{v}\" is given twice on the same {}.", top.entity)));
        }
    }
    sync_keys(c, &top, want).await
}

fn scalar_values(p: Option<&PropertyValue>) -> Vec<String> {
    match p {
        Some(PropertyValue::String(s)) => vec![s.clone()],
        Some(PropertyValue::Integer(i)) => vec![i.to_string()],
        Some(PropertyValue::StringArray(a)) => a.clone(),
        _ => Vec::new(),
    }
}

async fn sync_keys(c: &mut WriteCtx, top: &NodeRec, want: BTreeSet<String>) -> Result<(), WriteError> {
    let fresh = c.created.contains(&top.id) && !c.keyed.contains(&top.id);
    let have: BTreeSet<String> = if fresh {
        BTreeSet::new()
    } else {
        let q = query!("MATCH (k:IdentKey)-[:IDENTIFIES]->(n:Obj {_id: $id}) RETURN k.k AS k").param("id", top.id.to_string());
        c.read(q).await?.rows.iter().filter_map(|r| str_col(r, "k")).collect()
    };

    let stale: Vec<String> = have.difference(&want).cloned().collect();
    if !stale.is_empty() {
        let q = query!("MATCH (k:IdentKey) WHERE k.k IN $ks DETACH DELETE k").param("ks", PropertyValue::StringArray(stale));
        c.write(q).await?;
        c.keyed.insert(top.id);
    }
    let new: Vec<String> = want.difference(&have).cloned().collect();
    if new.is_empty() {
        return Ok(());
    }
    let q = query!("MATCH (k:IdentKey)-[:IDENTIFIES]->(n:Obj) WHERE k.k IN $ks RETURN k.k AS k, n._id AS id")
        .param("ks", PropertyValue::StringArray(new.clone()));
    if let Some(row) = c.read(q).await?.rows.first() {
        let k = str_col(row, "k").unwrap_or_default();
        let value = k.splitn(3, '|').nth(2).unwrap_or_default().to_string();
        return Err(WriteError::Invalid(format!(
            "Another {} already has the identifier \"{value}\". Each identifier can only belong to one record.",
            top.entity
        )));
    }
    let q = query!("UNWIND $ks AS k MATCH (n:Obj {_id: $id}) CREATE (:IdentKey {k: k})-[:IDENTIFIES]->(n)")
        .param("ks", PropertyValue::StringArray(new))
        .param("id", top.id.to_string());
    c.write(q).await?;
    c.keyed.insert(top.id);
    Ok(())
}

/// Finds the root `plugin`'s `entity` with identifier `value`.
pub async fn lookup(c: &mut WriteCtx, plugin: &PluginId, entity: &str, value: &str) -> Result<ObjId, WriteError> {
    let k = key(plugin, entity, &normalize(plugin, entity, value)?);
    let q = query!("MATCH (k:IdentKey {k: $k})-[:IDENTIFIES]->(n:Obj) RETURN n._id AS id").param("k", k);
    c.read(q)
        .await?
        .rows
        .iter()
        .find_map(|r| nodes::id_col(r, "id"))
        .ok_or_else(|| WriteError::NotFound(format!("No {entity} has the identifier \"{value}\".")))
}

/// Removes every key pointing at `ids`.
pub async fn purge(c: &mut WriteCtx, ids: &[ObjId]) -> Result<(), WriteError> {
    let q = query!("MATCH (k:IdentKey)-[:IDENTIFIES]->(n:Obj) WHERE n._id IN $ids DETACH DELETE k")
        .param("ids", nodes::ids_param(ids));
    c.write(q).await?;
    Ok(())
}