/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The read path (phase 3a, 3b): reading records, searching for them, and
//! reading their history, each inside one read transaction held by a
//! [`ReadCtx`].
//!
//! Nothing here changes data. A [`ReadCtx`] refuses any statement that
//! would write, which is also how plugin code called during a read is kept
//! to read-only host imports (4e).
//!
//! A [`ReadCtx`] reads through a [`Source`]: its own read transaction, or a
//! write transaction it borrows, so a plugin reading during a write sees
//! what the write has done so far. A `Source` is a cheap handle that can be
//! handed to plugin code, which holds it only while it runs.

pub mod history;
pub mod render;
pub mod search;
pub mod summary;

use crate::plugins::runtime::Session;
use crate::write::{Ctx, Principal, WriteError};
use neo4rs::{Graph, Txn};
use query_builder::neo4rs::execute_in;
use query_builder::values::QueryResult;
use query_builder::Query;
use std::sync::Arc;

/// Selections nested deeper than this are refused (3a, 3f).
pub const MAX_DEPTH: usize = 8;

/// How values are shown: as stored, or (`?display=1&locale=...`) as
/// `{ "value", "display" }`, with `display` written for a person to read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shown {
    pub display: Option<String>,
}

impl Shown {
    pub fn raw() -> Self {
        Self::default()
    }

    pub fn displayed(locale: impl Into<String>) -> Self {
        Self { display: Some(locale.into()) }
    }

    /// From `?display=1&locale=...`; the locale defaults to English.
    pub fn from_params(display: Option<&str>, locale: Option<&str>) -> Self {
        match display.map(str::trim) {
            Some("1" | "true" | "yes") => Self::displayed(locale.filter(|l| !l.trim().is_empty()).unwrap_or("en")),
            _ => Self::raw(),
        }
    }

    pub fn locale(&self) -> &str {
        self.display.as_deref().unwrap_or("en")
    }
}

/// Where a read's statements go.
#[derive(Clone)]
pub enum Source {
    Txn(Arc<tokio::sync::Mutex<Option<Txn>>>),
    Write(Ctx),
}

impl Source {
    pub fn of(txn: Txn) -> Self {
        Source::Txn(Arc::new(tokio::sync::Mutex::new(Some(txn))))
    }
}

pub struct ReadCtx {
    src: Source,
    pub principal: Principal,
    pub shown: Shown,
    pub session: Arc<Session>,
    /// How many summaries deep the current read is (`summary`).
    pub summary_depth: usize,
}

impl ReadCtx {
    pub async fn begin(graph: &Graph, principal: Principal, shown: Shown) -> Result<ReadCtx, WriteError> {
        let txn = graph.start_txn().await.map_err(|_| WriteError::Unavailable)?;
        Ok(ReadCtx { src: Source::of(txn), principal, shown, session: Session::new(), summary_depth: 0 })
    }

    /// Reads through `src`, which someone else ends.
    pub fn over(src: Source, principal: Principal, shown: Shown, session: Arc<Session>) -> ReadCtx {
        ReadCtx { src, principal, shown, session, summary_depth: 0 }
    }

    pub fn source(&self) -> Source {
        self.src.clone()
    }

    /// Runs a statement that only reads. A statement that would write is
    /// refused before it is sent.
    pub async fn read(&mut self, q: Query) -> Result<QueryResult, WriteError> {
        if !q.is_read_only() {
            return Err(WriteError::Forbidden("Records can't be changed while they are being read.".into()));
        }
        match &self.src {
            Source::Txn(t) => {
                if self.session.is_poisoned() {
                    return Err(WriteError::Poisoned);
                }
                let mut held = t.lock().await;
                let txn = held.as_mut().ok_or(WriteError::Poisoned)?;
                execute_in(txn, &q).await.map_err(|e| {
                    let e = WriteError::from_db(e);
                    self.session.poison(&e);
                    e
                })
            }
            Source::Write(ctx) => {
                let r = ctx.lock().await.read(q).await;
                if let Err(e) = &r {
                    self.session.poison(e);
                }
                r
            }
        }
    }

    /// Writes the history noted so far, when reading inside a write, so a
    /// read of history sees it.
    pub async fn flush_history(&mut self) -> Result<(), WriteError> {
        if let Source::Write(ctx) = &self.src {
            crate::write::history::flush(&mut *ctx.lock().await).await?;
        }
        Ok(())
    }

    /// Ends the transaction, if it is this context's own. Nothing was
    /// written, so it is rolled back.
    pub async fn end(self) {
        if let Source::Txn(t) = self.src {
            if let Some(txn) = t.lock().await.take() {
                let _ = txn.rollback().await;
            }
        }
    }
}

/// Runs `body` in a fresh read transaction, and always ends it.
pub async fn with_read<T, F>(graph: &Graph, shown: Shown, body: F) -> Result<T, WriteError>
where
    F: for<'a> FnOnce(&'a mut ReadCtx) -> crate::write::BoxFuture<'a, Result<T, WriteError>>,
{
    let mut rc = ReadCtx::begin(graph, Principal::local(), shown).await?;
    let r = body(&mut rc).await;
    rc.end().await;
    r
}
