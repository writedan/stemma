/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! History (2f, D15): `(obj)-[:HAS_CHANGE]->(:Change {...})`.
//!
//! A record never holds another object's field values: a change to a child
//! is recorded on its owner by the child's `_id` only, so deleting the child
//! (which purges the child's own history) leaves none of its data behind.

use super::{ObjId, WriteCtx, WriteError};
use query_builder::query;
use query_builder::values::PropertyValue;
use serde_json::Value as Json;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Create,
    Patch,
    Relink,
    Move,
}

impl Op {
    fn as_str(self) -> &'static str {
        match self {
            Op::Create => "create",
            Op::Patch => "patch",
            Op::Relink => "relink",
            Op::Move => "move",
        }
    }
}

pub struct Entry<'a> {
    pub obj: ObjId,
    pub op: Op,
    pub field: Option<&'a str>,
    pub old: Option<Json>,
    pub new: Option<Json>,
}

impl<'a> Entry<'a> {
    pub fn new(obj: ObjId, op: Op) -> Self {
        Self { obj, op, field: None, old: None, new: None }
    }

    pub fn field(mut self, field: &'a str) -> Self {
        self.field = Some(field);
        self
    }

    pub fn old(mut self, v: Json) -> Self {
        self.old = Some(v);
        self
    }

    pub fn new_value(mut self, v: Json) -> Self {
        self.new = Some(v);
        self
    }
}

fn opt_text(v: Option<String>) -> PropertyValue {
    v.map(PropertyValue::String).unwrap_or(PropertyValue::Null)
}

pub async fn record(c: &mut WriteCtx, e: Entry<'_>) -> Result<(), WriteError> {
    let q = query!(
        "MATCH (o:Obj {_id: $obj}) CREATE (o)-[:HAS_CHANGE]->(:Change {_id: $id, _obj: $obj, at: $at, user: $user, \
         acting_plugin: $acting, origin: $origin, batch: $batch, import: $import, op: $op, field: $field, \
         old: $old, new: $new})"
    )
    .param("obj", e.obj.to_string())
    .param("id", Uuid::now_v7().to_string())
    .param("at", chrono::Utc::now().timestamp_millis())
    .param("user", c.principal.user.clone())
    .param("acting", opt_text(c.principal.acting_plugin.as_ref().map(|p| p.to_string())))
    .param("origin", c.origin.as_str())
    .param("batch", opt_text(c.batch.map(|b| b.to_string())))
    .param("import", opt_text(c.import.map(|i| i.to_string())))
    .param("op", e.op.as_str())
    .param("field", opt_text(e.field.map(str::to_string)))
    .param("old", opt_text(e.old.map(|v| v.to_string())))
    .param("new", opt_text(e.new.map(|v| v.to_string())));
    c.write(q).await?;
    Ok(())
}

pub fn id_json(id: ObjId) -> Json {
    Json::String(id.to_string())
}

/// Removes every history record of `ids` (2g).
pub async fn purge(c: &mut WriteCtx, ids: &[ObjId]) -> Result<(), WriteError> {
    let q = query!("MATCH (ch:Change) WHERE ch._obj IN $ids DETACH DELETE ch").param("ids", super::nodes::ids_param(ids));
    c.write(q).await?;
    Ok(())
}