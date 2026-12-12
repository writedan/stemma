/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! A record's history (2f), who points at it (2h), and finding a record by
//! its identifier (D25), read through any [`ReadCtx`], so the routes and
//! plugin code share them.

use super::ReadCtx;
use crate::convert::property_to_json;
use crate::schema::PluginId;
use crate::write::nodes::{id_col, str_col, NodeRec};
use crate::write::rewire::Referrer;
use crate::write::{ident, ObjId, WriteError};
use query_builder::query;
use query_builder::values::{PropertyValue, RowValue};
use serde_json::{json, Value as Json};

/// A page of `id`'s history, newest first. `cursor` is the `_id` of the
/// last change of the previous page.
pub async fn changes(rc: &mut ReadCtx, id: ObjId, limit: i64, cursor: Option<String>) -> Result<Json, WriteError> {
    rc.flush_history().await?;
    let q = query!("MATCH (c:Change {_obj: $id}) WHERE c._id < $cursor RETURN c ORDER BY c._id DESC LIMIT $limit")
        .param("id", id.to_string())
        .param("cursor", cursor.unwrap_or_else(|| "~".to_string()))
        .param("limit", limit);
    let rows = rc.read(q).await?.nodes_for("c");
    let parse = |v: Option<&PropertyValue>| match v {
        Some(PropertyValue::String(s)) => serde_json::from_str(s).unwrap_or(Json::Null),
        _ => Json::Null,
    };
    let text = |v: Option<&PropertyValue>| v.cloned().map(property_to_json).unwrap_or(Json::Null);
    let items: Vec<Json> = rows
        .iter()
        .map(|c| {
            let p = &c.properties;
            json!({
                "_id": text(p.get("_id")),
                "at": text(p.get("at")),
                "user": text(p.get("user")),
                "actingPlugin": text(p.get("acting_plugin")),
                "origin": text(p.get("origin")),
                "batch": text(p.get("batch")),
                "import": text(p.get("import")),
                "op": text(p.get("op")),
                "field": text(p.get("field")),
                "old": parse(p.get("old")),
                "new": parse(p.get("new")),
            })
        })
        .collect();
    let next = if items.len() as i64 == limit { items.last().map(|i| i["_id"].clone()) } else { None };
    Ok(json!({ "items": items, "next": next }))
}

/// Who points at `id`, from outside it: refs, and `via` edges (reported as
/// the edge's owner, with `via: true`).
pub async fn referrers(rc: &mut ReadCtx, id: ObjId) -> Result<Vec<Referrer>, WriteError> {
    let q = query!(
        "MATCH (r:Obj)-[e:HAS_VALUE|HAS_TARGET]->(n:Obj {_id: $id}) RETURN r, type(e) AS t, e.name AS f"
    )
    .param("id", id.to_string());
    let rows = rc.read(q).await?.rows;
    let mut out = Vec::new();
    for row in &rows {
        let (Some(RowValue::Node(r)), Some(t)) = (row.columns.get("r"), str_col(row, "t")) else { continue };
        let r = NodeRec::from_node(r)?;
        if t == "HAS_TARGET" {
            let q = query!("MATCH (o:Obj)-[v:HAS_VALUE]->(e:Obj {_id: $e}) RETURN o, v.name AS f").param("e", r.id.to_string());
            for row in rc.read(q).await?.rows {
                let (Some(RowValue::Node(o)), Some(field)) = (row.columns.get("o"), str_col(&row, "f")) else { continue };
                let o = NodeRec::from_node(o)?;
                out.push(Referrer { id: o.id, plugin: o.plugin.to_string(), entity: o.entity.clone(), field, via: true, edge: Some(r.id) });
            }
            continue;
        }
        let Some(field) = str_col(row, "f") else { continue };
        if r.fields()?.iter().any(|d| d.name == field && d.is_owned()) {
            continue;
        }
        out.push(Referrer { id: r.id, plugin: r.plugin.to_string(), entity: r.entity.clone(), field, via: false, edge: None });
    }
    out.sort_by(|a, b| (a.id, &a.field).cmp(&(b.id, &b.field)));
    Ok(out)
}

/// The root of `plugin`'s `entity` with identifier `value`.
pub async fn find_by_identifier(rc: &mut ReadCtx, plugin: &PluginId, entity: &str, value: &str) -> Result<Option<ObjId>, WriteError> {
    let normalized = ident::normalize(plugin, entity, value)?;
    let q = query!("MATCH (k:IdentKey {k: $k})-[:IDENTIFIES]->(n:Obj) RETURN n._id AS id").param("k", ident::key(plugin, entity, &normalized));
    Ok(rc.read(q).await?.rows.iter().find_map(|r| id_col(r, "id")))
}
