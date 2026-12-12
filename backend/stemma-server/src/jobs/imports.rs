/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Import jobs (4h, D38).
//!
//! The file to import is uploaded first (`POST /blobs`); the job is started
//! with its hash. The host then calls the plugin's `import-chunk` again and
//! again, each call in its own transaction (origin `import`), until it says
//! it is done. Each call gets the position the last one returned, and the
//! file as `{ "hash", "size", "text" }`. Every record an import creates is
//! tagged with the job's `_id`, so deleting the import deletes them.
//!
//! A failed import stops where it failed, and can be resumed from there.

use super::Job;
use crate::plugins::manifest::FunctionKind;
use crate::plugins::registry;
use crate::plugins::runtime::{calls, Access};
use crate::schema::PluginId;
use crate::write::{self, idem, Acting, Ctx, Origin, Principal, TxnSpec, WriteError, WriteOp};
use neo4rs::Graph;
use query_builder::neo4rs::execute;
use query_builder::query;
use query_builder::values::{PropertyValue, RowValue};
use serde_json::{json, Value as Json};
use uuid::Uuid;

const DELETE_PER_TXN: i64 = 500;

/// Starts importing the uploaded file `hash` with `plugin`'s import
/// function `function`. A repeat of the same request returns the same job.
pub async fn start(graph: &Graph, plugin: &PluginId, function: &str, hash: &str, idempotency: Option<idem::Request>) -> Result<Uuid, WriteError> {
    let (release, decl) = crate::plugins::functions::find(plugin, function)?;
    if decl.kind != FunctionKind::Import {
        return Err(WriteError::Invalid(format!("'{function}' isn't an import.")));
    }
    if !release.caps.import {
        return Err(WriteError::Forbidden(format!("The plugin \"{}\" isn't allowed to import.", release.name())));
    }
    if !crate::blobs::valid_hash(hash) || crate::blobs::store().stat(hash).await.ok().flatten().is_none() {
        return Err(WriteError::Invalid("The file to import hasn't been uploaded. Upload it first, then try again.".into()));
    }
    let job = Job {
        id: Uuid::now_v7(),
        kind: "import".into(),
        plugin: plugin.to_string(),
        function: Some(function.into()),
        input: Some(hash.into()),
        state: "running".into(),
        user: Principal::local().user,
        ..Default::default()
    };
    let mut spec = TxnSpec::user(Principal::local());
    spec.idempotency = idempotency;
    let stored = write::transact(graph, spec, |ctx: &Ctx| {
        let job = job.clone();
        Box::pin(async move {
            super::save_in(&mut *ctx.lock().await, &job).await?;
            Ok(idem::Stored { code: 202, ids: vec![job.id.to_string()] })
        })
    })
    .await?;
    let id = stored.ids.first().and_then(|s| Uuid::parse_str(s).ok()).unwrap_or(job.id);
    spawn(graph.clone(), id);
    Ok(id)
}

pub fn spawn(graph: Graph, id: Uuid) {
    tokio::spawn(async move {
        if !super::claim(id) {
            return;
        }
        let r = match super::get(&graph, id).await {
            Ok(Some(j)) if j.state == "deleting" => delete_all(&graph, j).await,
            Ok(Some(j)) if j.state == "running" => run(&graph, j).await,
            _ => Ok(()),
        };
        if let Err(e) = r {
            eprintln!("an import stopped: {e}");
        }
        super::release(id);
    });
}

async fn input_of(hash: &str) -> Result<String, WriteError> {
    let bytes = crate::plugins::lifecycle::package_bytes(hash).await.map_err(|e| WriteError::Invalid(format!("The file to import can't be read: {e:#}")))?;
    let size = bytes.len();
    let text = String::from_utf8(bytes).map_err(|_| WriteError::Invalid("The file to import isn't text.".into()))?;
    Ok(json!({ "hash": hash, "size": size, "text": text }).to_string())
}

async fn run(graph: &Graph, mut job: Job) -> Result<(), WriteError> {
    let plugin = PluginId::new(job.plugin.clone());
    let function = job.function.clone().unwrap_or_default();
    let input = match input_of(job.input.as_deref().unwrap_or_default()).await {
        Ok(i) => i,
        Err(e) => return fail(graph, job, e).await,
    };
    loop {
        let Some(now) = super::get(graph, job.id).await? else { return Ok(()) };
        if now.state != "running" {
            return Ok(());
        }
        let release = match registry::active(&plugin) {
            Some(r) => r,
            None => return fail(graph, job, WriteError::Forbidden("The plugin doing this import is turned off or removed.".into())).await,
        };
        let mut spec = TxnSpec::user(Principal { user: job.user.clone(), acting_plugin: Some(plugin.clone()) });
        spec.origin = Origin::Import;
        spec.import = Some(job.id);
        let r = write::transact(graph, spec, |ctx: &Ctx| {
            let (release, function, input, mut job) = (release.clone(), function.clone(), input.clone(), job.clone());
            Box::pin(async move {
                let (session, principal) = {
                    let c = ctx.lock().await;
                    (c.session.clone(), c.principal.clone())
                };
                let acting = Acting::of(&release, Origin::Import);
                let next = calls::import_chunk(&release, &session, Access::Write(ctx.clone()), acting, principal, &function, &job.id.to_string(), job.cursor.clone(), input).await?;
                job.cursor = next.clone();
                job.done += 1;
                if next.is_none() {
                    job.state = "done".into();
                }
                super::save_in(&mut *ctx.lock().await, &job).await?;
                Ok(next)
            })
        })
        .await;
        match r {
            Ok(next) => {
                job.done += 1;
                job.cursor = next.clone();
                if next.is_none() {
                    return Ok(());
                }
            }
            Err(e) => return fail(graph, job, e).await,
        }
    }
}

