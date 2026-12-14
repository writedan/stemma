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
use crate::plugins::runtime::{calls, wit, Access};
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
pub async fn start(graph: &Graph, plugin: &PluginId, function: &str, hash: &str, params: Json, idempotency: Option<idem::Request>) -> Result<Uuid, WriteError> {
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
        params: (!params.is_null()).then(|| params.to_string()),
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

/// What an import chunk is given: the file's `hash` and `size`, its `text`
/// if it is UTF-8, the import's `name` and `media`, and the person's
/// `answers`. A plugin with `capabilities.files` reads the bytes itself,
/// when and as it needs them, so it isn't sent the text: a large file
/// would otherwise be copied into it at every chunk.
async fn input_of(job: &Job, with_text: bool) -> Result<Json, WriteError> {
    let hash = job.input.as_deref().unwrap_or_default();
    let unreadable = |e: anyhow::Error| WriteError::Invalid(format!("The file to import can't be read: {e:#}"));
    let mut input = if with_text {
        let bytes = crate::plugins::lifecycle::package_bytes(hash).await.map_err(unreadable)?;
        let size = bytes.len();
        json!({ "hash": hash, "size": size, "text": String::from_utf8(bytes).ok() })
    } else {
        let size = crate::blobs::store().stat(hash).await.map_err(|e| unreadable(e.into()))?.map(|m| m.size).unwrap_or(0);
        json!({ "hash": hash, "size": size, "text": null })
    };
    if let Some(Json::Object(p)) = job.params.as_deref().and_then(|p| serde_json::from_str::<Json>(p).ok()) {
        for (k, v) in p {
            input[k] = v;
        }
    }
    input["answers"] = job.answers.as_deref().and_then(|a| serde_json::from_str::<Json>(a).ok()).unwrap_or(Json::Null);
    Ok(input)
}

/// What one chunk did.
#[derive(Debug, Clone)]
enum Next {
    More(String),
    Done,
    Ask,
}

impl idem::Storable for Next {}

async fn run(graph: &Graph, mut job: Job) -> Result<(), WriteError> {
    let plugin = PluginId::new(job.plugin.clone());
    let function = job.function.clone().unwrap_or_default();
    let with_text = registry::active(&plugin).is_none_or(|r| !r.caps.files);
    let input = match input_of(&job, with_text).await {
        Ok(i) => i.to_string(),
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
                let step = calls::import_chunk(&release, &session, Access::Write(ctx.clone()), acting, principal, &function, &job.id.to_string(), job.cursor.clone(), input).await?;
                job.done += 1;
                let next = match step {
                    wit::ImportStep::More(c) => {
                        job.cursor = Some(c.clone());
                        Next::More(c)
                    }
                    wit::ImportStep::Done(summary) => {
                        job.cursor = None;
                        job.state = "done".into();
                        job.summary = summary;
                        Next::Done
                    }
                    wit::ImportStep::Ask((c, questions)) => {
                        job.cursor = Some(c);
                        job.state = "needs_review".into();
                        job.questions = Some(questions);
                        Next::Ask
                    }
                };
                super::save_in(&mut *ctx.lock().await, &job).await?;
                Ok(next)
            })
        })
        .await;
        match r {
            Ok(Next::More(c)) => {
                job.done += 1;
                job.cursor = Some(c);
            }
            Ok(Next::Done) | Ok(Next::Ask) => return Ok(()),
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

/// Gives a waiting import the person's answers (D57) and carries on.
/// Answers may hold `choices`, which the host acts on before the import
/// sees them: each `{ "plugin", "type", "words", "as": "new" | { "same":
/// "<choice>" }, "under"?, "label"? }` adds the words to the user's lists
/// as a new choice, or as a spelling of an existing one. A new choice is
/// called by `label` when the plugin offered a better-written one, and the
/// file's own words are kept as its spelling so they still find it.
pub async fn answer(graph: &Graph, id: Uuid, answers: Json) -> Result<Job, WriteError> {
    let mut job = super::get(graph, id).await?.filter(|j| j.kind == "import").ok_or_else(|| WriteError::NotFound(format!("There is no import {id}.")))?;
    if job.state != "needs_review" {
        return Err(WriteError::Conflict { message: format!("This import is {}, so it isn't waiting for answers.", job.state), current_rev: None });
    }
    let mut answers = answers;
    if let Some(Json::Array(choices)) = answers.get_mut("choices") {
        for c in choices.iter_mut() {
            let s = |k: &str| c.get(k).and_then(Json::as_str).map(str::to_string);
            let (Some(plugin), Some(ty), Some(words)) = (s("plugin"), s("type"), s("words")) else {
                return Err(WriteError::Invalid("Each answer about a choice needs \"plugin\", \"type\" and \"words\".".into()));
            };
            let plugin = PluginId::new(plugin);
            match c.get("as") {
                Some(Json::Object(o)) => {
                    let same = o.get("same").and_then(Json::as_str).ok_or_else(|| WriteError::Invalid("\"as\" should be \"new\" or {\"same\": \"<choice>\"}.".into()))?;
                    crate::lists::add_spelling(graph, &plugin, &ty, same, &words).await?;
                    c["choice"] = json!(same);
                }
                _ => {
                    let label = s("label").filter(|l| !l.trim().is_empty()).unwrap_or_else(|| words.clone());
                    let name = crate::lists::add(graph, &plugin, &ty, &label, s("under").as_deref()).await?;
                    if crate::scalars::text::neutral_key(label.trim()) != crate::scalars::text::neutral_key(words.trim()) {
                        crate::lists::add_spelling(graph, &plugin, &ty, &name, &words).await?;
                    }
                    c["choice"] = json!(name);
                }
            }
        }
    }
    job.answers = Some(answers.to_string());
    job.questions = None;
    job.state = "running".into();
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

/// Deletes newest first: a record an import made can only point at records
/// made before it (a family at its people, a person at its sources), so
/// nothing is ever deleted while something of the import still needs it.
async fn delete_all(graph: &Graph, mut job: Job) -> Result<(), WriteError> {
    loop {
        let q = query!("MATCH (n:Obj {_import: $id, _root: true}) RETURN n._id AS id ORDER BY n._id DESC LIMIT $n")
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
