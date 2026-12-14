/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Long-running work, done a piece at a time, each piece in its own
//! transaction: imports (4h, D38), migrating many records (4c), and
//! removing a plugin's records (4b).
//!
//! Each job is a `(:Job {_id, kind, plugin, state, ...})` node recording its
//! progress, so it can be followed, resumed after a failure, and picked up
//! again when the server restarts. This module writes those nodes directly,
//! as jobs are one of the modules allowed to: they are the host's own
//! bookkeeping, not records. An import's position is saved in the same
//! transaction as the records each piece creates, so a resumed import never
//! repeats or skips a piece.

pub mod imports;
pub mod migrations;
pub mod uninstall;

use crate::write::{WriteCtx, WriteError};
use neo4rs::Graph;
use query_builder::neo4rs::execute;
use query_builder::query;
use query_builder::values::PropertyValue;
use serde_json::{json, Value as Json};
use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};
use uuid::Uuid;

#[derive(Debug, Clone, Default)]
pub struct Job {
    pub id: Uuid,
    pub kind: String,
    pub plugin: String,
    pub entity: Option<String>,
    pub function: Option<String>,
    pub input: Option<String>,
    pub cursor: Option<String>,
    pub state: String,
    pub done: i64,
    pub from: Option<i64>,
    pub failures: Vec<Json>,
    pub error: Option<String>,
    pub user: String,
    /// An import's extra settings, as JSON: the file's `name`, and `media`,
    /// the files uploaded with it by name.
    pub params: Option<String>,
    /// What an import is waiting to ask the person (D57), as JSON.
    pub questions: Option<String>,
    /// The person's answers, as JSON, given to every later chunk.
    pub answers: Option<String>,
    /// What an import says it did, for the person, as JSON.
    pub summary: Option<String>,
}

fn db(e: impl std::fmt::Display) -> WriteError {
    WriteError::Database(anyhow::anyhow!("{e:#}"))
}

fn opt(v: &Option<String>) -> PropertyValue {
    v.clone().map(PropertyValue::String).unwrap_or(PropertyValue::Null)
}

fn save_query(job: &Job) -> query_builder::Query {
    query!(
        "MERGE (j:Job {_id: $id}) SET j.kind = $kind, j.plugin = $plugin, j.entity = $entity, j.function = $function, \
         j.input = $input, j.cursor = $cursor, j.state = $state, j.done = $done, j.from = $from, j.failures = $failures, \
         j.error = $error, j.user = $user, j.params = $params, j.questions = $questions, j.answers = $answers, \
         j.summary = $summary, j.updated = $now"
    )
    .param("id", job.id.to_string())
    .param("kind", job.kind.clone())
    .param("plugin", job.plugin.clone())
    .param("entity", opt(&job.entity))
    .param("function", opt(&job.function))
    .param("input", opt(&job.input))
    .param("cursor", opt(&job.cursor))
    .param("state", job.state.clone())
    .param("done", job.done)
    .param("from", job.from.map(PropertyValue::Integer).unwrap_or(PropertyValue::Null))
    .param("failures", serde_json::to_string(&job.failures).unwrap_or_else(|_| "[]".into()))
    .param("error", opt(&job.error))
    .param("user", job.user.clone())
    .param("params", opt(&job.params))
    .param("questions", opt(&job.questions))
    .param("answers", opt(&job.answers))
    .param("summary", opt(&job.summary))
    .param("now", chrono::Utc::now().timestamp_millis())
}

pub async fn save(graph: &Graph, job: &Job) -> Result<(), WriteError> {
    execute(graph, &save_query(job)).await.map_err(db)?;
    Ok(())
}

/// Saves `job` inside a write transaction, so its progress commits with
/// the work.
pub async fn save_in(c: &mut WriteCtx, job: &Job) -> Result<(), WriteError> {
    c.write(save_query(job)).await?;
    Ok(())
}

pub async fn get(graph: &Graph, id: Uuid) -> Result<Option<Job>, WriteError> {
    let q = query!("MATCH (j:Job {_id: $id}) RETURN j").param("id", id.to_string());
    let Some(n) = execute(graph, &q).await.map_err(db)?.nodes_for("j").into_iter().next() else { return Ok(None) };
    let p = &n.properties;
    let s = |k: &str| match p.get(k) {
        Some(PropertyValue::String(v)) => Some(v.clone()),
        _ => None,
    };
    let i = |k: &str| match p.get(k) {
        Some(PropertyValue::Integer(v)) => Some(*v),
        _ => None,
    };
    Ok(Some(Job {
        id,
        kind: s("kind").unwrap_or_default(),
        plugin: s("plugin").unwrap_or_default(),
        entity: s("entity"),
        function: s("function"),
        input: s("input"),
        cursor: s("cursor"),
        state: s("state").unwrap_or_default(),
        done: i("done").unwrap_or(0),
        from: i("from"),
        failures: s("failures").and_then(|f| serde_json::from_str(&f).ok()).unwrap_or_default(),
        error: s("error"),
        user: s("user").unwrap_or_default(),
        params: s("params"),
        questions: s("questions"),
        answers: s("answers"),
        summary: s("summary"),
    }))
}

pub fn to_json(job: &Job) -> Json {
    json!({
        "_id": job.id,
        "kind": job.kind,
        "plugin": job.plugin,
        "entity": job.entity,
        "function": job.function,
        "state": job.state,
        "done": job.done,
        "from": job.from,
        "failures": job.failures,
        "error": job.error,
        "questions": job.questions.as_deref().and_then(|q| serde_json::from_str::<Json>(q).ok()),
        "summary": job.summary.as_deref().and_then(|q| serde_json::from_str::<Json>(q).ok()),
    })
}

static RUNNING: LazyLock<Mutex<HashSet<Uuid>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

/// Marks `id` as being worked on; false if it already is.
pub(crate) fn claim(id: Uuid) -> bool {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner()).insert(id)
}

pub(crate) fn release(id: Uuid) {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
}

/// Picks up every job that was running when the server stopped.
pub async fn resume_all(graph: &Graph) -> anyhow::Result<()> {
    let q = query!("MATCH (j:Job) WHERE j.state IN ['running', 'deleting'] RETURN j._id AS id, j.kind AS kind");
    for row in execute(graph, &q).await?.rows {
        let (Some(id), Some(kind)) = (crate::write::nodes::id_col(&row, "id"), crate::write::nodes::str_col(&row, "kind")) else { continue };
        let g = graph.clone();
        match kind.as_str() {
            "import" => imports::spawn(g, id),
            "migrate" => migrations::spawn(g, id),
            "uninstall" => uninstall::spawn(g, id),
            _ => {}
        }
    }
    Ok(())
}