impl idem::Storable for Option<String> {}

async fn fail(graph: &Graph, mut job: Job, e: WriteError) -> Result<(), WriteError> {
    job.state = "failed".into();
    job.error = Some(e.to_string());
    super::save(graph, &job).await?;
    Err(e)
}

/// Resumes a failed import from where it stopped.
pub async fn resume(graph: &Graph, id: Uuid) -> Result<Job, WriteError> {
    let mut job = super::get(graph, id).await?.filter(|j| j.kind == "import").ok_or_else(|| WriteError::NotFound(format!("There is no import {id}.")))?;
    if job.state != "failed" {
        return Err(WriteError::Conflict { message: format!("This import is {}, so it can't be resumed.", job.state), current_rev: None });
    }
    job.state = "running".into();
    job.error = None;
    super::save(graph, &job).await?;
    spawn(graph.clone(), id);
    Ok(job)
}

/// Deletes everything an import created (D38), stopping it first.
pub async fn delete(graph: &Graph, id: Uuid) -> Result<Job, WriteError> {
    let mut job = super::get(graph, id).await?.filter(|j| j.kind == "import").ok_or_else(|| WriteError::NotFound(format!("There is no import {id}.")))?;
    job.state = "deleting".into();
    job.error = None;
    job.failures.clear();
    super::save(graph, &job).await?;
    let g = graph.clone();
    tokio::spawn(async move {
        for _ in 0..600 {
            if super::claim(id) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        if let Err(e) = delete_all(&g, job).await {
            eprintln!("deleting an import stopped: {e}");
        }
        super::release(id);
    });
    super::get(graph, id).await?.ok_or_else(|| WriteError::NotFound(format!("There is no import {id}.")))
}

async fn delete_all(graph: &Graph, mut job: Job) -> Result<(), WriteError> {
    loop {
        let q = query!("MATCH (n:Obj {_import: $id, _root: true}) RETURN n._id AS id ORDER BY n._id LIMIT $n")
            .param("id", job.id.to_string())
            .param("n", DELETE_PER_TXN);
        let ids: Vec<Uuid> = execute(graph, &q)
            .await
            .map_err(|e| WriteError::Database(anyhow::anyhow!("{e}")))?
            .rows
            .iter()
            .filter_map(|r| write::nodes::id_col(r, "id"))
            .collect();
        if ids.is_empty() {
            job.state = "deleted".into();
            return super::save(graph, &job).await;
        }
        let r = write::transact(graph, TxnSpec::user(Principal::local()), |ctx: &Ctx| {
            let ids = ids.clone();
            Box::pin(async move {
                for id in ids {
                    write::apply(ctx, WriteOp::Delete { id, expect_rev: None }).await?;
                }
                Ok(())
            })
        })
        .await;
        if let Err(e) = r {
            job.state = "blocked".into();
            if let WriteError::Blocked { blockers } = &e {
                job.failures = blockers.iter().map(|b| serde_json::to_value(b).unwrap_or_default()).collect();
            }
            job.error = Some(e.to_string());
            super::save(graph, &job).await?;
            return Err(e);
        }
    }
}

/// The job, with how many records it has created so far.
pub async fn status(graph: &Graph, id: Uuid) -> Result<Json, WriteError> {
    let job = super::get(graph, id).await?.filter(|j| j.kind == "import").ok_or_else(|| WriteError::NotFound(format!("There is no import {id}.")))?;
    let q = query!("MATCH (n:Obj {_import: $id, _root: true}) RETURN count(n) AS c").param("id", id.to_string());
    let created = execute(graph, &q)
        .await
        .map_err(|e| WriteError::Database(anyhow::anyhow!("{e}")))?
        .rows
        .first()
        .and_then(|r| match r.columns.get("c") {
            Some(RowValue::Scalar(PropertyValue::Integer(i))) => Some(*i),
            _ => None,
        })
        .unwrap_or(0);
    let mut out = super::to_json(&job);
    out["chunks"] = json!(job.done);
    out["created"] = json!(created);
    Ok(out)
}
