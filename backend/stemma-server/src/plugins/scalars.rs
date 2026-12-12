/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Scalars a plugin declares (D18, 4b "Dispatch"): typed input, display
//! text, input hints and search keys come from the newest release serving
//! the scheme the scalar was declared in. None of these calls may use host
//! imports.

use super::registry::{self, Release};
use super::runtime::{calls, Session};
use crate::scalars::{InputHint, ParseError};
use crate::schema::{FieldTarget, PluginId};
use crate::write::WriteError;
use serde_json::Value as Json;
use std::sync::Arc;

fn serving(plugin: &PluginId, scheme: i64) -> Result<Arc<Release>, WriteError> {
    registry::serving(plugin, scheme).filter(|r| r.has_wasm).ok_or_else(|| {
        WriteError::Invalid(format!(
            "Values of this kind come from the plugin '{}', which isn't installed in a version that understands them.",
            crate::write::plugin_name(plugin)
        ))
    })
}

fn plugin_scalar(t: &FieldTarget) -> Option<(&PluginId, &str, i64)> {
    match t {
        FieldTarget::Scalar { plugin, name, version, .. } if t.host_scalar().is_none() => Some((plugin, name.as_str(), *version)),
        _ => None,
    }
}

/// Turns what a person typed into a stored value.
pub async fn parse(session: &Arc<Session>, target: &FieldTarget, input: &str, locale: &str) -> Result<Result<Json, ParseError>, WriteError> {
    let Some((plugin, name, scheme)) = plugin_scalar(target) else {
        return Err(WriteError::Invalid("This isn't a plugin's kind of value.".into()));
    };
    parse_named(session, plugin, name, scheme, input, locale).await
}

pub async fn parse_named(session: &Arc<Session>, plugin: &PluginId, name: &str, scheme: i64, input: &str, locale: &str) -> Result<Result<Json, ParseError>, WriteError> {
    let release = serving(plugin, scheme)?;
    match calls::parse(&release, session, name, input, locale).await? {
        Ok(text) => serde_json::from_str(&text).map(Ok).map_err(|_| WriteError::PluginFailed {
            plugin: release.name().to_string(),
            message: "it read the input as something that isn't JSON".into(),
        }),
        Err(e) => Ok(Err(ParseError::new(e.message, e.span.map(|(a, b)| (a as usize, b as usize))))),
    }
}

/// Display text for each of `values`, or `None` where the plugin couldn't
/// write one.
pub async fn format(session: &Arc<Session>, target: &FieldTarget, values: &[Json], locale: &str) -> Result<Vec<Option<String>>, WriteError> {
    let Some((plugin, name, scheme)) = plugin_scalar(target) else { return Ok(vec![None; values.len()]) };
    let Ok(release) = serving(plugin, scheme) else { return Ok(vec![None; values.len()]) };
    let texts = values.iter().map(|v| v.to_string()).collect();
    Ok(calls::format_many(&release, session, name, texts, locale).await?.into_iter().map(Result::ok).collect())
}

/// What to type for a plugin's scalar.
pub async fn input_hint(session: &Arc<Session>, plugin: &PluginId, scheme: i64, name: &str, locale: &str) -> Result<InputHint, WriteError> {
    let release = serving(plugin, scheme)?;
    let h = calls::input_hint(&release, session, name, locale).await?;
    Ok(InputHint { text: h.text, examples: h.examples })
}

/// Search keys for each of `values`: the neutral key first, then the
/// language key when `lang` is given; or a span's start and end.
pub async fn index_keys(session: &Arc<Session>, plugin: &PluginId, name: &str, scheme: i64, values: &[Json], lang: Option<&str>) -> Result<Vec<Vec<String>>, WriteError> {
    if values.is_empty() {
        return Ok(Vec::new());
    }
    let release = serving(plugin, scheme)?;
    let texts = values.iter().map(|v| v.to_string()).collect();
    let keys = calls::index_keys(&release, session, name, texts, lang.map(str::to_string)).await?;
    Ok(keys.into_iter().map(|r| r.unwrap_or_default()).collect())
}

/// The release that writes search keys for `plugin`'s scheme, for the
/// `release` recorded on each key.
pub fn key_release(plugin: &PluginId, scheme: i64) -> Option<String> {
    registry::serving(plugin, scheme).map(|r| r.key())
}
