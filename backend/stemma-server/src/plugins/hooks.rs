/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Running hooks (4g).
//!
//! * **Before** hooks see a create, patch or delete before it is made, with
//!   read-only imports. One may return a replacement create payload or
//!   field patch; the replaced op must then stay within the hook plugin's
//!   capabilities as well as the original caller's. Returning an error
//!   stops the op.
//! * **After** hooks see the op's events once it is made, in the same
//!   transaction, with every import. `batch = true` gets all of an op's
//!   matching events in one call; otherwise each comes on its own.
//!
//! Hooks run in dependency order, then by plugin ID. A write made by a hook
//! carries the hook's plugin in its chain, and a plugin's hooks never see
//! writes whose chain already holds it, so two plugins hooking each other
//! each run once per change. Chains longer than 4 are an error.

use super::caps::Caps;
use super::manifest::{HookDecl, HookOp, Phase};
use super::registry::{self, Release};
use super::runtime::{calls, call_context, wit, Access, MAX_HOOK_DEPTH};
use crate::schema::{self, PluginId};
use crate::write::events::{Event, EventOp};
use crate::write::{nodes, Acting, Ctx, Origin, Principal, WriteError, WriteOp};
use std::sync::Arc;

fn wit_origin(o: Origin) -> wit::Origin {
    match o {
        Origin::User => wit::Origin::User,
        Origin::Function => wit::Origin::Function,
        Origin::Hook => wit::Origin::Hook,
        Origin::Import => wit::Origin::Import,
        Origin::Migration => wit::Origin::Migration,
    }
}

fn wit_id(id: uuid::Uuid) -> wit::ObjId {
    wit::ObjId { id: id.to_string() }
}

pub fn to_wit(e: &Event) -> wit::WriteEvent {
    wit::WriteEvent {
        op: match e.op {
            EventOp::Create => wit::Op::Create,
            EventOp::Patch => wit::Op::Patch,
            EventOp::Delete => wit::Op::Delete,
        },
        origin: wit_origin(e.origin),
        principal: wit::Principal { user: e.principal.user.clone(), acting_plugin: e.principal.acting_plugin.as_ref().map(|p| p.to_string()) },
        ctx: call_context(),
        target: wit_id(e.target),
        plugin: e.plugin.to_string(),
        entity: e.entity.clone(),
        scheme: e.scheme,
        root: wit_id(e.root),
        path: e.path.iter().map(|p| wit_id(*p)).collect(),
        owner_field: e.owner_field.clone(),
        field: e.field.clone(),
        old: e.old.as_ref().map(|v| v.to_string()),
        new: e.new.as_ref().map(|v| v.to_string()),
    }
}

fn hook_op(op: EventOp) -> HookOp {
    match op {
        EventOp::Create => HookOp::Create,
        EventOp::Patch => HookOp::Patch,
        EventOp::Delete => HookOp::Delete,
    }
}

/// Whether `hook` (of `release`) wants `e`.
fn wants(release: &Release, hook: &HookDecl, e: &Event) -> bool {
    let Ok((plugin, entity)) = release.manifest.qualify(&hook.entity) else { return false };
    plugin == e.plugin.as_str()
        && (entity == "*" || entity == e.entity)
        && hook.ops.contains(&hook_op(e.op))
        && hook.wants_origin(e.origin)
        && (hook.fields.is_empty() || e.op != EventOp::Patch || e.field.as_ref().is_some_and(|f| hook.fields.contains(f)))
        && !e.chain.contains(&release.id)
}

fn hooks_in(phase: Phase) -> Vec<(Arc<Release>, HookDecl)> {
    registry::in_dependency_order()
        .into_iter()
        .flat_map(|r| {
            let hs: Vec<HookDecl> = r.manifest.hooks.iter().filter(|h| h.phase == phase).cloned().collect();
            hs.into_iter().map(move |h| (r.clone(), h))
        })
        .collect()
}

fn too_deep(chain: &[PluginId]) -> WriteError {
    let names: Vec<String> = chain.iter().map(crate::write::plugin_name).collect();
    WriteError::PluginFailed {
        plugin: names.last().cloned().unwrap_or_default(),
        message: format!("plugins' follow-up changes set each other off more than {MAX_HOOK_DEPTH} times ({})", names.join(", ")),
    }
}

