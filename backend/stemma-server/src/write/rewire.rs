/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Rewiring (2h, D17): who points at a record, pointing them somewhere
//! else, and moving an owned item to a new owner without losing its `_id`
//! or history.

use super::create::within_ok;
use super::delete::{inbound, Inbound};
use super::history::{self, id_json, Entry, Op};
use super::nodes::{self, NodeRec};
use super::{ident, tree, ObjId, WriteCtx, WriteError};
use crate::schema::FieldTarget;
use query_builder::query;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Referrer {
    pub id: ObjId,
    pub plugin: String,
    pub entity: String,
    pub field: String,
    pub via: bool,
    /// For a `via` field, the edge entity that points here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edge: Option<ObjId>,
}

pub async fn referrers(c: &mut WriteCtx, id: ObjId) -> Result<Vec<Referrer>, WriteError> {
    nodes::read(c, id).await?;
    let (found, recs) = inbound(c, &[id], id, None).await?;
    let mut out = Vec::new();
    for i in found {
        let r = &recs[&i.referrer];
        match i.field {
            Some(field) => out.push(Referrer {
                id: r.id,
                plugin: r.plugin.to_string(),
                entity: r.entity.clone(),
                field,
                via: false,
                edge: None,
            }),
            None => {
                if let Some((owner, field)) = nodes::owner_of(c, r.id).await? {
                    out.push(Referrer {
                        id: owner.id,
                        plugin: owner.plugin.to_string(),
                        entity: owner.entity.clone(),
                        field,
                        via: true,
                        edge: Some(r.id),
                    });
                }
            }
        }
    }
    Ok(out)
}

/// Locks every referrer and its root, returning each referrer's root.
async fn lock_referrers(c: &mut WriteCtx, recs: &BTreeMap<ObjId, NodeRec>) -> Result<BTreeMap<ObjId, ObjId>, WriteError> {
    let ids: Vec<ObjId> = recs.keys().copied().collect();
    nodes::lock(c, &ids).await?;
    let mut roots = BTreeMap::new();
    for r in ids {
        roots.insert(r, nodes::lock_root(c, r).await?.root);
    }
    Ok(roots)
}

/// Points everything that points at `from` at `to` instead, apart from
/// pointers inside `from` itself.
pub async fn relink(c: &mut WriteCtx, from: ObjId, to: ObjId) -> Result<(), WriteError> {
    if from == to {
        return Err(WriteError::Invalid("A record can't be relinked to itself.".into()));
    }
    nodes::lock(c, &[from, to]).await?;
    let a = nodes::read(c, from).await?;
    let b = nodes::read(c, to).await?;
    if a.plugin != b.plugin || a.entity != b.entity || a.ty.is_some() || b.ty.is_some() {
        return Err(WriteError::Invalid(format!("A {} can only be relinked to another {}.", a.entity, a.entity)));
    }
    let inside: BTreeSet<ObjId> = tree::load(c, from).await?.ids().into_iter().collect();
    let outside = |found: BTreeSet<Inbound>| -> BTreeSet<Inbound> {
        found.into_iter().filter(|i| !inside.contains(&i.referrer)).collect()
    };

    let (first, recs) = inbound(c, &[from], from, None).await?;
    let first = outside(first);
    let roots = lock_referrers(c, &recs).await?;
    let (second, recs) = inbound(c, &[from], from, None).await?;
    let second = outside(second);
    if first != second {
        return Err(WriteError::reverify());
    }

    for i in &second {
        let r = &recs[&i.referrer];
        match &i.field {
            Some(field) => {
                let def = r.field(field)?;
                if let Some(w) = &def.within {
                    if !within_ok(c, r, w, to).await? {
                        return Err(WriteError::Invalid(format!(
                            "'{field}' on {} can only point at something in {}.{}, and {to} isn't.",
                            r.describe(),
                            w.scope,
                            w.list
                        )));
                    }
                }
                let now = nodes::targets(c, r.id, field).await?;
                nodes::unlink(c, r.id, field, from).await?;
                if !now.contains(&to) {
                    nodes::link(c, r.id, field, to).await?;
                }
                c.emit_patch(r.id, Some(field), Some(id_json(from)), Some(id_json(to)), true).await?;
                history::record(c, Entry::new(r.id, Op::Relink).field(field).old(id_json(from)).new_value(id_json(to))).await?;
            }
            None => {
                let q = query!("MATCH (e:Obj {_id: $e})-[t:HAS_TARGET]->(n:Obj {_id: $n}) DELETE t")
                    .param("e", r.id.to_string())
                    .param("n", from.to_string());
                c.write(q).await?;
                nodes::link_target(c, r.id, to).await?;
                c.emit_patch(r.id, None, Some(id_json(from)), Some(id_json(to)), true).await?;
                history::record(c, Entry::new(r.id, Op::Relink).old(id_json(from)).new_value(id_json(to))).await?;
            }
        }
        c.mark_written(r.id);
        if let Some(root) = roots.get(&r.id) {
            c.touched_roots.insert(*root);
        }
    }
    Ok(())
}

