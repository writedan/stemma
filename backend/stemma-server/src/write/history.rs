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
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Create,
    Patch,
    Relink,
    Move,
    Migrate,
}

impl Op {
    fn as_str(self) -> &'static str {
        match self {
            Op::Create => "create",
            Op::Patch => "patch",
            Op::Relink => "relink",
            Op::Move => "move",
            Op::Migrate => "migrate",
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

/// Notes a change. Changes are written together when the transaction is
/// finished, or before a read of history inside it ([`flush`]).
pub async fn record(c: &mut WriteCtx, e: Entry<'_>) -> Result<(), WriteError> {
    let text = |k: &str, v: PropertyValue| (k.to_string(), v);
    let row = BTreeMap::from([
        text("obj", PropertyValue::String(e.obj.to_string())),
        text("id", PropertyValue::String(Uuid::now_v7().to_string())),
        text("at", PropertyValue::Integer(chrono::Utc::now().timestamp_millis())),
        text("user", PropertyValue::String(c.principal.user.clone())),
        text("acting", opt_text(c.acting_plugin().map(|p| p.to_string()))),
        text("origin", PropertyValue::String(c.current_origin().as_str().to_string())),
        text("batch", opt_text(c.batch.map(|b| b.to_string()))),
        text("import", opt_text(c.import.map(|i| i.to_string()))),
        text("op", PropertyValue::String(e.op.as_str().to_string())),
        text("field", opt_text(e.field.map(str::to_string))),
        text("old", opt_text(e.old.map(|v| v.to_string()))),
        text("new", opt_text(e.new.map(|v| v.to_string()))),
    ]);
    c.note_history(row);
    Ok(())
}

/// Writes every change noted so far, in one statement.
pub async fn flush(c: &mut WriteCtx) -> Result<(), WriteError> {
    let rows = c.take_history();
    if rows.is_empty() {
        return Ok(());
    }
    let q = query!(
        "UNWIND $rows AS row MATCH (o:Obj {_id: row.obj}) CREATE (o)-[:HAS_CHANGE]->(:Change {_id: row.id, _obj: row.obj, \
         at: row.at, user: row.user, acting_plugin: row.acting, origin: row.origin, batch: row.batch, import: row.import, \
         op: row.op, field: row.field, old: row.old, new: row.new})"
    )
    .param("rows", PropertyValue::MapArray(rows));
    c.write(q).await?;
    Ok(())
}

pub fn id_json(id: ObjId) -> Json {
    Json::String(id.to_string())
}

/// Removes every history record of `ids` (2g).
pub async fn purge(c: &mut WriteCtx, ids: &[ObjId]) -> Result<(), WriteError> {
    c.forget_history(ids);
    let q = query!("MATCH (ch:Change) WHERE ch._obj IN $ids DETACH DELETE ch").param("ids", super::nodes::ids_param(ids));
    c.write(q).await?;
    Ok(())
}