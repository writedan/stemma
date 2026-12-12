/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Reading, locking and walking stored nodes inside a write transaction.

use super::{ObjId, WriteCtx, WriteError};
use crate::schema::{self, FieldDef, PluginId};
use query_builder::query;
use query_builder::values::{Node, PropertyValue, RowValue};
use std::collections::{BTreeSet, HashMap};
use uuid::Uuid;

/// How deep ownership may nest before a walk gives up.
const MAX_DEPTH: usize = 64;

/// One stored node, as read from the database.
#[derive(Debug, Clone)]
pub struct NodeRec {
    pub id: ObjId,
    pub rev: i64,
    pub plugin: PluginId,
    pub entity: String,
    pub ty: Option<String>,
    pub scheme: i64,
    pub root: bool,
    pub props: HashMap<String, PropertyValue>,
}

impl NodeRec {
    pub fn from_node(n: &Node) -> Result<NodeRec, WriteError> {
        let text = |k: &str| match n.properties.get(k) {
            Some(PropertyValue::String(s)) => Ok(s.clone()),
            _ => Err(WriteError::Database(anyhow::anyhow!("a stored record has no '{k}'"))),
        };
        let int = |k: &str| match n.properties.get(k) {
            Some(PropertyValue::Integer(i)) => Ok(*i),
            _ => Err(WriteError::Database(anyhow::anyhow!("a stored record has no '{k}'"))),
        };
        let id = Uuid::parse_str(&text("_id")?)
            .map_err(|_| WriteError::Database(anyhow::anyhow!("a stored record has a malformed _id")))?;
        Ok(NodeRec {
            id,
            rev: int("_rev")?,
            plugin: PluginId::new(text("_plugin")?),
            entity: text("_entity")?,
            ty: text("_type").ok(),
            scheme: int("_scheme")?,
            root: matches!(n.properties.get("_root"), Some(PropertyValue::Boolean(true))),
            props: n.properties.clone(),
        })
    }

    pub fn fields(&self) -> Result<Vec<FieldDef>, WriteError> {
        schema::node_fields(&self.plugin, &self.entity, self.ty.as_deref(), self.scheme).map_err(WriteError::from)
    }

    pub fn field(&self, name: &str) -> Result<FieldDef, WriteError> {
        self.fields()?
            .into_iter()
            .find(|f| f.name == name)
            .ok_or_else(|| WriteError::Invalid(format!("'{}' has no field called '{name}'.", self.entity)))
    }

    pub fn describe(&self) -> String {
        format!("{} {}", self.entity, self.id)
    }
}

pub fn ids_param(ids: &[ObjId]) -> PropertyValue {
    PropertyValue::StringArray(ids.iter().map(|i| i.to_string()).collect())
}

fn text_col(r: &query_builder::values::Row, k: &str) -> Option<String> {
    match r.columns.get(k) {
        Some(RowValue::Scalar(PropertyValue::String(s))) => Some(s.clone()),
        _ => None,
    }
}

pub fn id_col(r: &query_builder::values::Row, k: &str) -> Option<ObjId> {
    text_col(r, k).and_then(|s| Uuid::parse_str(&s).ok())
}

pub fn str_col(r: &query_builder::values::Row, k: &str) -> Option<String> {
    text_col(r, k)
}

pub async fn read_many(c: &mut WriteCtx, ids: &[ObjId]) -> Result<HashMap<ObjId, NodeRec>, WriteError> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let q = query!("MATCH (n:Obj) WHERE n._id IN $ids RETURN n").param("ids", ids_param(ids));
    let mut out = HashMap::new();
    for n in c.read(q).await?.nodes_for("n") {
        let rec = NodeRec::from_node(&n)?;
        out.insert(rec.id, rec);
    }
    Ok(out)
}

pub async fn read(c: &mut WriteCtx, id: ObjId) -> Result<NodeRec, WriteError> {
    read_many(c, &[id])
        .await?
        .remove(&id)
        .ok_or_else(|| WriteError::NotFound(format!("There is no record {id}.")))
}

/// Locks `ids` in `_id` order, skipping any already locked in this
/// transaction. Missing nodes are simply not locked; callers re-read.
pub async fn lock(c: &mut WriteCtx, ids: &[ObjId]) -> Result<(), WriteError> {
    let todo: BTreeSet<ObjId> = ids.iter().filter(|i| !c.locked.contains(i)).copied().collect();
    if todo.is_empty() {
        return Ok(());
    }
    let todo: Vec<ObjId> = todo.into_iter().collect();
    let q = query!("UNWIND $ids AS x MATCH (n:Obj {_id: x}) LOCK n RETURN n._id AS id").param("ids", ids_param(&todo));
    let r = c.write(q).await?;
    for row in &r.rows {
        if let Some(id) = id_col(row, "id") {
            c.locked.insert(id);
        }
    }
    Ok(())
}

/// Locks `id` and reads it again, so what is returned can't change until
/// the transaction ends.
pub async fn lock_read(c: &mut WriteCtx, id: ObjId) -> Result<NodeRec, WriteError> {
    lock(c, &[id]).await?;
    read(c, id).await
}

