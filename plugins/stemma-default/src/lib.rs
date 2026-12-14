/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! stemma-default: the records a new Stemma server starts with.
//!
//! It is an ordinary plugin. The host knows nothing of it, and another
//! plugin could replace it. Besides its schema and views it provides:
//!
//! * summaries, the one-line labels of its records ([`summary`]);
//! * the attribution hook, recording who made or changed each record and
//!   when ([`attribution`]);
//! * `merge`, for two people who turn out to be the same ([`merge`]);
//! * `suggestMatches`, people who might be the same as a given one
//!   ([`matches`]);
//! * `importGedcom` and `exportGedcom`, for family tree files from and for
//!   other programs ([`gedcom`]).
//!
//! Build it with `cargo build --release --target wasm32-wasip2`. The server
//! finds the result in `target/` when this directory is a default plugin.

pub mod attribution;
pub mod gedcom;
pub mod host;
pub mod matches;
pub mod merge;
pub mod summary;

use stemma_plugin_sdk::{json, Error, Event, Plugin, Result, Step, Value};

pub struct StemmaDefault;

fn arg<'a>(args: &'a Value, name: &str) -> Result<&'a str> {
    args[name].as_str().ok_or_else(|| Error::new(format!("'{name}' is missing")))
}

impl Plugin for StemmaDefault {
    fn summarize(entity: &str, obj: &Value, _locale: &str) -> Result<String> {
        summary::summarize(entity, obj)
    }

    fn call(function: &str, args: Value) -> Result<Value> {
        let h = &mut host::Wasm;
        match function {
            "merge" => merge::merge(h, arg(&args, "a")?, arg(&args, "b")?).map(|id| json!(id)),
            "suggestMatches" => matches::suggest(h, arg(&args, "person")?),
            "exportGedcom" => gedcom::export::export(h, &args),
            other => Err(Error::new(format!("this plugin has no function '{other}'"))),
        }
    }

    fn import_step(function: &str, _job: &str, cursor: Option<String>, input: &Value) -> Result<Step> {
        match function {
            "importGedcom" => gedcom::import::step(&mut host::Wasm, cursor, input),
            other => Err(Error::new(format!("this plugin has no import '{other}'"))),
        }
    }

    fn after_batch(evts: &[Event]) -> Result<()> {
        attribution::run(&mut host::Wasm, evts)
    }
}

stemma_plugin_sdk::plugin!(StemmaDefault);
