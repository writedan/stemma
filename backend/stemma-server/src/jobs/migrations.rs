/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Bringing records up to their plugin's current schema (4c, D6). Never
//! automatic: a person asks for one record, or for every record of one
//! kind saved under one scheme.
//!
//! * When the record's scheme came from a different release than the
//!   current one, the plugin's `migrate` rewrites it (if the plugin says,
//!   in `[migrations] from`, that it can read that release's records).
//! * When only the schemes it depends on changed (D16), the host updates it
//!   alone, once every part of it from another plugin is up to date.
//!
//! Migrating every record runs as a job, one transaction per record. A
//! record that can't be migrated is listed and skipped.

use super::Job;
use crate::plugins::registry;
use crate::plugins::runtime::{calls, Access};
use crate::schema::{self, PluginId};
use crate::write::{self, migrate, nodes, tree, Acting, Ctx, ObjId, Origin, Principal, TxnSpec, WriteError, WriteOp};
use neo4rs::Graph;
use query_builder::neo4rs::execute;
use query_builder::query;
use query_builder::values::{PropertyValue, RowValue};
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;
use uuid::Uuid;

const PAGE: i64 = 100;

fn db(e: impl std::fmt::Display) -> WriteError {
    WriteError::Database(anyhow::anyhow!("{e:#}"))
}

/// How a record on `scheme` of `plugin` can reach the current scheme.
pub fn route(plugin: &PluginId, scheme: i64) -> &'static str {
    let Ok(current) = schema::current_version(plugin) else { return "unknown" };
    if scheme == current {
        return "current";
    }
    let (Ok(from), Ok(to)) = (schema::published(plugin, scheme), schema::published(plugin, current)) else { return "unknown" };
    if from.source == to.source {
        return "host";
    }
    match registry::head(plugin) {
        Some(r) if r.has_wasm && r.manifest.migrates_from(&from.source) => "plugin",
        _ => "none",
    }
}

/// `GET /migrations`: for each plugin and entity, how many records are on
/// each scheme, and whether they can be brought up to date.
pub async fn overview(graph: &Graph) -> Result<Json, WriteError> {
    let q = query!("MATCH (n:Obj {_root: true}) RETURN n._plugin AS p, n._entity AS e, n._scheme AS s, count(n) AS c");
    let mut groups: BTreeMap<(String, String), Vec<Json>> = BTreeMap::new();
    for row in execute(graph, &q).await.map_err(db)?.rows {
        let text = |k: &str| match row.columns.get(k) {
            Some(RowValue::Scalar(PropertyValue::String(s))) => s.clone(),
            _ => String::new(),
        };
        let int = |k: &str| match row.columns.get(k) {
            Some(RowValue::Scalar(PropertyValue::Integer(i))) => *i,
            _ => 0,
        };
        let plugin = PluginId::new(text("p"));
        let scheme = int("s");
        let source = schema::published(&plugin, scheme).map(|p| p.source.clone()).ok();
        groups.entry((text("p"), text("e"))).or_default().push(json!({
            "scheme": scheme,
            "source": source,
            "count": int("c"),
            "route": route(&plugin, scheme),
        }));
    }
    let items: Vec<Json> = groups
        .into_iter()
        .map(|((p, e), mut schemes)| {
            schemes.sort_by_key(|s| s["scheme"].as_i64());
            let current = schema::current_version(&PluginId::new(p.clone())).ok();
            json!({ "plugin": p, "entity": e, "current": current, "schemes": schemes })
        })
        .collect();
    Ok(json!({ "items": items }))
}

