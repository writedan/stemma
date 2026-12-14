/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Writing Stemma plugins in Rust.
//!
//! A plugin is a `cdylib` crate built for `wasm32-wasip2`, packed into a
//! `.stemma` file with its `manifest.toml`, `schema.scheme` and
//! `views.json`. Implement [`Plugin`] for a type, overriding only what the
//! manifest declares, and export it:
//!
//! ```ignore
//! struct Mine;
//!
//! impl stemma_plugin_sdk::Plugin for Mine {
//!     fn summarize(entity: &str, obj: &Value, _locale: &str) -> Result<String> {
//!         Ok(obj["names"][0]["value"].as_str().unwrap_or(entity).to_string())
//!     }
//! }
//!
//! stemma_plugin_sdk::plugin!(Mine);
//! ```
//!
//! Records, selections and patches are JSON ([`Value`]), in the same shapes
//! as the HTTP API. The host functions are in [`host`]; which of them a
//! call may use depends on what it is doing (formatting may use none,
//! summarizing only reads, commands and after-hooks may write).

pub mod bindings {
    wit_bindgen::generate!({
        path: "wit/plugin.wit",
        world: "plugin",
        pub_export_macro: true,
        export_macro_name: "export_plugin",
        default_bindings_module: "stemma_plugin_sdk::bindings",
    });
}

use bindings::stemma::plugin::host as raw;
use bindings::stemma::plugin::types::ImportStep;
pub use bindings::stemma::plugin::types::{CallContext, InputHint, ObjId, Op, Origin, ParseError, Principal, WriteEvent};

/// What one import chunk did (D57).
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Carry on from this cursor.
    More(String),
    /// Finished, with a summary for the person, if there is one.
    Done(Option<Value>),
    /// Stop and ask the person; carry on from the cursor with their
    /// answers, which arrive as `input.answers`.
    Ask(String, Value),
}
pub use serde_json::{self, json, Value};

/// A plugin's error: a message for the person using Stemma.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub message: String,
}

impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into() }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::new(format!("bad JSON: {e}"))
    }
}

