/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! A node and everything it owns, loaded level by level. Ownership is
//! judged per node from its own scheme, so a ref is never followed into
//! another record.

use super::nodes::{ids_param, str_col, NodeRec};
use super::{ObjId, WriteCtx, WriteError};
use query_builder::query;
use query_builder::values::RowValue;
use std::collections::HashMap;

const MAX_LEVELS: usize = 64;

#[derive(Debug, Clone)]
pub struct Tree {
    pub top: ObjId,
    pub nodes: HashMap<ObjId, NodeRec>,
    /// Owned children of each node, by field, in no particular order.
    pub children: HashMap<ObjId, Vec<(String, ObjId)>>,
}

impl Tree {
    pub fn ids(&self) -> Vec<ObjId> {
        let mut v: Vec<ObjId> = self.nodes.keys().copied().collect();
        v.sort();
        v
    }

    pub fn contains(&self, id: &ObjId) -> bool {
        self.nodes.contains_key(id)
    }

    pub fn children_in(&self, id: ObjId, field: &str) -> Vec<ObjId> {
        self.children
            .get(&id)
            .map(|cs| cs.iter().filter(|(f, _)| f == field).map(|(_, c)| *c).collect())
            .unwrap_or_default()
    }
}

pub async fn load(c: &mut WriteCtx, top: ObjId) -> Result<Tree, WriteError> {
    let top_rec = super::nodes::read(c, top).await?;
    let mut nodes = HashMap::new();
    nodes.insert(top, top_rec);
    let mut children: HashMap<ObjId, Vec<(String, ObjId)>> = HashMap::new();
    let mut frontier = vec![top];
    for _ in 0..MAX_LEVELS {
        if frontier.is_empty() {
            return Ok(Tree { top, nodes, children });
        }
        let q = query!("MATCH (n:Obj)-[r:HAS_VALUE]->(m:Obj) WHERE n._id IN $ids RETURN n._id AS from, r.name AS field, m")
            .param("ids", ids_param(&frontier));
        let rows = c.read(q).await?.rows;
        let mut owned_cache: HashMap<(ObjId, String), bool> = HashMap::new();
        let mut next = Vec::new();
        for row in &rows {
            let (Some(from), Some(field), Some(RowValue::Node(m))) =
                (super::nodes::id_col(row, "from"), str_col(row, "field"), row.columns.get("m"))
            else {
                continue;
            };
            let key = (from, field.clone());
            let owned = match owned_cache.get(&key) {
                Some(o) => *o,
                None => {
                    let owner = &nodes[&from];
                    let o = owner.fields()?.iter().any(|f| f.name == field && f.is_owned());
                    owned_cache.insert(key, o);
                    o
                }
            };
            if !owned {
                continue;
            }
            let rec = NodeRec::from_node(m)?;
            if nodes.contains_key(&rec.id) {
                continue;
            }
            children.entry(from).or_default().push((field, rec.id));
            next.push(rec.id);
            nodes.insert(rec.id, rec);
        }
        frontier = next;
    }
    Err(WriteError::Database(anyhow::anyhow!("record {top} is nested too deeply")))
}

/// Each of `tops` and everything it owns, loaded together a level at a
/// time, so loading many costs no more statements than loading one. Tops
/// that no longer exist are left out.
pub async fn load_many(c: &mut WriteCtx, tops: &[ObjId]) -> Result<HashMap<ObjId, Tree>, WriteError> {
    let mut trees: HashMap<ObjId, Tree> = HashMap::new();
    let mut top_of: HashMap<ObjId, ObjId> = HashMap::new();
    for (id, rec) in super::nodes::read_many(c, tops).await? {
        top_of.insert(id, id);
        trees.insert(id, Tree { top: id, nodes: HashMap::from([(id, rec)]), children: HashMap::new() });
    }
    let mut frontier: Vec<ObjId> = trees.keys().copied().collect();
    for _ in 0..MAX_LEVELS {
        if frontier.is_empty() {
            return Ok(trees);
        }
        let q = query!("MATCH (n:Obj)-[r:HAS_VALUE]->(m:Obj) WHERE n._id IN $ids RETURN n._id AS from, r.name AS field, m")
            .param("ids", ids_param(&frontier));
        let rows = c.read(q).await?.rows;
        let mut owned_cache: HashMap<(ObjId, String), bool> = HashMap::new();
        let mut next = Vec::new();
        for row in &rows {
            let (Some(from), Some(field), Some(RowValue::Node(m))) =
                (super::nodes::id_col(row, "from"), str_col(row, "field"), row.columns.get("m"))
            else {
                continue;
            };
            let Some(top) = top_of.get(&from).copied() else { continue };
            let Some(tree) = trees.get_mut(&top) else { continue };
            let key = (from, field.clone());
            let owned = match owned_cache.get(&key) {
                Some(o) => *o,
                None => {
                    let o = tree.nodes[&from].fields()?.iter().any(|f| f.name == field && f.is_owned());
                    owned_cache.insert(key, o);
                    o
                }
            };
            if !owned {
                continue;
            }
            let rec = NodeRec::from_node(m)?;
            if tree.nodes.contains_key(&rec.id) || top_of.contains_key(&rec.id) {
                continue;
            }
            tree.children.entry(from).or_default().push((field, rec.id));
            top_of.insert(rec.id, top);
            next.push(rec.id);
            tree.nodes.insert(rec.id, rec);
        }
        frontier = next;
    }
    Err(WriteError::Database(anyhow::anyhow!("a record is nested too deeply")))
}