/// Migrates the record (or owned part of one) `id` to its plugin's current
/// scheme, inside `ctx`'s transaction.
pub async fn migrate_one(ctx: &Ctx, id: ObjId) -> Result<(), WriteError> {
    let rec = {
        let mut c = ctx.lock().await;
        nodes::read(&mut c, id).await?
    };
    let plugin = rec.plugin.clone();
    let target = schema::current_version(&plugin).map_err(|e| WriteError::NotFound(format!("{e:#}")))?;
    if rec.scheme == target {
        return Ok(());
    }
    match route(&plugin, rec.scheme) {
        "host" => write::apply(ctx, WriteOp::Rescheme { id, to: target, tree: Json::Null }).await.map(|_| ()),
        "plugin" => {
            let release = registry::head(&plugin).ok_or_else(|| WriteError::NotFound("The plugin isn't installed.".into()))?;
            let from = schema::published(&plugin, rec.scheme)?.source.clone();
            let (session, tree_text) = {
                let mut c = ctx.lock().await;
                nodes::lock_root(&mut c, id).await?;
                let t = tree::load(&mut c, id).await?;
                nodes::lock(&mut c, &t.ids()).await?;
                let j = migrate::tree_json(&mut c, &t, id).await?;
                (c.session.clone(), j.to_string())
            };
            let out = calls::migrate(&release, &session, Access::Write(ctx.clone()), &rec.entity, &from, tree_text).await?;
            let tree: Json = serde_json::from_str(&out).map_err(|_| WriteError::PluginFailed {
                plugin: release.name().to_string(),
                message: "it returned an updated record that isn't JSON".into(),
            })?;
            let acting = Acting::of(&release, Origin::Migration);
            write::apply_as(ctx, Some(acting), WriteOp::Rescheme { id, to: target, tree }).await.map(|_| ())
        }
        _ => Err(WriteError::NeedsMigration(format!(
            "This {} was saved by a version of its plugin that the installed version can't update.",
            rec.entity
        ))),
    }
}

/// Migrates one record in a transaction of its own.
pub async fn migrate_record(graph: &Graph, id: ObjId) -> Result<(), WriteError> {
    let mut spec = TxnSpec::user(Principal::local());
    spec.origin = Origin::Migration;
    write::transact(graph, spec, |ctx: &Ctx| Box::pin(async move { migrate_one(ctx, id).await })).await
}

/// Starts migrating every `entity` of `plugin` on scheme `from`.
pub async fn start(graph: &Graph, plugin: &PluginId, entity: &str, from: i64) -> Result<Uuid, WriteError> {
    if !schema::entity_exists(plugin, entity, from).unwrap_or(false) {
        return Err(WriteError::NotFound(format!("'{plugin}' has no {entity} in its schema version {from}.")));
    }
    let job = Job {
        id: Uuid::now_v7(),
        kind: "migrate".into(),
        plugin: plugin.to_string(),
        entity: Some(entity.into()),
        from: Some(from),
        state: "running".into(),
        user: Principal::local().user,
        ..Default::default()
    };
    super::save(graph, &job).await?;
    spawn(graph.clone(), job.id);
    Ok(job.id)
}

pub fn spawn(graph: Graph, id: Uuid) {
    tokio::spawn(async move {
        if !super::claim(id) {
            return;
        }
        if let Err(e) = run(&graph, id).await {
            eprintln!("migrating records stopped: {e}");
        }
        super::release(id);
    });
}

async fn run(graph: &Graph, id: Uuid) -> Result<(), WriteError> {
    let Some(mut job) = super::get(graph, id).await? else { return Ok(()) };
    let entity = job.entity.clone().unwrap_or_default();
    loop {
        let q = query!(
            "MATCH (n:Obj {_plugin: $p, _entity: $e, _root: true, _scheme: $s}) WHERE n._id > $after \
             RETURN n._id AS id ORDER BY n._id LIMIT $n"
        )
        .param("p", job.plugin.clone())
        .param("e", entity.clone())
        .param("s", job.from.unwrap_or_default())
        .param("after", job.cursor.clone().unwrap_or_default())
        .param("n", PAGE);
        let ids: Vec<ObjId> = execute(graph, &q).await.map_err(db)?.rows.iter().filter_map(|r| nodes::id_col(r, "id")).collect();
        if ids.is_empty() {
            job.state = "done".into();
            return super::save(graph, &job).await;
        }
        for rid in ids {
            if let Err(e) = migrate_record(graph, rid).await {
                job.failures.push(json!({ "_id": rid, "code": e.code(), "message": e.to_string() }));
            } else {
                job.done += 1;
            }
            job.cursor = Some(rid.to_string());
        }
        super::save(graph, &job).await?;
    }
}

pub async fn status(graph: &Graph, id: Uuid) -> Result<Json, WriteError> {
    let job = super::get(graph, id).await?.filter(|j| j.kind == "migrate").ok_or_else(|| WriteError::NotFound(format!("There is no migration {id}.")))?;
    Ok(super::to_json(&job))
}
