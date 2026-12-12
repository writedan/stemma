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
//! would write, which is also how plugin code called during a read (phase
//! 4) will be kept to read-only host imports.

pub mod render;
pub mod search;

use crate::write::{Principal, WriteError};
use neo4rs::{Graph, Txn};
use query_builder::neo4rs::execute_in;
use query_builder::values::QueryResult;
use query_builder::Query;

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
}

pub struct ReadCtx {
    txn: Option<Txn>,
    pub principal: Principal,
    pub shown: Shown,
}

impl ReadCtx {
    pub async fn begin(graph: &Graph, principal: Principal, shown: Shown) -> Result<ReadCtx, WriteError> {
        let txn = graph.start_txn().await.map_err(|_| WriteError::Unavailable)?;
        Ok(ReadCtx { txn: Some(txn), principal, shown })
    }

    /// Runs a statement that only reads. A statement that would write is
    /// refused before it is sent.
    pub async fn read(&mut self, q: Query) -> Result<QueryResult, WriteError> {
        if !q.is_read_only() {
            return Err(WriteError::Forbidden("Records can't be changed while they are being read.".into()));
        }
        let txn = self.txn.as_mut().ok_or(WriteError::Poisoned)?;
        execute_in(txn, &q).await.map_err(WriteError::from_db)
    }

    /// Ends the transaction. Nothing was written, so it is rolled back.
    pub async fn end(mut self) {
        if let Some(txn) = self.txn.take() {
            let _ = txn.rollback().await;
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