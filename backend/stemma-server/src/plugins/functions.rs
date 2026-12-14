/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Plugin functions (4h): things a person can ask a plugin to do with
//! records, such as "Merge people".
//!
//! A `query` function only reads. A `command` function writes, in one
//! transaction, as the plugin (origin `function`), with its own
//! capabilities (D30: intersected with the user's, who may do anything
//! until sign-in exists). Arguments that are records are given by `_id`;
//! the host checks each exists and is of the declared kind before the
//! plugin runs.

use super::manifest::{FunctionDecl, FunctionKind};
use super::registry::{self, Release};
use super::runtime::CallState as Caller;
use super::runtime::{calls, Access, Session};
use crate::read::{render, ReadCtx};
use crate::schema::PluginId;
use crate::write::{Acting, Origin, Principal, WriteError};
use serde_json::{json, Map, Value as Json};
use std::sync::Arc;

fn invalid(m: impl Into<String>) -> WriteError {
    WriteError::Invalid(m.into())
}

/// What `GET /functions` shows of one function.
pub fn describe(r: &Release, f: &FunctionDecl) -> Json {
    json!({
        "plugin": r.id,
        "alias": r.manifest.alias,
        "name": f.name,
        "kind": match f.kind { FunctionKind::Query => "query", FunctionKind::Command => "command", FunctionKind::Import => "import" },
        "params": f.params.iter().map(|p| json!({ "name": p.name, "type": qualified(r, &p.ty) })).collect::<Vec<_>>(),
        "returns": f.returns.as_ref().map(|t| qualified(r, t)),
        "display": f.display.clone().unwrap_or_else(|| f.name.clone()),
        "description": f.description,
    })
}

/// A type named in a manifest, written with the plugin ID in full.
fn qualified(r: &Release, ty: &str) -> String {
    if let Some(inner) = ty.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
        return format!("[{}]", qualified(r, inner.trim()));
    }
    if ty == "json" || ty.starts_with("host::") {
        return ty.to_string();
    }
    match r.manifest.qualify(ty) {
        Ok((p, e)) => format!("{p}::{e}"),
        Err(_) => ty.to_string(),
    }
}

/// Every function of a plugin that is on, or only those that take a record
/// of `entity` (written `<plugin id>::<Entity>`).
pub fn list(entity: Option<&str>) -> Vec<Json> {
    let mut out = Vec::new();
    for r in registry::heads().into_iter().filter(|r| r.state == registry::ReleaseState::Active) {
        for f in &r.manifest.functions {
            let takes = entity.is_none_or(|e| f.params.iter().any(|p| qualified(&r, &p.ty) == e || alias_form(&r, &p.ty) == e));
            if takes {
                out.push(describe(&r, f));
            }
        }
    }
    out
}

fn alias_form(r: &Release, ty: &str) -> String {
    match ty.split_once("::") {
        Some(_) => ty.to_string(),
        None => format!("{}::{ty}", r.manifest.alias),
    }
}

/// The function `name` of the plugin `plugin`, if it is on.
pub fn find(plugin: &PluginId, name: &str) -> Result<(Arc<Release>, FunctionDecl), WriteError> {
    let release = registry::active(plugin).ok_or_else(|| match registry::head(plugin) {
        Some(_) => WriteError::Forbidden(format!("The plugin \"{}\" is turned off.", crate::write::plugin_name(plugin))),
        None => WriteError::NotFound(format!("There is no plugin '{plugin}'.")),
    })?;
    let decl = release
        .manifest
        .functions
        .iter()
        .find(|f| f.name == name)
        .cloned()
        .ok_or_else(|| WriteError::NotFound(format!("The plugin \"{}\" has no function called '{name}'.", release.name())))?;
    Ok((release, decl))
}

/// Checks the arguments against the declaration: every parameter given,
/// nothing else, and each record argument naming a record of its kind.
/// Record arguments are passed on as bare `_id`s.
pub async fn check_args(rc: &mut ReadCtx, release: &Release, decl: &FunctionDecl, args: &Json) -> Result<Json, WriteError> {
    let empty = Map::new();
    let given = match args {
        Json::Object(o) => o,
        Json::Null => &empty,
        _ => return Err(invalid("The arguments should be a set of named values.")),
    };
    for k in given.keys() {
        if !decl.params.iter().any(|p| &p.name == k) {
            return Err(invalid(format!("'{}' has no parameter called '{k}'.", decl.name)));
        }
    }
    let mut out = Map::new();
    for p in &decl.params {
        let v = given.get(&p.name).cloned().unwrap_or(Json::Null);
        if p.ty == "json" || p.ty.starts_with("host::") {
            out.insert(p.name.clone(), v);
            continue;
        }
        if let Some(inner) = p.ty.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
            let Json::Array(given) = &v else {
                return Err(invalid(format!("'{}' needs a list of records.", p.name)));
            };
            let mut ids = Vec::new();
            for item in given {
                ids.push(Json::String(record_arg(rc, release, &p.name, inner.trim(), item).await?));
            }
            out.insert(p.name.clone(), Json::Array(ids));
            continue;
        }
        out.insert(p.name.clone(), Json::String(record_arg(rc, release, &p.name, &p.ty, &v).await?));
    }
    Ok(Json::Object(out))
}

