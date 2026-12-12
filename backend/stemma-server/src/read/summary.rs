/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! One-line labels for records (3a, 4b): what a list or a collapsed field
//! shows.
//!
//! A plugin may declare `[[summaries]]` for its entities: the host reads
//! each record with the declared selection and passes them all to
//! `summarize-many` of the newest release serving the record's scheme.
//! Where a plugin gives no summary, or can't summarize one record, the
//! label is the record's first identifier, or else its `_id`.
//!
//! Summaries may show other records' summaries; past three levels the
//! identifier is used, so records that point at each other can't loop.

use super::render::{self, identifiers};
use super::ReadCtx;
use crate::plugins::registry;
use crate::plugins::runtime::{calls, Access};
use crate::write::nodes::NodeRec;
use crate::write::{BoxFuture, ObjId, WriteError};
use std::collections::{BTreeMap, HashMap};

const MAX_NESTING: usize = 3;

/// A record's label without plugins: its first identifier, or its `_id`.
pub fn fallback(n: &NodeRec, identifiers: &[String]) -> String {
    identifiers.first().cloned().unwrap_or_else(|| n.id.to_string())
}

/// Each record's label.
pub fn summaries<'a>(rc: &'a mut ReadCtx, nodes: &'a [&'a NodeRec]) -> BoxFuture<'a, Result<HashMap<ObjId, String>, WriteError>> {
    Box::pin(async move {
        let idents = identifiers(rc, nodes).await?;
        let mut out: HashMap<ObjId, String> = nodes
            .iter()
            .map(|n| (n.id, fallback(n, idents.get(&n.id).map(Vec::as_slice).unwrap_or_default())))
            .collect();
        if rc.summary_depth >= MAX_NESTING {
            return Ok(out);
        }
        let mut groups: BTreeMap<(String, i64, String), Vec<&NodeRec>> = BTreeMap::new();
        for n in nodes.iter().filter(|n| n.ty.is_none()) {
            groups.entry((n.plugin.to_string(), n.scheme, n.entity.clone())).or_default().push(n);
        }
        for ((_, scheme, entity), members) in groups {
            let plugin = members[0].plugin.clone();
            let Some(release) = registry::serving(&plugin, scheme).filter(|r| r.has_wasm) else { continue };
            let Some(decl) = release.manifest.summaries.iter().find(|s| s.entity == entity).cloned() else { continue };
            let owned: Vec<NodeRec> = members.iter().map(|n| (*n).clone()).collect();
            rc.summary_depth += 1;
            let rendered = render::render(rc, &owned, &decl.select).await;
            rc.summary_depth -= 1;
            let objs: Vec<String> = rendered?.iter().map(|v| v.to_string()).collect();
            let locale = rc.shown.locale().to_string();
            let labels = calls::summarize(&release, &rc.session, Access::Read(rc.source()), &entity, objs, &locale).await?;
            for (n, label) in owned.iter().zip(labels) {
                if let Ok(l) = label.map(|l| l.trim().to_string()).and_then(|l| if l.is_empty() { Err(String::new()) } else { Ok(l) }) {
                    out.insert(n.id, l);
                }
            }
        }
        Ok(out)
    })
}
