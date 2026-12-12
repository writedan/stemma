/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The write path (phase 2c): the only way instance data changes.
//!
//! Every write runs inside one Neo4j transaction held by a [`WriteCtx`]. A
//! caller opens one with [`transact`], applies any number of [`WriteOp`]s
//! with [`apply`], and the driver commits. The transaction is retried, from
//! scratch, when the database reports a temporary problem (D46).
//!
//! This module and its children write Cypher directly, as only the write
//! path may: it is what keeps revisions, history, identifier keys and
//! search keys in step with the data.
//!
//! Storage (D22): every stored node is
//! ``(:Obj:`<plugin>::<Entity>` {_id, _rev, _plugin, _entity, _scheme, ...})``.
//! A top-level, identifiable instance also has `_root: true`. A type value
//! node (a variant with a payload) has `_entity` = the variant and
//! `_type` = its type. A field is a scalar property, a `HAS_VALUE {name}`
//! relationship, or for a variant without a payload a tag property. A `via`
//! field's edge entity is owned through `HAS_VALUE {name}` and points at its
//! target with `HAS_TARGET`. Whether a `HAS_VALUE` owns its target is read
//! from the owning node's own scheme (`FieldDef::is_owned`).
//!
//! Locking (D24): an op locks what it names, re-reads what it depends on,
//! locks what that reveals, and re-checks. A node's root is found by walking
//! owners; writes lock the root, so two writes to the same tree run one
//! after the other.

pub mod blobs;
pub mod create;
pub mod delete;
pub mod history;
pub mod ident;
pub mod idem;
pub mod nodes;
pub mod patch;
pub mod rewire;
pub mod search;
pub mod tree;

use crate::schema::PluginId;
use neo4rs::{Graph, Txn};
use query_builder::neo4rs::{execute_in, ErrorKind};
use query_builder::values::QueryResult;
use query_builder::Query;
use serde::Serialize;
use serde_json::Value as Json;
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use uuid::Uuid;

pub use patch::FieldPatch;

pub type ObjId = Uuid;
pub type Hash = String;

/// How many times a transaction is tried again after a temporary failure.
pub const RETRIES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    User,
    Function,
    Hook,
    Import,
    Migration,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::User => "user",
            Origin::Function => "function",
            Origin::Hook => "hook",
            Origin::Import => "import",
            Origin::Migration => "migration",
        }
    }
}

/// Who is writing (2b): a user, and the plugin acting for them, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Principal {
    pub user: String,
    pub acting_plugin: Option<PluginId>,
}

impl Principal {
    /// Until sign-in exists, every request is made by `STEMMA_LOCAL_USER`.
    pub fn local() -> Self {
        let user = std::env::var("STEMMA_LOCAL_USER")
            .ok()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or_else(|| "local".to_string());
        Self { user, acting_plugin: None }
    }
}

/// What one transaction is for.
#[derive(Debug, Clone)]
pub struct TxnSpec {
    pub principal: Principal,
    pub origin: Origin,
    pub batch: Option<Uuid>,
    pub import: Option<Uuid>,
    pub idempotency: Option<idem::Request>,
}

impl TxnSpec {
    pub fn user(principal: Principal) -> Self {
        Self { principal, origin: Origin::User, batch: None, import: None, idempotency: None }
    }
}

pub struct WriteCtx {
    pub txn: Option<Txn>,
    pub principal: Principal,
    pub origin: Origin,
    pub batch: Option<Uuid>,
    pub import: Option<Uuid>,
    pub hook_chain: Vec<PluginId>,
    pub poisoned: bool,
    pub locked: BTreeSet<ObjId>,
    pub created: BTreeSet<ObjId>,
    pub written: BTreeSet<ObjId>,
    pub deleted: BTreeSet<ObjId>,
    pub touched_roots: BTreeSet<ObjId>,
    pub added_blobs: BTreeSet<Hash>,
    pub removed_blobs: BTreeSet<Hash>,
    /// Records whose file fields changed, so their file references are
    /// brought up to date at commit.
    pub blob_nodes: BTreeSet<ObjId>,
    /// `$label` → `_id`, for refs between ops of one batch.
    pub labels: BTreeMap<String, ObjId>,
    /// Set by any statement that changes data during the current op, so a
    /// failed op that already wrote something poisons the attempt.
    op_dirty: bool,
}