/// The node that owns `id`, and the field holding it, judged by each
/// candidate owner's own scheme.
pub async fn owner_of(c: &mut WriteCtx, id: ObjId) -> Result<Option<(NodeRec, String)>, WriteError> {
    let q = query!("MATCH (o:Obj)-[r:HAS_VALUE]->(n:Obj {_id: $id}) RETURN o, r.name AS field")
        .param("id", id.to_string());
    let r = c.read(q).await?;
    let mut owner = None;
    for row in &r.rows {
        let (Some(RowValue::Node(o)), Some(field)) = (row.columns.get("o"), str_col(row, "field")) else {
            continue;
        };
        let rec = NodeRec::from_node(o)?;
        if rec.fields()?.iter().any(|f| f.name == field && f.is_owned()) {
            owner = Some((rec, field));
        }
    }
    Ok(owner)
}

/// The owners of `id`, from its root down to its direct owner, and the
/// field of each that holds the next. Empty when `id` is itself a root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootPath {
    pub root: ObjId,
    pub owners: Vec<(ObjId, String)>,
}

pub async fn path_to_root(c: &mut WriteCtx, id: ObjId) -> Result<RootPath, WriteError> {
    let mut cur = read(c, id).await?;
    let mut owners = Vec::new();
    for _ in 0..MAX_DEPTH {
        if cur.root {
            owners.reverse();
            return Ok(RootPath { root: cur.id, owners });
        }
        match owner_of(c, cur.id).await? {
            Some((o, field)) => {
                owners.push((o.id, field));
                cur = o;
            }
            None => {
                return Err(WriteError::Database(anyhow::anyhow!(
                    "record {} has no owner and isn't a top-level record",
                    cur.id
                )))
            }
        }
    }
    Err(WriteError::Database(anyhow::anyhow!("record {id} is nested too deeply")))
}

/// Locks `id` and its root (D24): lock the node, walk to the root, lock it,
/// then check the node is still under that root.
pub async fn lock_root(c: &mut WriteCtx, id: ObjId) -> Result<RootPath, WriteError> {
    lock(c, &[id]).await?;
    let first = path_to_root(c, id).await?;
    lock(c, &[first.root]).await?;
    let again = path_to_root(c, id).await?;
    if again != first {
        return Err(WriteError::reverify());
    }
    c.note_path(id, again.owners.clone());
    Ok(again)
}

/// Raises `_rev` by one on each of `ids` (D33).
pub async fn bump_revs(c: &mut WriteCtx, ids: &[ObjId]) -> Result<(), WriteError> {
    if ids.is_empty() {
        return Ok(());
    }
    let q = query!("UNWIND $ids AS x MATCH (n:Obj {_id: x}) SET n._rev = n._rev + 1").param("ids", ids_param(ids));
    c.write(q).await?;
    Ok(())
}

/// Checks `expect_rev` against a locked node (2c step 2). Nodes created or
/// already written in this transaction skip the check.
pub fn check_rev(c: &WriteCtx, rec: &NodeRec, expect_rev: Option<i64>) -> Result<(), WriteError> {
    if c.created.contains(&rec.id) || c.written.contains(&rec.id) {
        return Ok(());
    }
    match expect_rev {
        Some(want) if want != rec.rev => Err(WriteError::Conflict {
            message: format!(
                "Someone else changed this {} while you were editing it. Reload it to see their changes, then try again.",
                rec.entity
            ),
            current_rev: Some(rec.rev),
        }),
        _ => Ok(()),
    }
}

/// Creates `HAS_VALUE {name}` from `from` to `to`, unless it is already
/// there.
pub async fn link(c: &mut WriteCtx, from: ObjId, field: &str, to: ObjId) -> Result<(), WriteError> {
    let q = query!(
        "MATCH (a:Obj {_id: $from}), (b:Obj {_id: $to}) MERGE (a)-[:HAS_VALUE {name: $name}]->(b)"
    )
    .param("from", from.to_string())
    .param("to", to.to_string())
    .param("name", field);
    c.write(q).await?;
    Ok(())
}

pub async fn unlink(c: &mut WriteCtx, from: ObjId, field: &str, to: ObjId) -> Result<(), WriteError> {
    let q = query!("MATCH (a:Obj {_id: $from})-[r:HAS_VALUE {name: $name}]->(b:Obj {_id: $to}) DELETE r")
        .param("from", from.to_string())
        .param("to", to.to_string())
        .param("name", field);
    c.write(q).await?;
    Ok(())
}

pub async fn link_target(c: &mut WriteCtx, edge: ObjId, to: ObjId) -> Result<(), WriteError> {
    let q = query!("MATCH (a:Obj {_id: $from}), (b:Obj {_id: $to}) MERGE (a)-[:HAS_TARGET]->(b)")
        .param("from", edge.to_string())
        .param("to", to.to_string());
    c.write(q).await?;
    Ok(())
}

/// The `_id`s `from.field` currently points at, in no particular order.
pub async fn targets(c: &mut WriteCtx, from: ObjId, field: &str) -> Result<Vec<ObjId>, WriteError> {
    let q = query!("MATCH (a:Obj {_id: $from})-[:HAS_VALUE {name: $name}]->(b:Obj) RETURN b._id AS id")
        .param("from", from.to_string())
        .param("name", field);
    Ok(c.read(q).await?.rows.iter().filter_map(|r| id_col(r, "id")).collect())
}

pub async fn set_prop(c: &mut WriteCtx, id: ObjId, prop: &str, value: PropertyValue) -> Result<(), WriteError> {
    let cy = format!("MATCH (n:Obj {{_id: $id}}) SET n.{} = $v", query_builder::quote_name(prop));
    c.write(query!(cy).param("id", id.to_string()).param("v", value)).await?;
    Ok(())
}