/// Moves an owned item (or a `via` edge entity) into `new_owner.field`.
pub async fn move_child(c: &mut WriteCtx, child: ObjId, new_owner: ObjId, field: &str) -> Result<(), WriteError> {
    if child == new_owner {
        return Err(WriteError::Invalid("A record can't be moved into itself.".into()));
    }
    let old_path = nodes::lock_root(c, child).await?;
    let new_path = nodes::lock_root(c, new_owner).await?;
    let ch = nodes::read(c, child).await?;
    if ch.root {
        return Err(WriteError::Invalid(format!("A {} is a record of its own and can't be moved into another.", ch.entity)));
    }
    let (old_owner, old_field) = old_path.owners.last().cloned().ok_or_else(WriteError::reverify)?;
    if old_owner == new_owner && old_field == field {
        return Ok(());
    }
    let t = tree::load(c, child).await?;
    if t.contains(&new_owner) {
        return Err(WriteError::Invalid(format!("A {} can't be moved inside itself.", ch.entity)));
    }

    let no = nodes::read(c, new_owner).await?;
    let def = no.field(field)?;
    let want = match (&def.target, &def.edge) {
        (FieldTarget::Entity { .. }, Some(edge)) if def.via => edge.clone(),
        (t @ FieldTarget::Entity { .. }, _) if def.is_owned() => t.clone(),
        _ => return Err(WriteError::Invalid(format!("'{field}' on a {} can't hold a {}.", no.entity, ch.entity))),
    };
    let FieldTarget::Entity { plugin, name, version } = want else { unreachable!() };
    if ch.plugin != plugin || ch.entity != name || ch.ty.is_some() {
        return Err(WriteError::Invalid(format!("'{field}' on a {} can't hold a {}.", no.entity, ch.entity)));
    }
    if ch.scheme != version {
        return Err(WriteError::NeedsMigration(format!(
            "This {} was saved under an older version of its plugin's schema and has to be updated before it can be moved.",
            ch.entity
        )));
    }
    if !def.many && !nodes::targets(c, new_owner, field).await?.is_empty() {
        return Err(WriteError::Invalid(format!("'{field}' on that {} already has a value.", no.entity)));
    }
    let oo = nodes::read(c, old_owner).await?;
    let od = oo.field(&old_field)?;
    if !od.optional && nodes::targets(c, old_owner, &old_field).await?.len() <= 1 {
        return Err(WriteError::Invalid(format!(
            "'{old_field}' on the {} it comes from is required, so its last entry can't be moved away.",
            oo.entity
        )));
    }

    let (found, recs) = inbound(c, &t.ids(), child, Some(old_owner)).await?;
    lock_referrers(c, &recs).await?;

    nodes::unlink(c, old_owner, &old_field, child).await?;
    nodes::link(c, new_owner, field, child).await?;
    c.emit_patch(old_owner, Some(&old_field), Some(id_json(child)), None, true).await?;
    c.emit_patch(new_owner, Some(field), None, Some(id_json(child)), true).await?;

    for i in &found {
        let Some(f) = &i.field else { continue };
        let r = &recs[&i.referrer];
        if let Some(w) = &r.field(f)?.within {
            if !within_ok(c, r, w, i.target).await? {
                return Err(WriteError::Invalid(format!(
                    "Moving this would break '{f}' on {}, which must point at something in {}.{}.",
                    r.describe(),
                    w.scope,
                    w.list
                )));
            }
        }
    }

    history::record(c, Entry::new(child, Op::Move).old(id_json(old_owner)).new_value(id_json(new_owner))).await?;
    history::record(c, Entry::new(old_owner, Op::Move).field(&old_field).old(id_json(child))).await?;
    history::record(c, Entry::new(new_owner, Op::Move).field(field).new_value(id_json(child))).await?;
    for id in [child, old_owner, new_owner] {
        c.mark_written(id);
    }
    ident::sync(c, old_path.root).await?;
    ident::sync(c, new_path.root).await?;
    c.touched_roots.insert(old_path.root);
    c.touched_roots.insert(new_path.root);
    Ok(())
}