pub type Ctx = Arc<tokio::sync::Mutex<WriteCtx>>;

impl WriteCtx {
    fn new(txn: Txn, spec: &TxnSpec) -> Self {
        Self {
            txn: Some(txn),
            principal: spec.principal.clone(),
            origin: spec.origin,
            batch: spec.batch,
            import: spec.import,
            hook_chain: Vec::new(),
            poisoned: false,
            locked: BTreeSet::new(),
            created: BTreeSet::new(),
            written: BTreeSet::new(),
            deleted: BTreeSet::new(),
            touched_roots: BTreeSet::new(),
            added_blobs: BTreeSet::new(),
            removed_blobs: BTreeSet::new(),
            blob_nodes: BTreeSet::new(),
            labels: BTreeMap::new(),
            op_dirty: false,
        }
    }

    /// Runs a statement that only reads.
    pub async fn read(&mut self, q: Query) -> Result<QueryResult, WriteError> {
        self.run(q).await
    }

    /// Runs a statement that changes data.
    pub async fn write(&mut self, q: Query) -> Result<QueryResult, WriteError> {
        self.op_dirty = true;
        self.run(q).await
    }

    async fn run(&mut self, q: Query) -> Result<QueryResult, WriteError> {
        if self.poisoned {
            return Err(WriteError::Poisoned);
        }
        let txn = self.txn.as_mut().ok_or(WriteError::Poisoned)?;
        match execute_in(txn, &q).await {
            Ok(r) => Ok(r),
            Err(e) => {
                self.poisoned = true;
                Err(WriteError::from_db(e))
            }
        }
    }

    /// Marks an existing node as written in this transaction (2d). Nodes
    /// created here stay at `_rev` 1.
    pub(crate) fn mark_written(&mut self, id: ObjId) {
        if !self.created.contains(&id) {
            self.written.insert(id);
        }
    }

    /// Resolves an `_id` given by a caller: a UUID, or a `$label` from an
    /// earlier op of the same batch.
    pub fn resolve_id(&self, s: &str) -> Result<ObjId, WriteError> {
        if s.starts_with('$') {
            return self
                .labels
                .get(s)
                .copied()
                .ok_or_else(|| WriteError::Invalid(format!("Nothing earlier in this batch is called \"{s}\".")));
        }
        Uuid::parse_str(s).map_err(|_| WriteError::Invalid(format!("\"{s}\" isn't a valid record number.")))
    }
}

/// One thing a write blocked on (2g).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Blocker {
    pub id: ObjId,
    pub plugin: String,
    pub entity: String,
    pub field: Option<String>,
    pub reason: &'static str,
}

#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
    #[error("{message}")]
    Conflict { message: String, current_rev: Option<i64> },
    #[error("{0}")]
    NeedsMigration(String),
    #[error("This can't be deleted while other records depend on it.")]
    Blocked { blockers: Vec<Blocker> },
    #[error("{0}")]
    Forbidden(String),
    #[error("The change may or may not have been saved, because the connection to the database was lost. Check before trying again.")]
    OutcomeUnknown,
    #[error("This request was already made with different contents.")]
    IdempotencyMismatch,
    #[error("The database is busy. Please try again.")]
    Transient(String),
    #[error("The database is unavailable right now. Please try again shortly.")]
    Unavailable,
    #[error("An earlier step of this change failed, so nothing more can be done in it.")]
    Poisoned,
    #[error("Something went wrong saving this change.")]
    Database(#[source] anyhow::Error),
}

impl WriteError {
    pub fn from_db(e: query_builder::neo4rs::Error) -> Self {
        if e.code().is_some_and(|c| c.ends_with("EntityNotFound")) {
            return WriteError::Transient(format!("{e}"));
        }
        if let ErrorKind::ConstraintViolation { .. } = e.kind() {
            let label = e.constraint().and_then(|c| c.label);
            if matches!(label.as_deref(), Some("IdentKey" | "Idem")) {
                return WriteError::Transient(format!("{e}"));
            }
        }
        match e.kind() {
            ErrorKind::Transient { .. } => WriteError::Transient(format!("{e}")),
            ErrorKind::Unavailable { .. } => WriteError::Unavailable,
            _ => WriteError::Database(anyhow::Error::new(e)),
        }
    }

