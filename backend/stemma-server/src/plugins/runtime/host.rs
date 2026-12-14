/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The host imports (4d), with the checks of 4e and 4f.
//!
//! Every import first checks the call may use it at all (D47); one that
//! isn't allowed stops the plugin. Then each entity the import touches is
//! checked against the plugin's capabilities; a refusal comes back as an
//! error the plugin can handle. Writes go through the write path in the
//! caller's transaction, as the plugin (`acting_plugin`), so they are
//! checked again there, entity by entity, and their hooks run.

use super::{wit, Access, CallState, Imports, NotAllowed, State};
use crate::read::render::{self, fetch};
use crate::read::{history, search, ReadCtx, Shown};
use crate::schema::{self, PluginId, Selection};
use crate::write::{self, nodes, FieldPatch, ObjId, WriteError, WriteOp};
use serde_json::Value as Json;
use uuid::Uuid;

use super::bindings::stemma::plugin::host as bindings_host;

type Answer<T> = wasmtime::Result<Result<T, wit::Error>>;

impl wit::Host for State {}

fn invalid(m: impl Into<String>) -> WriteError {
    WriteError::Invalid(m.into())
}

fn parse_id(id: &wit::ObjId) -> Result<ObjId, WriteError> {
    Uuid::parse_str(&id.id).map_err(|_| invalid(format!("\"{}\" isn't a record number.", id.id)))
}

fn parse_json<T: serde::de::DeserializeOwned + Default>(what: &str, text: &str) -> Result<T, WriteError> {
    if text.trim().is_empty() {
        return Ok(T::default());
    }
    serde_json::from_str(text).map_err(|e| invalid(format!("The {what} isn't valid: {e}")))
}

fn to_text(v: &impl serde::Serialize) -> Result<String, WriteError> {
    serde_json::to_string(v).map_err(|e| WriteError::Database(anyhow::anyhow!("{e}")))
}

impl State {
    /// The running call, if it may use `name` (which needs `need`).
    fn allow(&self, name: &str, need: Imports) -> wasmtime::Result<CallState> {
        let call = self
            .call
            .clone()
            .ok_or_else(|| wasmtime::Error::new(NotAllowed(format!("it used `{name}` outside a call"))))?;
        if call.imports < need {
            return Err(wasmtime::Error::new(NotAllowed(format!(
                "it tried to use `{name}` while {}, which isn't allowed",
                call.what
            ))));
        }
        Ok(call)
    }

    fn answer<T>(&self, call: &CallState, r: Result<T, WriteError>) -> Result<T, wit::Error> {
        r.map_err(|e| {
            call.session.note_error(&e);
            wit::Error { message: e.to_string() }
        })
    }
}

impl CallState {
    /// Whether this call may write.
    pub fn writes(&self) -> bool {
        self.imports == Imports::Write && matches!(self.access, Access::Write(_))
    }

    pub(crate) fn reader(&self) -> Result<ReadCtx, WriteError> {
        let src = self.access.source().ok_or_else(|| invalid("There is nothing to read from here."))?;
        Ok(ReadCtx::over(src, self.principal.clone(), Shown::raw(), self.session.clone()))
    }

    fn ctx(&self) -> Result<write::Ctx, WriteError> {
        match &self.access {
            Access::Write(c) => Ok(c.clone()),
            _ => Err(WriteError::Forbidden("Records can't be changed here.".into())),
        }
    }

    /// The plugin and entity a name in this plugin's terms stands for.
    fn entity(&self, name: &str) -> Result<(PluginId, String), WriteError> {
        let (p, e) = self.release.manifest.qualify(name).map_err(|e| invalid(format!("{e:#}")))?;
        Ok((PluginId::new(p), e))
    }

    fn can_read(&self, plugin: &PluginId, entity: &str) -> Result<(), WriteError> {
        if self.acting.can_read(plugin, entity) {
            Ok(())
        } else {
            Err(WriteError::Forbidden(format!("The plugin \"{}\" isn't allowed to read {entity} records.", self.release.name())))
        }
    }

    fn can_write(&self, plugin: &PluginId, entity: &str) -> Result<(), WriteError> {
        if self.acting.can_write(plugin, entity) {
            Ok(())
        } else {
            Err(WriteError::Forbidden(format!("The plugin \"{}\" isn't allowed to change {entity} records.", self.release.name())))
        }
    }

