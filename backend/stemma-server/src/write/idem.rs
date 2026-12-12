/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Idempotency records (D35, D43): `(:Idem {key, hash, code, ids, at})`.
//!
//! A record holds only the HTTP status and the `_id`s the request returned,
//! never field values, and is kept for 24 hours. Deleting an object deletes
//! every record that mentions it.

use super::nodes::{ids_param, str_col};
use super::{ObjId, WriteCtx, WriteError, WriteResult};
use query_builder::query;
use query_builder::values::{PropertyValue, RowValue};
use sha2::{Digest, Sha256};

const KEEP_MS: i64 = 24 * 60 * 60 * 1000;

/// A request carrying an `Idempotency-Key`. `key` is scoped to the user
/// and route; `hash` identifies the body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub key: String,
    pub hash: String,
}

impl Request {
    pub fn new(user: &str, route: &str, key: &str, body: &[u8]) -> Self {
        let hash = Sha256::digest(body).iter().map(|b| format!("{b:02x}")).collect();
        Self { key: format!("{user}|{route}|{key}"), hash }
    }
}

/// What is kept of a request's outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub code: u16,
    pub ids: Vec<String>,
}

/// A transaction's result that can be stored for, and rebuilt from, an
/// idempotency record. Only results made of status and `_id`s qualify.
pub trait Storable: Sized {
    fn to_stored(&self) -> Stored {
        Stored { code: 200, ids: Vec::new() }
    }

    fn from_stored(_s: Stored) -> Option<Self> {
        None
    }
}

impl Storable for () {}
impl Storable for WriteResult {}
impl Storable for Vec<WriteResult> {}
impl Storable for usize {}

impl Storable for Stored {
    fn to_stored(&self) -> Stored {
        self.clone()
    }

    fn from_stored(s: Stored) -> Option<Self> {
        Some(s)
    }
}

/// The stored outcome for `req`, if there is a current one. A record for
/// the same key with a different body is a mismatch.
pub async fn find(c: &mut WriteCtx, req: &Request) -> Result<Option<Stored>, WriteError> {
    let q = query!("MATCH (i:Idem {key: $key}) RETURN i.hash AS hash, i.code AS code, i.ids AS ids, i.at AS at")
        .param("key", req.key.clone());
    let rows = c.read(q).await?.rows;
    let Some(row) = rows.first() else { return Ok(None) };
    let at = match row.columns.get("at") {
        Some(RowValue::Scalar(PropertyValue::Integer(i))) => *i,
        _ => 0,
    };
    if chrono::Utc::now().timestamp_millis() - at > KEEP_MS {
        let q = query!("MATCH (i:Idem {key: $key}) DELETE i").param("key", req.key.clone());
        c.write(q).await?;
        return Ok(None);
    }
    if str_col(row, "hash").as_deref() != Some(req.hash.as_str()) {
        return Err(WriteError::IdempotencyMismatch);
    }
    let code = match row.columns.get("code") {
        Some(RowValue::Scalar(PropertyValue::Integer(i))) => *i as u16,
        _ => 200,
    };
    let ids = match row.columns.get("ids") {
        Some(RowValue::Scalar(PropertyValue::StringArray(a))) => a.clone(),
        _ => Vec::new(),
    };
    Ok(Some(Stored { code, ids }))
}

pub async fn store(c: &mut WriteCtx, req: &Request, s: &Stored) -> Result<(), WriteError> {
    let q = query!("CREATE (:Idem {key: $key, hash: $hash, code: $code, ids: $ids, at: $at})")
        .param("key", req.key.clone())
        .param("hash", req.hash.clone())
        .param("code", s.code as i64)
        .param("ids", PropertyValue::StringArray(s.ids.clone()))
        .param("at", chrono::Utc::now().timestamp_millis());
    c.write(q).await?;
    Ok(())
}

/// Deletes every record that mentions any of `ids` (D43).
pub async fn purge(c: &mut WriteCtx, ids: &[ObjId]) -> Result<(), WriteError> {
    let q = query!("MATCH (i:Idem) WHERE ANY(x IN i.ids WHERE x IN $ids) DELETE i").param("ids", ids_param(ids));
    c.write(q).await?;
    Ok(())
}