/// One record argument, given as an `_id` or `{ "_id" }`, checked to be of
/// the kind `ty`.
async fn record_arg(rc: &mut ReadCtx, release: &Release, name: &str, ty: &str, v: &Json) -> Result<String, WriteError> {
    let id = match v {
        Json::String(s) => s.clone(),
        Json::Object(o) => o.get("_id").and_then(Json::as_str).unwrap_or_default().to_string(),
        _ => String::new(),
    };
    let parsed = uuid::Uuid::parse_str(&id).map_err(|_| invalid(format!("'{name}' needs the record number of a {ty}.")))?;
    let (plugin, entity) = release.manifest.qualify(ty).map_err(|e| invalid(format!("{e:#}")))?;
    let rec = render::fetch(rc, parsed).await.map_err(|_| invalid(format!("There is no record {parsed} for '{name}'.")))?;
    if rec.plugin.as_str() != plugin || rec.entity != entity {
        return Err(invalid(format!("'{name}' needs a {entity}, and {parsed} is a {}.", rec.entity)));
    }
    Ok(id)
}

fn parse_out(release: &Release, text: &str) -> Result<Json, WriteError> {
    if text.trim().is_empty() {
        return Ok(Json::Null);
    }
    serde_json::from_str(text).map_err(|_| WriteError::PluginFailed { plugin: release.name().to_string(), message: "it answered with something that isn't JSON".into() })
}

/// Runs a query function, reading through `rc`.
pub async fn run_query(rc: &mut ReadCtx, release: &Arc<Release>, decl: &FunctionDecl, args: &Json) -> Result<Json, WriteError> {
    let args = check_args(rc, release, decl, args).await?;
    let principal = Principal { user: rc.principal.user.clone(), acting_plugin: Some(release.id.clone()) };
    let acting = Acting::of(release, Origin::Function);
    let out = calls::call_function(release, &rc.session, Access::Read(rc.source()), false, acting, principal, &decl.name, args.to_string()).await?;
    parse_out(release, &out)
}

/// Runs a command function in the write transaction `ctx`.
pub async fn run_command(ctx: &crate::write::Ctx, release: &Arc<Release>, decl: &FunctionDecl, args: &Json, chain: Vec<PluginId>) -> Result<Json, WriteError> {
    let (session, user) = {
        let c = ctx.lock().await;
        (c.session.clone(), c.principal.user.clone())
    };
    let mut rc = ReadCtx::over(crate::read::Source::Write(ctx.clone()), Principal::local(), crate::read::Shown::raw(), session.clone());
    let args = check_args(&mut rc, release, decl, args).await?;
    let principal = Principal { user, acting_plugin: Some(release.id.clone()) };
    let mut acting = Acting::of(release, Origin::Function);
    acting.chain = chain;
    let out = calls::call_function(release, &session, Access::Write(ctx.clone()), true, acting, principal, &decl.name, args.to_string()).await?;
    parse_out(release, &out)
}

/// The host import `call` (4d): one plugin calling another's function,
/// which needs the caller's `call` capability. The callee runs with its own
/// capabilities, and its writes are recorded as its own.
pub async fn call_from_plugin(caller: &Caller, function: &str, args: Json) -> Result<Json, WriteError> {
    let (plugin, name) = caller.release.manifest.qualify(function).map_err(|e| invalid(format!("{e:#}")))?;
    let plugin = PluginId::new(plugin);
    if !caller.acting.caps.iter().all(|c| c.can_call(&plugin, &name)) {
        return Err(WriteError::Forbidden(format!(
            "The plugin \"{}\" isn't allowed to use '{function}' (it needs `capabilities.call`).",
            caller.release.name()
        )));
    }
    let (callee, decl) = find(&plugin, &name)?;
    let session: Arc<Session> = caller.session.clone();
    let mut rc = caller.reader()?;
    let args = check_args(&mut rc, &callee, &decl, &args).await?;
    let principal = Principal { user: caller.principal.user.clone(), acting_plugin: Some(callee.id.clone()) };
    let writes = match decl.kind {
        FunctionKind::Query => false,
        FunctionKind::Command if caller.writes() => true,
        FunctionKind::Command => {
            return Err(WriteError::Forbidden(format!("'{function}' changes records, so it can't be used from here.")));
        }
        FunctionKind::Import => return Err(WriteError::Forbidden(format!("'{function}' is an import, which runs on its own."))),
    };
    let mut acting = Acting::of(&callee, if writes { Origin::Function } else { caller.acting.origin });
    acting.chain = caller.acting.chain.clone();
    let access = if writes { caller.access.clone() } else { Access::Read(rc.source()) };
    let out = calls::call_function(&callee, &session, access, writes, acting, principal, &decl.name, args.to_string()).await?;
    parse_out(&callee, &out)
}