    /// Every entity reading `selection` from `node` touches, checked.
    fn check_selection(&self, node: &nodes::NodeRec, selection: &Selection) -> Result<(), WriteError> {
        if node.ty.is_none() {
            self.can_read(&node.plugin, &node.entity)?;
        }
        for (p, e) in schema::selection_entities(&node.plugin, &node.entity, node.ty.as_deref(), node.scheme, selection)? {
            self.can_read(&p, &e)?;
        }
        Ok(())
    }

    async fn read_one(&self, rc: &mut ReadCtx, id: ObjId, selection: &Selection) -> Result<String, WriteError> {
        let node = fetch(rc, id).await?;
        self.check_selection(&node, selection)?;
        let mut out = render::render(rc, std::slice::from_ref(&node), selection).await?;
        to_text(&out.pop().unwrap_or(Json::Null))
    }

    async fn query(&self, id: wit::ObjId, selection: String) -> Result<String, WriteError> {
        let id = parse_id(&id)?;
        let selection: Selection = parse_json("selection", &selection)?;
        let mut rc = self.reader()?;
        self.read_one(&mut rc, id, &selection).await
    }

    async fn lookup(&self, entity: String, identifier: String, selection: String) -> Result<String, WriteError> {
        let (plugin, entity) = self.entity(&entity)?;
        let selection: Selection = parse_json("selection", &selection)?;
        let mut rc = self.reader()?;
        let id = history::find_by_identifier(&mut rc, &plugin, &entity, &identifier)
            .await?
            .ok_or_else(|| WriteError::NotFound(format!("No {entity} has the identifier \"{identifier}\".")))?;
        self.read_one(&mut rc, id, &selection).await
    }

    async fn search(&self, entity: String, request: String) -> Result<String, WriteError> {
        let (plugin, entity) = self.entity(&entity)?;
        let req: search::Request = parse_json("search", &request)?;
        self.can_read(&plugin, &entity)?;
        let scheme = schema::current_version(&plugin).map_err(|e| WriteError::NotFound(format!("{e:#}")))?;
        for (p, e) in schema::selection_entities(&plugin, &entity, None, scheme, &req.select)? {
            self.can_read(&p, &e)?;
        }
        let mut rc = self.reader()?;
        to_text(&search::search(&mut rc, &plugin, &entity, &req).await?)
    }

    async fn referrers(&self, id: wit::ObjId) -> Result<String, WriteError> {
        let id = parse_id(&id)?;
        let mut rc = self.reader()?;
        let node = fetch(&mut rc, id).await?;
        self.can_read(&node.plugin, &node.entity)?;
        let found = history::referrers(&mut rc, id).await?;
        let shown: Vec<Json> = found
            .into_iter()
            .map(|r| {
                if self.acting.can_read(&PluginId::new(r.plugin.clone()), &r.entity) {
                    serde_json::to_value(&r).unwrap_or(Json::Null)
                } else {
                    serde_json::json!({ "hidden": true })
                }
            })
            .collect();
        to_text(&shown)
    }

    async fn history(&self, id: wit::ObjId) -> Result<String, WriteError> {
        let id = parse_id(&id)?;
        let mut rc = self.reader()?;
        let node = fetch(&mut rc, id).await?;
        self.can_read(&node.plugin, &node.entity)?;
        to_text(&history::changes(&mut rc, id, 500, None).await?)
    }

    async fn lock(&self, id: wit::ObjId) -> Result<i64, WriteError> {
        let id = parse_id(&id)?;
        let ctx = self.ctx()?;
        let mut c = ctx.lock().await;
        let rec = nodes::read(&mut c, id).await?;
        self.can_write(&rec.plugin, &rec.entity)?;
        Ok(nodes::lock_read(&mut c, id).await?.rev)
    }

    async fn apply(&self, op: WriteOp) -> Result<ObjId, WriteError> {
        let ctx = self.ctx()?;
        write::apply_as(&ctx, Some(self.acting.clone()), op).await.map(|r| r.id)
    }

    fn own(&self, rec: &nodes::NodeRec) -> Result<(), WriteError> {
        if rec.plugin == self.release.id {
            Ok(())
        } else {
            Err(WriteError::Forbidden(format!("The plugin \"{}\" can only rearrange its own records.", self.release.name())))
        }
    }

    async fn read_rec(&self, id: ObjId) -> Result<nodes::NodeRec, WriteError> {
        let ctx = self.ctx()?;
        let mut c = ctx.lock().await;
        nodes::read(&mut c, id).await
    }