/// Runs the before-hooks for `op`. Returns the op to run, maybe replaced,
/// and the capabilities a replacement must also stay within.
pub async fn before(ctx: &Ctx, acting: Option<&Acting>, op: WriteOp) -> Result<(WriteOp, Vec<Arc<Caps>>), WriteError> {
    if !registry::any_hooks(Phase::Before) || !matches!(op, WriteOp::Create { .. } | WriteOp::Patch { .. } | WriteOp::Delete { .. }) {
        return Ok((op, Vec::new()));
    }
    let hooks = hooks_in(Phase::Before);
    let (session, origin, principal, chain) = {
        let c = ctx.lock().await;
        let origin = acting.map(|a| a.origin).unwrap_or(c.origin);
        let chain = acting.map(|a| a.chain.clone()).unwrap_or_else(|| c.hook_chain.clone());
        let principal = Principal { user: c.principal.user.clone(), acting_plugin: acting.map(|a| a.plugin.clone()).or_else(|| c.principal.acting_plugin.clone()) };
        (c.session.clone(), origin, principal, chain)
    };
    let mut evt = match &op {
        WriteOp::Create { plugin, entity, payload } => {
            let Ok(scheme) = schema::current_version(plugin) else { return Ok((op, Vec::new())) };
            let id = uuid::Uuid::now_v7();
            ctx.lock().await.next_root_id = Some(id);
            let mut e = Event::new(EventOp::Create, origin, principal.clone(), chain.clone(), id, plugin.clone(), entity.clone(), scheme);
            e.new = Some(payload.clone());
            e
        }
        WriteOp::Patch { id, .. } | WriteOp::Delete { id, .. } => {
            let (rec, owners) = {
                let mut c = ctx.lock().await;
                let rec = nodes::read(&mut c, *id).await?;
                let owners = nodes::path_to_root(&mut c, *id).await?.owners;
                (rec, owners)
            };
            let kind = if matches!(op, WriteOp::Patch { .. }) { EventOp::Patch } else { EventOp::Delete };
            let mut e = Event::new(kind, origin, principal.clone(), chain.clone(), rec.id, rec.plugin.clone(), rec.entity.clone(), rec.scheme);
            e.root = owners.first().map(|(r, _)| *r).unwrap_or(rec.id);
            e.path = owners.iter().map(|(o, _)| *o).collect();
            e.owner_field = owners.last().map(|(_, f)| f.clone());
            if let WriteOp::Patch { field, patch, .. } = &op {
                e.field = Some(field.clone());
                e.new = Some(serde_json::to_value(patch).unwrap_or_default());
            }
            e
        }
        _ => return Ok((op, Vec::new())),
    };
    let mut op = op;
    let mut extra = Vec::new();
    for (release, hook) in hooks {
        if !wants(&release, &hook, &evt) {
            continue;
        }
        if evt.chain.len() + 1 > MAX_HOOK_DEPTH {
            return Err(too_deep(&evt.chain));
        }
        let replaced = calls::on_before(&release, &session, Access::Write(ctx.clone()), principal.clone(), to_wit(&evt)).await?;
        let Some(text) = replaced else { continue };
        let bad = || WriteError::Refused { plugin: release.name().to_string(), message: "its replacement for the change isn't valid".into() };
        match &mut op {
            WriteOp::Create { payload, .. } => {
                *payload = serde_json::from_str(&text).map_err(|_| bad())?;
                evt.new = Some(payload.clone());
            }
            WriteOp::Patch { patch, .. } => {
                *patch = serde_json::from_str(&text).map_err(|_| bad())?;
                evt.new = Some(serde_json::to_value(&*patch).unwrap_or_default());
            }
            _ => continue,
        }
        extra.push(release.caps.clone());
    }
    Ok((op, extra))
}

/// Runs the after-hooks for one op's events.
pub async fn after(ctx: &Ctx, events: Vec<Event>) -> Result<(), WriteError> {
    if events.is_empty() {
        return Ok(());
    }
    let hooks = hooks_in(Phase::After);
    if hooks.is_empty() {
        return Ok(());
    }
    let session = ctx.lock().await.session.clone();
    for (release, hook) in hooks {
        let matching: Vec<&Event> = events.iter().filter(|e| wants(&release, &hook, e)).collect();
        let Some(first) = matching.first() else { continue };
        let mut chain = first.chain.clone();
        chain.push(release.id.clone());
        if chain.len() > MAX_HOOK_DEPTH {
            return Err(too_deep(&chain));
        }
        let acting = Acting { plugin: release.id.clone(), caps: vec![release.caps.clone()], origin: Origin::Hook, chain };
        let principal = Principal { user: first.principal.user.clone(), acting_plugin: Some(release.id.clone()) };
        if hook.batch {
            let all = matching.iter().map(|e| to_wit(e)).collect();
            calls::on_after(&release, &session, Access::Write(ctx.clone()), acting, principal, all, true).await?;
        } else {
            for e in matching {
                calls::on_after(&release, &session, Access::Write(ctx.clone()), acting.clone(), principal.clone(), vec![to_wit(e)], false).await?;
            }
        }
    }
    Ok(())
}
