/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Removing a plugin's records (4b, D7): a thousand top-level records per
//! transaction. References between the plugin's own records don't block,
//! since they all go; anything else that would is reported.

use super::Job;
use crate::schema::PluginId;
use crate::write::{self, Ctx, Principal, TxnSpec, WriteError, WriteOp};
use neo4rs::Graph;
use query_builder::neo4rs::execute;
use query_builder::query;
use uuid::Uuid;

const PER_TXN: i64 = 1000;

pub async fn start(graph: &Graph, id: &PluginId) -> Result<Uuid, WriteError> {
    let job = Job {
        id: Uuid::now_v7(),
        kind: "uninstall".into(),
        plugin: id.to_string(),
        state: "running".into(),
        user: Principal::local().user,
        ..Default::default()
    };
    super::save(graph, &job).await?;
    spawn(graph.clone(), job.id);
    Ok(job.id)
}

pub fn spawn(graph: Graph, id: Uuid) {
    tokio::spawn(async move {
        if !super::claim(id) {
            return;
        }
        if let Err(e) = run(&graph, id).await {
            eprintln!("removing a plugin's records stopped: {e}");
        }
        super::release(id);
    });
}

async fn run(graph: &Graph, id: Uuid) -> Result<(), WriteError> {
    let Some(mut job) = super::get(graph, id).await? else { return Ok(()) };
    let plugin = PluginId::new(job.plugin.clone());
    loop {
        let q = query!("MATCH (n:Obj {_plugin: $p, _root: true}) RETURN n._id AS id ORDER BY n._id LIMIT $n")
            .param("p", plugin.as_str())
            .param("n", PER_TXN);
        let ids: Vec<Uuid> = execute(graph, &q)
            .await
            .map_err(|e| WriteError::Database(anyhow::anyhow!("{e}")))?
            .rows
            .iter()
            .filter_map(|r| write::nodes::id_col(r, "id"))
            .collect();
        if ids.is_empty() {
            crate::plugins::lifecycle::finish_uninstall(graph, &plugin).await?;
            job.state = "done".into();
            super::save(graph, &job).await?;
            return Ok(());
        }
        let r = write::transact(graph, TxnSpec::user(Principal::local()), |ctx: &Ctx| {
            let (ids, plugin) = (ids.clone(), plugin.clone());
            Box::pin(async move {
                ctx.lock().await.purging = Some(plugin);
                for id in ids {
                    write::apply(ctx, WriteOp::Delete { id, expect_rev: None }).await?;
                }
                Ok(())
            })
        })
        .await;
        match r {
            Ok(()) => {
                job.done += ids.len() as i64;
                super::save(graph, &job).await?;
            }
            Err(e) => {
                job.state = "failed".into();
                if let WriteError::Blocked { blockers } = &e {
                    job.failures = blockers.iter().map(|b| serde_json::to_value(b).unwrap_or_default()).collect();
                }
                job.error = Some(e.to_string());
                super::save(graph, &job).await?;
                return Err(e);
            }
        }
    }
}