    /// Whether a fresh attempt may succeed (D46).
    pub fn is_retryable(&self) -> bool {
        matches!(self, WriteError::Transient(_) | WriteError::Unavailable)
    }

    pub fn reverify() -> Self {
        WriteError::Transient("something this change depends on changed while it was being made".into())
    }

    pub fn code(&self) -> &'static str {
        match self {
            WriteError::NotFound(_) => "not_found",
            WriteError::Invalid(_) => "invalid",
            WriteError::Conflict { .. } => "conflict",
            WriteError::NeedsMigration(_) => "needs_migration",
            WriteError::Blocked { .. } => "blocked",
            WriteError::Forbidden(_) => "forbidden",
            WriteError::OutcomeUnknown => "outcome_unknown",
            WriteError::IdempotencyMismatch => "idempotency_mismatch",
            WriteError::Transient(_) => "busy",
            WriteError::Unavailable => "unavailable",
            WriteError::Poisoned => "aborted",
            WriteError::Database(_) => "database",
        }
    }

    pub fn status(&self) -> u16 {
        match self {
            WriteError::NotFound(_) => 404,
            WriteError::Invalid(_) => 400,
            WriteError::Conflict { .. } | WriteError::NeedsMigration(_) | WriteError::Blocked { .. } => 409,
            WriteError::Forbidden(_) => 403,
            WriteError::OutcomeUnknown | WriteError::Unavailable | WriteError::Transient(_) => 503,
            WriteError::IdempotencyMismatch => 422,
            WriteError::Poisoned | WriteError::Database(_) => 500,
        }
    }
}

impl From<anyhow::Error> for WriteError {
    fn from(e: anyhow::Error) -> Self {
        WriteError::Invalid(format!("{e:#}"))
    }
}

pub enum WriteOp {
    Create { plugin: PluginId, entity: String, payload: Json },
    Patch { id: ObjId, field: String, expect_rev: Option<i64>, patch: FieldPatch },
    Delete { id: ObjId, expect_rev: Option<i64> },
    Relink { from: ObjId, to: ObjId },
    Move { child: ObjId, new_owner: ObjId, field: String },
}

/// What an op did: the object it created, patched or deleted (or, for
/// relink and move, the object that was re-pointed or moved).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteResult {
    pub id: ObjId,
}

/// Applies one op inside `ctx`'s transaction.
pub async fn apply(ctx: &Ctx, op: WriteOp) -> Result<WriteResult, WriteError> {
    let mut c = ctx.lock().await;
    if c.poisoned {
        return Err(WriteError::Poisoned);
    }
    c.op_dirty = false;
    let r = match op {
        WriteOp::Create { plugin, entity, payload } => create::create_root(&mut c, &plugin, &entity, &payload).await,
        WriteOp::Patch { id, field, expect_rev, patch } => {
            patch::patch(&mut c, id, &field, expect_rev, &patch).await.map(|_| id)
        }
        WriteOp::Delete { id, expect_rev } => delete::delete(&mut c, id, expect_rev).await.map(|_| id),
        WriteOp::Relink { from, to } => rewire::relink(&mut c, from, to).await.map(|_| from),
        WriteOp::Move { child, new_owner, field } => {
            rewire::move_child(&mut c, child, new_owner, &field).await.map(|_| child)
        }
    };
    match r {
        Ok(id) => Ok(WriteResult { id }),
        Err(e) => {
            if c.op_dirty {
                c.poisoned = true;
            }
            Err(e)
        }
    }
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Runs `body` in a fresh transaction and commits it, trying again on
/// temporary failures (D46). Each attempt gets a fresh transaction and a
/// fresh [`WriteCtx`], so `body` must be safe to run more than once.
///
/// With an idempotency key (D35), a repeated request returns what the first
/// one returned; `T` is then [`idem::Stored`].
pub async fn transact<T, F>(graph: &Graph, spec: TxnSpec, body: F) -> Result<T, WriteError>
where
    T: idem::Storable + Send,
    F: for<'a> Fn(&'a Ctx) -> BoxFuture<'a, Result<T, WriteError>>,
{
    let mut last = None;
    for _ in 0..=RETRIES {
        let txn = match graph.start_txn().await {
            Ok(t) => t,
            Err(_) => {
                last = Some(WriteError::Unavailable);
                continue;
            }
        };
        let ctx: Ctx = Arc::new(tokio::sync::Mutex::new(WriteCtx::new(txn, &spec)));

        if let Some(req) = &spec.idempotency {
            let found = {
                let mut c = ctx.lock().await;
                idem::find(&mut c, req).await
            };
            match found {
                Ok(Some(stored)) => {
                    rollback(ctx).await;
                    return T::from_stored(stored).ok_or(WriteError::IdempotencyMismatch);
                }
                Ok(None) => {}
                Err(e) => {
                    rollback(ctx).await;
                    if e.is_retryable() {
                        last = Some(e);
                        continue;
                    }
                    return Err(e);
                }
            }
        }

        match body(&ctx).await {
            Ok(value) => {
                let record = spec.idempotency.as_ref().map(|req| (req.clone(), value.to_stored()));
                match commit(ctx, record).await {
                    Ok(()) => return Ok(value),
                    Err(e) if e.is_retryable() => last = Some(e),
                    Err(e) => return Err(e),
                }
            }
            Err(e) => {
                rollback(ctx).await;
                if e.is_retryable() {
                    last = Some(e);
                    continue;
                }
                return Err(e);
            }
        }
    }
    Err(last.unwrap_or(WriteError::Unavailable))
}

