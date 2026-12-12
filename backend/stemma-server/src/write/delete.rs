/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Deleting (2g). Deletion means deletion: a record goes with everything it
//! owns, its history, its identifier and search keys, and every
//! idempotency record that mentions it. Nothing else keeps its data.
//!
//! A record can't be deleted while something outside it depends on it: a
//! required ref, a `via` edge entity pointing at it (D26), or a container it
//! belongs to. Optional refs to it are simply unlinked.

use super::create::note_blobs;
use super::history::{self, id_json, Entry, Op};
use super::nodes::{self, ids_param, NodeRec};
use super::{ident, idem, tree, Blocker, ObjId, WriteCtx, WriteError};
use query_builder::query;
use query_builder::values::RowValue;
use std::collections::{BTreeMap, BTreeSet};

pub async fn delete(c: &mut WriteCtx, id: ObjId, expect_rev: Option<i64>) -> Result<(), WriteError> {
    let path = nodes::lock_root(c, id).await?;
    let rec = nodes::read(c, id).await?;
    nodes::check_rev(c, &rec, expect_rev)?;
    if rec.root {
        return delete_closure(c, id, None).await;
    }
    let (owner, field) = path.owners.last().cloned().ok_or_else(WriteError::reverify)?;
    let owner_rec = nodes::read(c, owner).await?;
    let def = owner_rec.field(&field)?;
    if !def.optional && nodes::targets(c, owner, &field).await?.len() <= 1 {
        return Err(WriteError::Invalid(format!("'{field}' is required, so its last entry can't be deleted.")));
    }
    c.emit_patch(owner, Some(&field), Some(id_json(id)), None, true).await?;
    delete_closure(c, id, Some(owner)).await?;
    history::record(c, Entry::new(owner, Op::Patch).field(&field).old(id_json(id))).await?;
    c.mark_written(owner);
    ident::sync(c, path.root).await?;
    c.touched_roots.insert(path.root);
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Inbound {
    pub referrer: ObjId,
    /// The ref field, or `None` for a `via` edge entity's `HAS_TARGET`.
    pub field: Option<String>,
    pub target: ObjId,
}

/// Every pointer from outside `ids` into `ids`, apart from `owner`'s
/// ownership of `top`.
pub(crate) async fn inbound(
    c: &mut WriteCtx,
    ids: &[ObjId],
    top: ObjId,
    owner: Option<ObjId>,
) -> Result<(BTreeSet<Inbound>, BTreeMap<ObjId, NodeRec>), WriteError> {
    let q = query!(
        "MATCH (r:Obj)-[e:HAS_VALUE|HAS_TARGET]->(n:Obj) WHERE n._id IN $ids AND NOT r._id IN $ids \
         RETURN r, type(e) AS t, e.name AS f, n._id AS target"
    )
    .param("ids", ids_param(ids));
    let rows = c.read(q).await?.rows;
    let mut out = BTreeSet::new();
    let mut recs = BTreeMap::new();
    for row in &rows {
        let (Some(RowValue::Node(r)), Some(t), Some(target)) =
            (row.columns.get("r"), nodes::str_col(row, "t"), nodes::id_col(row, "target"))
        else {
            continue;
        };
        let r = NodeRec::from_node(r)?;
        let field = if t == "HAS_TARGET" { None } else { nodes::str_col(row, "f") };
        if field.is_some() && Some(r.id) == owner && target == top {
            continue;
        }
        if let Some(f) = &field {
            if r.fields()?.iter().any(|d| &d.name == f && d.is_owned()) {
                continue;
            }
        }
        out.insert(Inbound { referrer: r.id, field, target });
        recs.insert(r.id, r);
    }
    Ok((out, recs))
}

/// Deletes `top` and everything it owns. `owner` is `top`'s owner, when
/// `top` isn't a root; the caller records the change on it.
pub async fn delete_closure(c: &mut WriteCtx, top: ObjId, owner: Option<ObjId>) -> Result<(), WriteError> {
    let t = tree::load(c, top).await?;
    let ids = t.ids();
    for n in t.nodes.values().filter(|n| n.ty.is_none()) {
        c.check_write(&n.plugin, &n.entity)?;
    }
    nodes::lock(c, &ids).await?;

    let (first, recs) = inbound(c, &ids, top, owner).await?;
    let referrers: Vec<ObjId> = recs.keys().copied().collect();
    nodes::lock(c, &referrers).await?;
    let mut roots = BTreeMap::new();
    for r in &referrers {
        roots.insert(*r, nodes::lock_root(c, *r).await?.root);
    }
    let again = tree::load(c, top).await?;
    let (second, recs) = inbound(c, &again.ids(), top, owner).await?;
    if again.ids() != ids || second != first {
        return Err(WriteError::reverify());
    }

    let mut blockers = Vec::new();
    let mut unlink = Vec::new();
    for i in &second {
        let r = &recs[&i.referrer];
        if c.purging.as_ref() == Some(&r.plugin) {
            if i.field.is_some() {
                unlink.push(i.clone());
            }
            continue;
        }
        let Some(field) = &i.field else {
            blockers.push(Blocker {
                id: r.id,
                plugin: r.plugin.to_string(),
                entity: r.entity.clone(),
                field: None,
                reason: "points_here",
            });
            continue;
        };
        let def = r.field(field)?;
        let left = nodes::targets(c, r.id, field).await?.into_iter().filter(|x| !t.contains(x)).count();
        if !def.optional && left == 0 {
            blockers.push(Blocker {
                id: r.id,
                plugin: r.plugin.to_string(),
                entity: r.entity.clone(),
                field: Some(field.clone()),
                reason: "required",
            });
        } else {
            unlink.push(i.clone());
        }
    }
    let q = query!("MATCH (x:Obj)-[:MEMBER]->(n:Obj) WHERE n._id IN $ids RETURN x").param("ids", ids_param(&ids));
    for x in c.read(q).await?.nodes_for("x") {
        let x = NodeRec::from_node(&x)?;
        blockers.push(Blocker {
            id: x.id,
            plugin: x.plugin.to_string(),
            entity: x.entity.clone(),
            field: None,
            reason: "container",
        });
    }
    if !blockers.is_empty() {
        blockers.sort_by(|a, b| a.id.cmp(&b.id));
        blockers.dedup();
        return Err(WriteError::Blocked { blockers });
    }

    for i in unlink {
        let field = i.field.as_deref().unwrap_or_default();
        nodes::unlink(c, i.referrer, field, i.target).await?;
        c.emit_patch(i.referrer, Some(field), Some(id_json(i.target)), None, true).await?;
        history::record(c, Entry::new(i.referrer, Op::Patch).field(field).old(id_json(i.target))).await?;
        c.mark_written(i.referrer);
        if let Some(root) = roots.get(&i.referrer) {
            c.touched_roots.insert(*root);
        }
    }

    for n in t.nodes.values() {
        for f in n.fields()? {
            if let Some(v) = n.props.get(&f.name) {
                note_blobs(c, &f, v, false);
            }
        }
    }
    c.emit_deletes(&t).await?;
    history::purge(c, &ids).await?;
    ident::purge(c, &ids).await?;
    super::search::purge(c, &ids).await?;
    idem::purge(c, &ids).await?;
    let q = query!("MATCH (n:Obj) WHERE n._id IN $ids DETACH DELETE n").param("ids", ids_param(&ids));
    c.write(q).await?;
    for id in &ids {
        c.deleted.insert(*id);
        c.touched_roots.remove(id);
        c.written.remove(id);
    }
    Ok(())
}