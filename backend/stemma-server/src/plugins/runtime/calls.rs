/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! One function per export, each with the host imports D47 allows it.
//!
//! | Export | Imports |
//! |---|---|
//! | `format-many`, `parse`, `input-hint`, `index-key-many` | none |
//! | `summarize-many`, `generate`, `migrate`, `on-before` | read-only |
//! | `call` of a query function | read-only |
//! | `call` of a command function, `import-chunk`, `on-after`, `on-after-batch` | all |

use super::{run, wit, Access, Call, Imports, Req, Resp, Session};
use crate::plugins::registry::Release;
use crate::write::{Acting, Origin, Principal, WriteError};
use std::sync::Arc;

fn odd(release: &Release) -> WriteError {
    WriteError::PluginFailed { plugin: release.name().to_string(), message: "it answered in an unexpected way".into() }
}

fn pure(release: &Arc<Release>, session: &Arc<Session>, what: &'static str) -> Call {
    Call {
        release: release.clone(),
        session: session.clone(),
        imports: Imports::None,
        access: Access::None,
        acting: Acting::of(release, Origin::User),
        principal: Principal::local(),
        what,
    }
}

fn reading(release: &Arc<Release>, session: &Arc<Session>, access: Access, principal: Principal, what: &'static str) -> Call {
    Call {
        release: release.clone(),
        session: session.clone(),
        imports: Imports::Read,
        access,
        acting: Acting::of(release, Origin::User),
        principal,
        what,
    }
}

fn messages(v: Vec<Result<String, wit::Error>>) -> Vec<Result<String, String>> {
    v.into_iter().map(|r| r.map_err(|e| e.message)).collect()
}

pub async fn format_many(release: &Arc<Release>, session: &Arc<Session>, scalar: &str, values: Vec<String>, locale: &str) -> Result<Vec<Result<String, String>>, WriteError> {
    let n = values.len();
    let req = Req::FormatMany { scalar: scalar.into(), values, locale: locale.into() };
    match run(pure(release, session, "formatting a value"), req).await? {
        Resp::Strings(v) if v.len() == n => Ok(messages(v)),
        _ => Err(odd(release)),
    }
}

pub async fn parse(release: &Arc<Release>, session: &Arc<Session>, scalar: &str, input: &str, locale: &str) -> Result<Result<String, wit::ParseError>, WriteError> {
    let req = Req::Parse { scalar: scalar.into(), input: input.into(), locale: locale.into() };
    match run(pure(release, session, "reading typed input"), req).await? {
        Resp::Parsed(r) => Ok(r),
        _ => Err(odd(release)),
    }
}

pub async fn input_hint(release: &Arc<Release>, session: &Arc<Session>, scalar: &str, locale: &str) -> Result<wit::InputHint, WriteError> {
    let req = Req::InputHint { scalar: scalar.into(), locale: locale.into() };
    match run(pure(release, session, "explaining what to type"), req).await? {
        Resp::Hint(h) => Ok(h),
        _ => Err(odd(release)),
    }
}

pub async fn index_keys(release: &Arc<Release>, session: &Arc<Session>, scalar: &str, values: Vec<String>, lang: Option<String>) -> Result<Vec<Result<Vec<String>, String>>, WriteError> {
    let n = values.len();
    let req = Req::IndexKeyMany { scalar: scalar.into(), values, lang };
    match run(pure(release, session, "making search keys"), req).await? {
        Resp::Keys(v) if v.len() == n => Ok(v.into_iter().map(|r| r.map_err(|e| e.message)).collect()),
        _ => Err(odd(release)),
    }
}

pub async fn summarize(release: &Arc<Release>, session: &Arc<Session>, access: Access, entity: &str, objs: Vec<String>, locale: &str) -> Result<Vec<Result<String, String>>, WriteError> {
    let n = objs.len();
    let req = Req::SummarizeMany { entity: entity.into(), objs, locale: locale.into() };
    match run(reading(release, session, access, Principal::local(), "summarizing a record"), req).await? {
        Resp::Strings(v) if v.len() == n => Ok(messages(v)),
        _ => Err(odd(release)),
    }
}

pub async fn generate(release: &Arc<Release>, session: &Arc<Session>, access: Access, generator: &str, args: String) -> Result<String, WriteError> {
    let req = Req::Generate { generator: generator.into(), args };
    match run(reading(release, session, access, Principal::local(), "making up a value"), req).await? {
        Resp::Json(r) => r.map_err(|e| session.plugin_error(release, e.message)),
        _ => Err(odd(release)),
    }
}

pub async fn migrate(release: &Arc<Release>, session: &Arc<Session>, access: Access, entity: &str, from: &str, tree: String) -> Result<String, WriteError> {
    let req = Req::Migrate { entity: entity.into(), from: from.into(), tree };
    match run(reading(release, session, access, Principal::local(), "updating a record"), req).await? {
        Resp::Json(r) => r.map_err(|e| session.plugin_error(release, e.message)),
        _ => Err(odd(release)),
    }
}

/// Calls a function. A query function only reads; a command function
/// writes as `acting`.
pub async fn call_function(
    release: &Arc<Release>,
    session: &Arc<Session>,
    access: Access,
    writes: bool,
    acting: Acting,
    principal: Principal,
    function: &str,
    args: String,
) -> Result<String, WriteError> {
    let call = Call {
        release: release.clone(),
        session: session.clone(),
        imports: if writes { Imports::Write } else { Imports::Read },
        access,
        acting,
        principal,
        what: if writes { "running a command" } else { "answering a question" },
    };
    match run(call, Req::Call { function: function.into(), args }).await? {
        Resp::Json(r) => r.map_err(|e| session.plugin_error(release, e.message)),
        _ => Err(odd(release)),
    }
}

pub async fn import_chunk(
    release: &Arc<Release>,
    session: &Arc<Session>,
    access: Access,
    acting: Acting,
    principal: Principal,
    function: &str,
    job: &str,
    cursor: Option<String>,
    input: String,
) -> Result<Option<String>, WriteError> {
    let call = Call { release: release.clone(), session: session.clone(), imports: Imports::Write, access, acting, principal, what: "importing" };
    let req = Req::ImportChunk { function: function.into(), job: job.into(), cursor, input };
    match run(call, req).await? {
        Resp::Cursor(r) => r.map_err(|e| session.plugin_error(release, e.message)),
        _ => Err(odd(release)),
    }
}

pub async fn on_before(release: &Arc<Release>, session: &Arc<Session>, access: Access, principal: Principal, evt: wit::WriteEvent) -> Result<Option<String>, WriteError> {
    match run(reading(release, session, access, principal, "checking a change before it is made"), Req::OnBefore(evt)).await? {
        Resp::Cursor(r) => r.map_err(|e| session.plugin_error(release, e.message)),
        _ => Err(odd(release)),
    }
}

pub async fn on_after(release: &Arc<Release>, session: &Arc<Session>, access: Access, acting: Acting, principal: Principal, evts: Vec<wit::WriteEvent>, batch: bool) -> Result<(), WriteError> {
    let call = Call { release: release.clone(), session: session.clone(), imports: Imports::Write, access, acting, principal, what: "following up a change" };
    let req = if batch {
        Req::OnAfterBatch(evts)
    } else {
        Req::OnAfter(evts.into_iter().next().ok_or_else(|| odd(release))?)
    };
    match run(call, req).await? {
        Resp::Done(r) => r.map_err(|e| session.plugin_error(release, e.message)),
        _ => Err(odd(release)),
    }
}