async fn rollback(ctx: Ctx) {
    let txn = ctx.lock().await.txn.take();
    if let Some(txn) = txn {
        let _ = txn.rollback().await;
    }
}

/// Finishes a transaction (2c): bumps revisions, rebuilds search keys,
/// updates file references, stores the idempotency record, then takes the
/// file locks, checks the files and commits. Files nobody uses any more are
/// deleted after the commit, while their locks are still held (3c). Only
/// reads happen while the file locks are held (see `blobs`).
pub async fn commit(ctx: Ctx, idem_record: Option<(idem::Request, idem::Stored)>) -> Result<(), WriteError> {
    let ctx = Arc::try_unwrap(ctx).map_err(|_| {
        WriteError::Database(anyhow::anyhow!("commit: the transaction is still in use elsewhere"))
    })?;
    let mut c = ctx.into_inner();
    if c.poisoned {
        if let Some(txn) = c.txn.take() {
            let _ = txn.rollback().await;
        }
        return Err(WriteError::Poisoned);
    }
    let r = finish(&mut c, idem_record).await;
    let txn = c.txn.take();
    let Some(txn) = txn else { return Err(WriteError::Poisoned) };
    let (guards, unused) = match r {
        Ok(g) => g,
        Err(e) => {
            let _ = txn.rollback().await;
            return Err(e);
        }
    };
    let committed = txn.commit().await;
    if committed.is_ok() {
        blobs::delete_unused(&unused).await;
    }
    drop(guards);
    match committed {
        Ok(()) => Ok(()),
        Err(e) => {
            let e = query_builder::neo4rs::classify_driver_error(e);
            match e.kind() {
                ErrorKind::Unavailable { .. } => Err(WriteError::OutcomeUnknown),
                _ => Err(WriteError::from_db(e)),
            }
        }
    }
}

async fn finish(
    c: &mut WriteCtx,
    idem_record: Option<(idem::Request, idem::Stored)>,
) -> Result<(blobs::Guards, Vec<Hash>), WriteError> {
    let bump: Vec<ObjId> = c
        .written
        .iter()
        .filter(|id| !c.created.contains(id) && !c.deleted.contains(id))
        .copied()
        .collect();
    nodes::bump_revs(c, &bump).await?;

    let roots: Vec<ObjId> = c.touched_roots.iter().filter(|r| !c.deleted.contains(r)).copied().collect();
    for root in roots {
        search::rebuild(c, root).await?;
    }

    blobs::sync_refs(c).await?;
    if let Some((req, stored)) = idem_record {
        idem::store(c, &req, &stored).await?;
    }

    let hashes: BTreeSet<Hash> = c.added_blobs.union(&c.removed_blobs).cloned().collect();
    let guards = blobs::lock(hashes).await;
    blobs::check_added(c).await?;
    let unused = blobs::unused(c).await?;
    Ok((guards, unused))
}