impl From<bindings::stemma::plugin::types::Error> for Error {
    fn from(e: bindings::stemma::plugin::types::Error) -> Self {
        Error::new(e.message)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// A write event (4g) with its values read as JSON.
#[derive(Debug, Clone)]
pub struct Event {
    pub op: Op,
    pub origin: Origin,
    pub user: String,
    pub acting_plugin: Option<String>,
    pub ctx: CallContext,
    pub target: String,
    pub plugin: String,
    pub entity: String,
    pub scheme: i64,
    pub root: String,
    pub path: Vec<String>,
    pub owner_field: Option<String>,
    pub field: Option<String>,
    pub old: Option<Value>,
    pub new: Option<Value>,
}

impl From<WriteEvent> for Event {
    fn from(e: WriteEvent) -> Self {
        let json = |s: Option<String>| s.and_then(|t| serde_json::from_str(&t).ok());
        Event {
            op: e.op,
            origin: e.origin,
            user: e.principal.user,
            acting_plugin: e.principal.acting_plugin,
            ctx: e.ctx,
            target: e.target.id,
            plugin: e.plugin,
            entity: e.entity,
            scheme: e.scheme,
            root: e.root.id,
            path: e.path.into_iter().map(|p| p.id).collect(),
            owner_field: e.owner_field,
            field: e.field,
            old: json(e.old),
            new: json(e.new),
        }
    }
}

fn not_provided(what: &str) -> Error {
    Error::new(format!("this plugin doesn't provide {what}"))
}

/// What a plugin can do. Every method has a default, so a plugin only
/// writes what its manifest declares.
pub trait Plugin {
    /// Makes up a value for a field marked `generate("name")`.
    fn generate(generator: &str, ctx: &CallContext, args: Value) -> Result<Value> {
        let _ = (ctx, args);
        Err(not_provided(&format!("the generator '{generator}'")))
    }

    /// Writes a stored value of one of the plugin's scalars for a person.
    fn format(scalar: &str, value: &Value, locale: &str) -> Result<String> {
        let _ = (value, locale);
        Err(not_provided(&format!("a way to show '{scalar}'")))
    }

    /// Reads what a person typed into a stored value.
    fn parse(scalar: &str, input: &str, locale: &str) -> std::result::Result<Value, ParseError> {
        let _ = (input, locale);
        Err(ParseError { message: format!("this plugin doesn't read '{scalar}'"), span: None })
    }

    /// Explains what to type for one of the plugin's scalars.
    fn input_hint(scalar: &str, locale: &str) -> InputHint {
        let _ = (scalar, locale);
        InputHint { text: String::new(), examples: Vec::new() }
    }

    /// Search keys for a value: the neutral key, then the language key when
    /// `lang` is given; or, for a span of time, its start and end.
    fn index_keys(scalar: &str, value: &Value, lang: Option<&str>) -> Result<Vec<String>> {
        let _ = (value, lang);
        Err(not_provided(&format!("search keys for '{scalar}'")))
    }

    /// A one-line label for a record, read with the manifest's selection.
    fn summarize(entity: &str, obj: &Value, locale: &str) -> Result<String> {
        let _ = (obj, locale);
        Err(not_provided(&format!("a summary of {entity}")))
    }

    /// Rewrites a record saved by release `from` for the current schema.
    fn migrate(entity: &str, from: &str, tree: Value) -> Result<Value> {
        let _ = (tree, from);
        Err(not_provided(&format!("a way to update {entity}")))
    }

    /// Runs one of the plugin's functions.
    fn call(function: &str, args: Value) -> Result<Value> {
        let _ = args;
        Err(not_provided(&format!("the function '{function}'")))
    }

    /// Imports the next piece of `input`, returning where to carry on, or
    /// `None` when done.
    fn import_chunk(function: &str, job: &str, cursor: Option<String>, input: &Value) -> Result<Option<String>> {
        let _ = (job, cursor, input);
        Err(not_provided(&format!("the import '{function}'")))
    }

    /// Imports the next piece of `input`, and may stop to ask the person
    /// something (D57). By default this runs [`Plugin::import_chunk`].
    fn import_step(function: &str, job: &str, cursor: Option<String>, input: &Value) -> Result<Step> {
        Ok(match Self::import_chunk(function, job, cursor, input)? {
            Some(next) => Step::More(next),
            None => Step::Done(None),
        })
    }

    /// Sees a change before it is made; may return a replacement payload or
    /// patch, or an error to stop it.
    fn before(evt: &Event) -> Result<Option<Value>> {
        let _ = evt;
        Ok(None)
    }

    /// Sees one change after it is made.
    fn after(evt: &Event) -> Result<()> {
        let _ = evt;
        Ok(())
    }

    /// Sees all of one op's changes after it is made (`batch = true`).
    fn after_batch(evts: &[Event]) -> Result<()> {
        evts.iter().try_for_each(Self::after)
    }
}

fn wire<T>(r: Result<T>) -> std::result::Result<T, bindings::stemma::plugin::types::Error> {
    r.map_err(|e| bindings::stemma::plugin::types::Error { message: e.message })
}

fn parse_json(text: &str) -> Result<Value> {
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    Ok(serde_json::from_str(text)?)
}

/// Connects a [`Plugin`] to the contract. Use [`plugin!`] rather than this.
pub struct Export<T>(std::marker::PhantomData<T>);

impl<T: Plugin> bindings::Guest for Export<T> {
    fn generate(generator: String, ctx: CallContext, args: String) -> std::result::Result<String, bindings::stemma::plugin::types::Error> {
        wire(parse_json(&args).and_then(|a| T::generate(&generator, &ctx, a)).map(|v| v.to_string()))
    }

    fn format_many(scalar: String, values: Vec<String>, locale: String) -> Vec<std::result::Result<String, bindings::stemma::plugin::types::Error>> {
        values.iter().map(|v| wire(parse_json(v).and_then(|v| T::format(&scalar, &v, &locale)))).collect()
    }

    fn parse(scalar: String, input: String, locale: String) -> std::result::Result<String, ParseError> {
        T::parse(&scalar, &input, &locale).map(|v| v.to_string())
    }

    fn input_hint(scalar: String, locale: String) -> InputHint {
        T::input_hint(&scalar, &locale)
    }

    fn index_key_many(scalar: String, values: Vec<String>, lang: Option<String>) -> Vec<std::result::Result<Vec<String>, bindings::stemma::plugin::types::Error>> {
        values.iter().map(|v| wire(parse_json(v).and_then(|v| T::index_keys(&scalar, &v, lang.as_deref())))).collect()
    }

    fn summarize_many(entity: String, objs: Vec<String>, locale: String) -> Vec<std::result::Result<String, bindings::stemma::plugin::types::Error>> {
        objs.iter().map(|o| wire(parse_json(o).and_then(|o| T::summarize(&entity, &o, &locale)))).collect()
    }

    fn migrate(entity: String, from_version: String, tree: String) -> std::result::Result<String, bindings::stemma::plugin::types::Error> {
        wire(parse_json(&tree).and_then(|t| T::migrate(&entity, &from_version, t)).map(|v| v.to_string()))
    }

    fn call(function: String, args: String) -> std::result::Result<String, bindings::stemma::plugin::types::Error> {
        wire(parse_json(&args).and_then(|a| T::call(&function, a)).map(|v| v.to_string()))
    }

    fn import_chunk(function: String, job: String, cursor: Option<String>, input: String) -> std::result::Result<ImportStep, bindings::stemma::plugin::types::Error> {
        wire(parse_json(&input).and_then(|i| T::import_step(&function, &job, cursor, &i)).map(|s| match s {
            Step::More(c) => ImportStep::More(c),
            Step::Done(summary) => ImportStep::Done(summary.map(|v| v.to_string())),
            Step::Ask(c, q) => ImportStep::Ask((c, q.to_string())),
        }))
    }

    fn on_before(evt: WriteEvent) -> std::result::Result<Option<String>, bindings::stemma::plugin::types::Error> {
        wire(T::before(&Event::from(evt)).map(|r| r.map(|v| v.to_string())))
    }

    fn on_after(evt: WriteEvent) -> std::result::Result<(), bindings::stemma::plugin::types::Error> {
        wire(T::after(&Event::from(evt)))
    }

    fn on_after_batch(evts: Vec<WriteEvent>) -> std::result::Result<(), bindings::stemma::plugin::types::Error> {
        let evts: Vec<Event> = evts.into_iter().map(Event::from).collect();
        wire(T::after_batch(&evts))
    }
}

/// Exports a [`Plugin`] as the WASM component's implementation.
#[macro_export]
macro_rules! plugin {
    ($t:ty) => {
        type StemmaPluginExport = $crate::Export<$t>;
        $crate::bindings::export_plugin!(StemmaPluginExport with_types_in $crate::bindings);
    };
}

/// The host's functions (4d), with JSON in and out.
pub mod host {
    use super::{parse_json, raw, CallContext, ObjId, Result, Value};

    fn id(s: &str) -> ObjId {
        ObjId { id: s.to_string() }
    }

    /// The time, the server's address and a random seed for this call.
    pub fn context() -> CallContext {
        raw::get_context()
    }

    /// Reads a record with a selection.
    pub fn query(record: &str, selection: &Value) -> Result<Value> {
        parse_json(&raw::query(&id(record), &selection.to_string())?)
    }

    /// Finds a record of `entity` (`Entity` or `alias::Entity`) by its
    /// identifier and reads it.
    pub fn lookup(entity: &str, identifier: &str, selection: &Value) -> Result<Value> {
        parse_json(&raw::lookup(entity, identifier, &selection.to_string())?)
    }

    /// Searches, as `QUERY /plugins/{p}/objects/{entity}` does.
    pub fn search(entity: &str, request: &Value) -> Result<Value> {
        parse_json(&raw::search(entity, &request.to_string())?)
    }

    pub fn referrers(record: &str) -> Result<Value> {
        parse_json(&raw::referrers(&id(record))?)
    }

    pub fn history(record: &str) -> Result<Value> {
        parse_json(&raw::history(&id(record))?)
    }

    /// Locks a record until the change ends, returning its `_rev`.
    pub fn lock(record: &str) -> Result<i64> {
        Ok(raw::lock(&id(record))?)
    }

    /// Creates a top-level record, returning its `_id`.
    pub fn create(entity: &str, payload: &Value) -> Result<String> {
        Ok(raw::create(entity, &payload.to_string())?.id)
    }

    /// Changes one field, as `PATCH /objects/{id}/{field}` does.
    pub fn patch(record: &str, field: &str, expect_rev: Option<i64>, patch: &Value) -> Result<()> {
        Ok(raw::patch(&id(record), field, expect_rev, &patch.to_string())?)
    }

    pub fn delete(record: &str, expect_rev: Option<i64>) -> Result<()> {
        Ok(raw::delete(&id(record), expect_rev)?)
    }

    /// Points everything that points at `from` at `to` instead.
    pub fn relink(from: &str, to: &str) -> Result<()> {
        Ok(raw::relink(&id(from), &id(to))?)
    }

    /// Moves an owned part of a record into `new_owner.field`.
    pub fn move_to(child: &str, new_owner: &str, field: &str) -> Result<()> {
        Ok(raw::move_(&id(child), &id(new_owner), field)?)
    }

    /// Calls another plugin's function (`alias::name`).
    pub fn call(function: &str, args: &Value) -> Result<Value> {
        parse_json(&raw::call(function, &args.to_string())?)
    }

    /// Every choice of a type (`Type`, `alias::Type`), with the user's own
    /// additions, labels and spellings, as `GET /choices` shows them.
    pub fn choices(type_name: &str) -> Result<Value> {
        parse_json(&raw::choices(type_name)?)
    }

    /// Reads up to `length` bytes of a stored file from `offset`. Needs
    /// `capabilities.files`.
    pub fn read_file(hash: &str, offset: u64, length: u32) -> Result<Vec<u8>> {
        Ok(raw::read_file(hash, offset, length)?)
    }

    /// A new file, written in pieces, so files larger than a plugin's memory
    /// can be made. Needs `capabilities.files`, and a call that may write.
    pub struct NewFile(u32);

    impl NewFile {
        pub fn begin() -> Result<NewFile> {
            Ok(NewFile(raw::begin_file()?))
        }

        pub fn write(&mut self, data: &[u8]) -> Result<()> {
            Ok(raw::write_file(self.0, data)?)
        }

        /// Stores the file, returning its hash.
        pub fn finish(self) -> Result<String> {
            Ok(raw::finish_file(self.0)?)
        }
    }

    /// Stores `data` as a file, returning its hash.
    pub fn store_file(data: &[u8]) -> Result<String> {
        let mut f = NewFile::begin()?;
        for piece in data.chunks(4 * 1024 * 1024) {
            f.write(piece)?;
        }
        f.finish()
    }

    pub fn log(level: Level, message: &str) {
        raw::log(level as u8, message)
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Level {
        Error = 0,
        Warning = 1,
        Info = 2,
        Debug = 3,
    }
}
