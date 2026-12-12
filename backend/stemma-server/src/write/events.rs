/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Write events (4g): what each op changed, node by node, for after-hooks.
//!
//! * A create gives one `create` event per node, owner first, with `new`
//!   holding the node's own plain values and bare choices; each node made
//!   inside another also gives a `patch` event on the owner's field.
//! * A patch gives one `patch` event per changed field of each node.
//!   Removing an owned item gives the owner's `patch` event plus a `delete`
//!   event for every node removed, innermost first.
//! * A relink gives a `patch` event on each referrer; a move, one on each
//!   owner.
//!
//! Each event carries the owners from the root down (`path`) and the field
//! holding it (`owner-field`), so a hook can find a node's ancestors
//! without asking. A node that carries a choice's details is reported with
//! the choice's name as its entity. Events are only collected when some
//! plugin hooks writes.

use super::nodes::{self, NodeRec};
use super::tree::Tree;
use super::{ObjId, Origin, Principal, WriteCtx, WriteError};
use crate::convert::property_to_json;
use crate::schema::PluginId;
use serde_json::{Map, Value as Json};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventOp {
    Create,
    Patch,
    Delete,
}

#[derive(Debug, Clone)]
pub struct Event {
    pub op: EventOp,
    pub origin: Origin,
    pub principal: Principal,
    pub chain: Vec<PluginId>,
    pub target: ObjId,
    pub plugin: PluginId,
    pub entity: String,
    pub scheme: i64,
    pub root: ObjId,
    pub path: Vec<ObjId>,
    pub owner_field: Option<String>,
    pub field: Option<String>,
    pub old: Option<Json>,
    pub new: Option<Json>,
    items: bool,
}

impl Event {
    #[allow(clippy::too_many_arguments)]
    pub fn new(op: EventOp, origin: Origin, principal: Principal, chain: Vec<PluginId>, target: ObjId, plugin: PluginId, entity: String, scheme: i64) -> Event {
        Event {
            op,
            origin,
            principal,
            chain,
            target,
            plugin,
            entity,
            scheme,
            root: target,
            path: Vec::new(),
            owner_field: None,
            field: None,
            old: None,
            new: None,
            items: false,
        }
    }
}

/// A node's own plain values and bare choices.
pub fn own_values(rec: &NodeRec) -> Json {
    let mut out = Map::new();
    let mut keys: Vec<&String> = rec.props.keys().filter(|k| !k.starts_with('_')).collect();
    keys.sort();
    for k in keys {
        out.insert(k.clone(), property_to_json(rec.props[k].clone()));
    }
    Json::Object(out)
}

fn as_list(v: Option<Json>) -> Option<Json> {
    v.map(|v| match v {
        Json::Array(a) => Json::Array(a),
        other => Json::Array(vec![other]),
    })
}

fn joined(a: Option<Json>, b: Option<Json>) -> Option<Json> {
    match (as_list(a), as_list(b)) {
        (None, b) => b,
        (a, None) => a,
        (Some(Json::Array(mut x)), Some(Json::Array(y))) => {
            x.extend(y);
            Some(Json::Array(x))
        }
        (a, _) => a,
    }
}

impl WriteCtx {
    pub(crate) fn note_path(&mut self, id: ObjId, owners: Vec<(ObjId, String)>) {
        self.paths.insert(id, owners);
    }

    async fn owners_of(&mut self, id: ObjId) -> Result<Vec<(ObjId, String)>, WriteError> {
        if let Some(p) = self.paths.get(&id) {
            return Ok(p.clone());
        }
        let p = nodes::path_to_root(self, id).await?.owners;
        self.paths.insert(id, p.clone());
        Ok(p)
    }

    fn event(&self, op: EventOp, rec: &NodeRec, owners: &[(ObjId, String)]) -> Event {
        Event {
            op,
            origin: self.current_origin(),
            principal: Principal { user: self.principal.user.clone(), acting_plugin: self.acting_plugin() },
            chain: self.chain(),
            target: rec.id,
            plugin: rec.plugin.clone(),
            entity: rec.entity.clone(),
            scheme: rec.scheme,
            root: owners.first().map(|(r, _)| *r).unwrap_or(rec.id),
            path: owners.iter().map(|(o, _)| *o).collect(),
            owner_field: owners.last().map(|(_, f)| f.clone()),
            field: None,
            old: None,
            new: None,
            items: false,
        }
    }

    /// Records that `rec` was created, inside the owners now being built.
    pub(crate) fn emit_create(&mut self, rec: &NodeRec) {
        let owners = self.ancestry.clone();
        self.paths.insert(rec.id, owners.clone());
        if !self.record_events {
            return;
        }
        let mut e = self.event(EventOp::Create, rec, &owners);
        e.new = Some(own_values(rec));
        self.events.push(e);
    }

    /// Records a change to `field` of `id`. Changes to one field in one op
    /// are reported once. `items` says `old` and `new` are items added and
    /// removed, rather than whole values.
    pub(crate) async fn emit_patch(&mut self, id: ObjId, field: Option<&str>, old: Option<Json>, new: Option<Json>, items: bool) -> Result<(), WriteError> {
        if !self.record_events {
            return Ok(());
        }
        let field = field.map(str::to_string);
        if let Some(e) = self.events.iter_mut().find(|e| e.op == EventOp::Patch && e.target == id && e.field == field) {
            if items {
                e.old = joined(e.old.take(), old);
                e.new = joined(e.new.take(), new);
            } else {
                e.new = new;
            }
            return Ok(());
        }
        let rec = nodes::read(self, id).await?;
        let owners = self.owners_of(id).await?;
        let mut e = self.event(EventOp::Patch, &rec, &owners);
        e.field = field;
        e.items = items;
        if items {
            e.old = as_list(old);
            e.new = as_list(new);
        } else {
            e.old = old;
            e.new = new;
        }
        self.events.push(e);
        Ok(())
    }

    /// Records the deletion of every node of `tree`, innermost first. Must
    /// be called before the nodes go.
    pub(crate) async fn emit_deletes(&mut self, tree: &Tree) -> Result<(), WriteError> {
        if !self.record_events {
            return Ok(());
        }
        let top = self.owners_of(tree.top).await?;
        let mut owners: HashMap<ObjId, Vec<(ObjId, String)>> = HashMap::from([(tree.top, top)]);
        let mut order = vec![tree.top];
        let mut i = 0;
        while i < order.len() {
            let id = order[i];
            let mine = owners[&id].clone();
            for (field, child) in tree.children.get(&id).cloned().unwrap_or_default() {
                let mut p = mine.clone();
                p.push((id, field));
                owners.insert(child, p);
                order.push(child);
            }
            i += 1;
        }
        for id in order.into_iter().rev() {
            let e = self.event(EventOp::Delete, &tree.nodes[&id], &owners[&id]);
            self.events.push(e);
        }
        Ok(())
    }

    /// Records a kept node of a migrated record (4c): a `patch` with no
    /// field.
    pub(crate) async fn emit_migrated(&mut self, id: ObjId) -> Result<(), WriteError> {
        self.emit_patch(id, None, None, None, false).await
    }
}
