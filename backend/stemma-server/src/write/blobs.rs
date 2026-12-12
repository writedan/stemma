/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! File references at commit (2c steps 3 to 7, 3c):
//! `(:BlobRef {hash})-[:USED_BY]->(obj)`, one `USED_BY` per record that
//! holds the file in one of its file fields.
//!
//! First [`sync_refs`] brings the references of the records whose file
//! fields changed up to date. Then, holding the lock of every file the
//! transaction added or dropped, [`check_added`] makes sure each added file
//! is really stored and [`unused`] works out which dropped files nobody
//! uses any more. Those are deleted once the transaction has committed,
//! before the locks are released. A deleted record's references go with it.
//!
//! Nothing here writes to the database while holding a file's lock. The
//! database can't see those locks, so a transaction that waited inside the
//! database while holding one could wait forever on another that waits for
//! the lock. A `BlobRef` left with no `USED_BY` is removed by the sweep.

use super::create::is_blob_field;
use super::nodes::{self, ids_param, id_col, str_col};
use super::{Hash, ObjId, WriteCtx, WriteError};
use crate::blobs;
use query_builder::query;
use query_builder::values::PropertyValue;
use std::collections::{BTreeMap, BTreeSet};

pub use crate::blobs::locks::{lock, Guards};

/// Refuses the transaction if a file it refers to hasn't been uploaded.
pub async fn check_added(c: &WriteCtx) -> Result<(), WriteError> {
    let store = blobs::store();
    for h in &c.added_blobs {
        let found = store.stat(h).await.map_err(|e| WriteError::Database(anyhow::Error::new(e)))?;
        if found.is_none() {
            return Err(WriteError::Invalid(format!(
                "The file {h} hasn't been uploaded. Upload it first, then try again."
            )));
        }
    }
    Ok(())
}

fn held(rec: &nodes::NodeRec) -> Result<BTreeSet<Hash>, WriteError> {
    let mut out = BTreeSet::new();
    for f in rec.fields()?.iter().filter(|f| is_blob_field(f)) {
        match rec.props.get(&f.name) {
            Some(PropertyValue::String(s)) => {
                out.insert(s.clone());
            }
            Some(PropertyValue::StringArray(a)) => out.extend(a.iter().cloned()),
            _ => {}
        }
    }
    Ok(out)
}

/// Updates the references of every record whose file fields changed.
pub async fn sync_refs(c: &mut WriteCtx) -> Result<(), WriteError> {
    let changed: Vec<ObjId> = c.blob_nodes.iter().filter(|id| !c.deleted.contains(id)).copied().collect();
    if changed.is_empty() {
        return Ok(());
    }
    let recs = nodes::read_many(c, &changed).await?;
    let q = query!("MATCH (b:BlobRef)-[:USED_BY]->(n:Obj) WHERE n._id IN $ids RETURN n._id AS id, b.hash AS hash")
        .param("ids", ids_param(&changed));
    let mut existing: BTreeMap<ObjId, BTreeSet<Hash>> = BTreeMap::new();
    for row in c.read(q).await?.rows {
        if let (Some(id), Some(h)) = (id_col(&row, "id"), str_col(&row, "hash")) {
            existing.entry(id).or_default().insert(h);
        }
    }
    let mut add = Vec::new();
    let mut drop = Vec::new();
    for (id, rec) in &recs {
        let want = held(rec)?;
        let have = existing.remove(id).unwrap_or_default();
        for h in want.difference(&have) {
            add.push(row(id, h));
        }
        for h in have.difference(&want) {
            drop.push(row(id, h));
        }
    }
    if !add.is_empty() {
        let q = query!(
            "UNWIND $rows AS row MERGE (b:BlobRef {hash: row.hash}) WITH b, row \
             MATCH (n:Obj {_id: row.id}) MERGE (b)-[:USED_BY]->(n)"
        )
        .param("rows", PropertyValue::MapArray(add));
        c.write(q).await?;
    }
    if !drop.is_empty() {
        let q = query!("UNWIND $rows AS row MATCH (b:BlobRef {hash: row.hash})-[r:USED_BY]->(n:Obj {_id: row.id}) DELETE r")
            .param("rows", PropertyValue::MapArray(drop));
        c.write(q).await?;
    }
    Ok(())
}

/// The dropped files that no record uses now. Only reads, so it is safe
/// while the files' locks are held.
pub async fn unused(c: &mut WriteCtx) -> Result<Vec<Hash>, WriteError> {
    let dropped: Vec<Hash> = c.removed_blobs.iter().cloned().collect();
    if dropped.is_empty() {
        return Ok(Vec::new());
    }
    let q = query!(
        "UNWIND $hs AS h OPTIONAL MATCH (b:BlobRef {hash: h})-[:USED_BY]->(n:Obj) WITH h, count(n) AS uses \
         WHERE uses = 0 RETURN h AS hash"
    )
    .param("hs", PropertyValue::StringArray(dropped));
    Ok(c.read(q).await?.rows.iter().filter_map(|r| str_col(r, "hash")).collect())
}

fn row(id: &ObjId, h: &str) -> BTreeMap<String, PropertyValue> {
    BTreeMap::from([
        ("id".to_string(), PropertyValue::String(id.to_string())),
        ("hash".to_string(), PropertyValue::String(h.to_string())),
    ])
}

/// Deletes files that no record uses, after the transaction that dropped
/// them committed. A failure only leaves a file for the sweep.
pub async fn delete_unused(hashes: &[Hash]) {
    let store = blobs::store();
    for h in hashes {
        if let Err(e) = store.delete(h).await {
            eprintln!("couldn't delete the unused file {h}: {e}");
        }
    }
}