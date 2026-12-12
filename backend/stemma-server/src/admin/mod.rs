/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Database administration: constraints and indexes, and rebuilding search
//! keys (2j).
//!
//! This module writes directly only to record which search-key settings the
//! keys were last built with (`:StemmaState {key: 'searchIndex'}`), which
//! is host bookkeeping rather than instance data. The keys themselves are
//! rebuilt through the write path.

use crate::scalars::KeyConfig;
use crate::write::{self, nodes, search, Ctx, Principal, TxnSpec, WriteError};
use anyhow::{Context, Result};
use neo4rs::Graph;
use query_builder::neo4rs::{ensure, execute};
use query_builder::query;
use query_builder::schema::SchemaOp;
use query_builder::values::{PropertyValue, RowValue};

/// Roots rebuilt per transaction.
pub const REINDEX_CHUNK: i64 = 500;

pub fn schema_ops() -> Vec<SchemaOp> {
    let unique = |label: &str, prop: &str| SchemaOp::Unique { label: label.into(), prop: prop.into() };
    let index = |label: &str, props: &[&str]| SchemaOp::Index {
        label: label.into(),
        props: props.iter().map(|p| p.to_string()).collect(),
    };
    vec![
        unique("Obj", "_id"),
        unique("IdentKey", "k"),
        unique("BlobRef", "hash"),
        unique("Idem", "key"),
        index("Obj", &["_import"]),
        index("Obj", &["_plugin", "_root"]),
        index("Change", &["_obj"]),
        index("SearchKey", &["_plugin", "_entity", "key", "v"]),
        index("SearchKey", &["_plugin", "_entity", "key", "vl"]),
        index("SearchKey", &["_plugin", "_entity", "key", "v2"]),
    ]
}

/// Creates the constraints and indexes the write path relies on.
pub async fn ensure_schema(graph: &Graph) -> Result<()> {
    ensure(graph, &schema_ops()).await.context("couldn't set up the database's constraints and indexes")
}

/// Rebuilds the search keys of every root of `plugin` (or of every plugin),
/// one chunk per transaction, each root under its lock. Returns how many
/// roots were rebuilt.
pub async fn reindex(graph: &Graph, plugin: Option<&str>) -> Result<usize, WriteError> {
    let mut after = String::new();
    let mut done = 0;
    loop {
        let q = query!(
            "MATCH (n:Obj {_root: true}) WHERE n._id > $after AND ($plugin = '' OR n._plugin = $plugin) \
             RETURN n._id AS id ORDER BY n._id LIMIT $limit"
        )
        .param("after", after.clone())
        .param("plugin", plugin.unwrap_or_default())
        .param("limit", REINDEX_CHUNK);
        let rows = execute(graph, &q).await.map_err(WriteError::from_db)?.rows;
        let ids: Vec<write::ObjId> = rows.iter().filter_map(|r| nodes::id_col(r, "id")).collect();
        let Some(last) = ids.last() else { return Ok(done) };
        after = last.to_string();
        let n = write::transact(graph, TxnSpec::user(Principal::local()), |ctx: &Ctx| {
            let ids = ids.clone();
            Box::pin(async move {
                let mut c = ctx.lock().await;
                nodes::lock(&mut c, &ids).await?;
                for id in &ids {
                    c.touched_roots.insert(*id);
                }
                Ok(ids.len())
            })
        })
        .await?;
        done += n;
    }
}

/// Rebuilds every search key if the server version or the key settings
/// changed since they were last built.
pub async fn reindex_if_needed(graph: &Graph) -> Result<()> {
    let release = search::host_release();
    let approx = KeyConfig::from_env().approx_years as i64;
    let r = execute(
        graph,
        &query!("MATCH (s:StemmaState {key: 'searchIndex'}) RETURN s.release AS release, s.approxYears AS approx"),
    )
    .await
    .context("couldn't check the search index")?;
    let current = r.rows.first().map(|row| {
        let release = match row.columns.get("release") {
            Some(RowValue::Scalar(PropertyValue::String(s))) => s.clone(),
            _ => String::new(),
        };
        let approx = match row.columns.get("approx") {
            Some(RowValue::Scalar(PropertyValue::Integer(i))) => *i,
            _ => -1,
        };
        (release, approx)
    });
    if current.as_ref() == Some(&(release.clone(), approx)) {
        return Ok(());
    }
    let n = reindex(graph, None).await.map_err(|e| anyhow::anyhow!("couldn't rebuild the search index: {e}"))?;
    if n > 0 {
        println!("Rebuilt the search keys of {n} records");
    }
    execute(
        graph,
        &query!("MERGE (s:StemmaState {key: 'searchIndex'}) SET s.release = $release, s.approxYears = $approx")
            .param("release", release)
            .param("approx", approx),
    )
    .await
    .context("couldn't record the search index settings")?;
    Ok(())
}