    async fn create(&self, entity: String, payload: String) -> Result<wit::ObjId, WriteError> {
        let (plugin, entity) = self.entity(&entity)?;
        let payload: Json = parse_json("record", &payload)?;
        let id = self.apply(WriteOp::Create { plugin, entity, payload }).await?;
        Ok(wit::ObjId { id: id.to_string() })
    }

    async fn patch(&self, id: wit::ObjId, field: String, expect_rev: Option<i64>, patch: String) -> Result<(), WriteError> {
        let id = parse_id(&id)?;
        let patch: FieldPatch = parse_json("change", &patch)?;
        self.apply(WriteOp::Patch { id, field, expect_rev, patch }).await.map(|_| ())
    }

    async fn delete(&self, id: wit::ObjId, expect_rev: Option<i64>) -> Result<(), WriteError> {
        let id = parse_id(&id)?;
        self.apply(WriteOp::Delete { id, expect_rev }).await.map(|_| ())
    }

    async fn relink(&self, from: wit::ObjId, to: wit::ObjId) -> Result<(), WriteError> {
        let (from, to) = (parse_id(&from)?, parse_id(&to)?);
        if !self.acting.relink() {
            return Err(WriteError::Forbidden(format!(
                "The plugin \"{}\" isn't allowed to relink records (it needs `capabilities.relink`).",
                self.release.name()
            )));
        }
        for id in [from, to] {
            self.own(&self.read_rec(id).await?)?;
        }
        self.apply(WriteOp::Relink { from, to }).await.map(|_| ())
    }

    async fn move_(&self, child: wit::ObjId, new_owner: wit::ObjId, field: String) -> Result<(), WriteError> {
        let (child, new_owner) = (parse_id(&child)?, parse_id(&new_owner)?);
        for id in [child, new_owner] {
            self.own(&self.read_rec(id).await?)?;
        }
        self.apply(WriteOp::Move { child, new_owner, field }).await.map(|_| ())
    }

    async fn choices(&self, type_name: String) -> Result<String, WriteError> {
        let (plugin, name) = self.release.manifest.qualify(&type_name).map_err(|e| invalid(format!("{e:#}")))?;
        to_text(&crate::lists::show(&crate::schema::PluginId::new(plugin), &name)?)
    }

    fn may_use_files(&self) -> Result<(), WriteError> {
        if self.acting.files() {
            Ok(())
        } else {
            Err(WriteError::Forbidden(format!("The plugin \"{}\" isn't allowed to use files (it needs `capabilities.files`).", self.release.name())))
        }
    }

    async fn read_file(&self, hash: String, offset: u64, length: u32) -> Result<Vec<u8>, WriteError> {
        self.may_use_files()?;
        super::files::read(&hash, offset, length).await
    }

    fn begin_file(&self) -> Result<u32, WriteError> {
        self.may_use_files()?;
        let h = super::files::begin()?;
        self.session.opened(h);
        Ok(h)
    }

    fn write_file(&self, handle: u32, data: Vec<u8>) -> Result<(), WriteError> {
        self.may_use_files()?;
        super::files::write(handle, &data)
    }

    async fn finish_file(&self, handle: u32) -> Result<String, WriteError> {
        self.may_use_files()?;
        let hash = super::files::finish(handle).await?;
        self.session.closed(handle);
        Ok(hash)
    }

    async fn call(&self, function: String, args: String) -> Result<String, WriteError> {
        let args: Json = parse_json("arguments", &args)?;
        let out = crate::plugins::functions::call_from_plugin(self, &function, args).await?;
        to_text(&out)
    }
}

impl bindings_host::Host for State {
    async fn get_context(&mut self) -> wasmtime::Result<wit::CallContext> {
        Ok(self.allow("get-context", Imports::Read)?.context)
    }

    async fn query(&mut self, id: wit::ObjId, selection: wit::Json) -> Answer<wit::Json> {
        let call = self.allow("query", Imports::Read)?;
        self.time_in();
        let r = call.query(id, selection).await;
        self.time_out();
        Ok(self.answer(&call, r))
    }

    async fn lookup(&mut self, entity: String, identifier: String, selection: wit::Json) -> Answer<wit::Json> {
        let call = self.allow("lookup", Imports::Read)?;
        self.time_in();
        let r = call.lookup(entity, identifier, selection).await;
        self.time_out();
        Ok(self.answer(&call, r))
    }

    async fn search(&mut self, entity: String, request: wit::Json) -> Answer<wit::Json> {
        let call = self.allow("search", Imports::Read)?;
        self.time_in();
        let r = call.search(entity, request).await;
        self.time_out();
        Ok(self.answer(&call, r))
    }

    async fn referrers(&mut self, id: wit::ObjId) -> Answer<wit::Json> {
        let call = self.allow("referrers", Imports::Read)?;
        self.time_in();
        let r = call.referrers(id).await;
        self.time_out();
        Ok(self.answer(&call, r))
    }

    async fn history(&mut self, id: wit::ObjId) -> Answer<wit::Json> {
        let call = self.allow("history", Imports::Read)?;
        self.time_in();
        let r = call.history(id).await;
        self.time_out();
        Ok(self.answer(&call, r))
    }

    async fn lock(&mut self, id: wit::ObjId) -> Answer<i64> {
        let call = self.allow("lock", Imports::Write)?;
        self.time_in();
        let r = call.lock(id).await;
        self.time_out();
        Ok(self.answer(&call, r))
    }

    async fn create(&mut self, entity: String, payload: wit::Json) -> Answer<wit::ObjId> {
        let call = self.allow("create", Imports::Write)?;
        self.time_in();
        let r = call.create(entity, payload).await;
        self.time_out();
        Ok(self.answer(&call, r))
    }

    async fn patch(&mut self, id: wit::ObjId, field: String, expect_rev: Option<i64>, patch: wit::Json) -> Answer<()> {
        let call = self.allow("patch", Imports::Write)?;
        self.time_in();
        let r = call.patch(id, field, expect_rev, patch).await;
        self.time_out();
        Ok(self.answer(&call, r))
    }

    async fn delete(&mut self, id: wit::ObjId, expect_rev: Option<i64>) -> Answer<()> {
        let call = self.allow("delete", Imports::Write)?;
        self.time_in();
        let r = call.delete(id, expect_rev).await;
        self.time_out();
        Ok(self.answer(&call, r))
    }

    async fn relink(&mut self, from: wit::ObjId, to: wit::ObjId) -> Answer<()> {
        let call = self.allow("relink", Imports::Write)?;
        self.time_in();
        let r = call.relink(from, to).await;
        self.time_out();
        Ok(self.answer(&call, r))
    }

    async fn move_(&mut self, child: wit::ObjId, new_owner: wit::ObjId, field: String) -> Answer<()> {
        let call = self.allow("move", Imports::Write)?;
        self.time_in();
        let r = call.move_(child, new_owner, field).await;
        self.time_out();
        Ok(self.answer(&call, r))
    }

    async fn call(&mut self, function: String, args: wit::Json) -> Answer<wit::Json> {
        let call = self.allow("call", Imports::Read)?;
        self.time_in();
        let r = call.call(function, args).await;
        self.time_out();
        Ok(self.answer(&call, r))
    }

    async fn choices(&mut self, type_name: String) -> Answer<wit::Json> {
        let call = self.allow("choices", Imports::Read)?;
        let r = call.choices(type_name).await;
        Ok(self.answer(&call, r))
    }

    async fn read_file(&mut self, hash: String, offset: u64, length: u32) -> Answer<Vec<u8>> {
        let call = self.allow("read-file", Imports::Read)?;
        self.time_in();
        let r = call.read_file(hash, offset, length).await;
        self.time_out();
        Ok(self.answer(&call, r))
    }

    async fn begin_file(&mut self) -> Answer<u32> {
        let call = self.allow("begin-file", Imports::Write)?;
        let r = call.begin_file();
        Ok(self.answer(&call, r))
    }

    async fn write_file(&mut self, handle: u32, data: Vec<u8>) -> Answer<()> {
        let call = self.allow("write-file", Imports::Write)?;
        self.time_in();
        let r = call.write_file(handle, data);
        self.time_out();
        Ok(self.answer(&call, r))
    }

    async fn finish_file(&mut self, handle: u32) -> Answer<String> {
        let call = self.allow("finish-file", Imports::Write)?;
        self.time_in();
        let r = call.finish_file(handle).await;
        self.time_out();
        Ok(self.answer(&call, r))
    }

    async fn log(&mut self, level: u8, msg: String) -> wasmtime::Result<()> {
        let call = self.allow("log", Imports::Read)?;
        let word = match level {
            0 => "error",
            1 => "warning",
            2 => "info",
            _ => "debug",
        };
        let msg: String = msg.chars().take(2000).collect();
        eprintln!("[plugin {}] {word}: {msg}", call.release.key());
        Ok(())
    }
}
