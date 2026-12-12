/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! What a client needs to know to show and edit records it has never seen
//! before (3d): every installed plugin's manifest, schema and views, and
//! how to type each kind of value.
//!
//! * `GET /schema?locale=`: everything installed, built once per locale and
//!   kept until something is installed.
//! * `GET /schema/{plugin}/{scheme}`: one local scheme, with its `source`,
//!   `hash` and `pins` (D45).
//! * `POST /parse` with `{ plugin, scalar, input, scheme?, locale? }`: turns
//!   what a person typed into the value to store, or says what is wrong. A
//!   plugin's own scalar is read by the plugin (4b).

use crate::api::{error_response, method_not_allowed};
use crate::scalars::{HostScalar, HOST_PLUGIN};
use crate::schema::{self, PluginId, Published};
use crate::AppState;
use axum::extract::{Path, Query, State};
use axum::http::{header, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use query_builder::neo4rs::execute;
use query_builder::query;
use query_builder::values::{PropertyValue, RowValue};
use serde::Deserialize;
use serde_json::{json, Map, Value as Json_};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

static BUILT: LazyLock<Mutex<HashMap<String, (u64, Json_)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

#[derive(Debug, Deserialize)]
pub struct SchemaParams {
    pub locale: Option<String>,
}

pub fn host_scalars(locale: &str) -> Vec<Json_> {
    HostScalar::ALL
        .iter()
        .map(|h| {
            json!({
                "name": format!("{HOST_PLUGIN}::{}", h.name()),
                "display": h.display(),
                "description": h.description(),
                "inputHint": h.input_hint(locale),
            })
        })
        .collect()
}

fn scheme_json(p: &Published) -> Json_ {
    json!({
        "plugin": p.plugin,
        "scheme": p.scheme,
        "source": p.source,
        "hash": p.hash,
        "pins": p.pins,
        "ir": p.ir,
    })
}

struct Release {
    version: String,
    alias: String,
    views: Json_,
}

async fn releases(state: &AppState) -> anyhow::Result<HashMap<String, Release>> {
    let q = query!(
        "MATCH (r:PluginRelease {state: 'active'}) RETURN r.id AS id, r.version AS version, r.alias AS alias, r.views AS views"
    );
    let text = |row: &query_builder::values::Row, k: &str| match row.columns.get(k) {
        Some(RowValue::Scalar(PropertyValue::String(s))) => s.clone(),
        _ => String::new(),
    };
    let mut out = HashMap::new();
    for row in execute(&state.db, &q).await?.rows {
        let views = serde_json::from_str(&text(&row, "views")).unwrap_or_else(|_| json!({ "views": [] }));
        out.insert(text(&row, "id"), Release { version: text(&row, "version"), alias: text(&row, "alias"), views });
    }
    Ok(out)
}

async fn build(state: &AppState, locale: &str) -> anyhow::Result<Json_> {
    let releases = releases(state).await?;
    let mut plugins = Vec::new();
    for p in schema::installed_current() {
        let r = releases.get(p.plugin.as_str());
        let dependencies: Map<String, Json_> = p
            .ir
            .uses
            .iter()
            .map(|u| (u.alias.clone(), json!({ "id": u.plugin, "version": u.range })))
            .collect();
        let mut entry = scheme_json(&p);
        entry["manifest"] = json!({
            "id": p.plugin,
            "alias": r.map(|r| r.alias.clone()),
            "version": r.map(|r| r.version.clone()).unwrap_or_else(|| p.source.clone()),
            "irVersion": p.ir.ir_version,
            "dependencies": dependencies,
        });
        entry["views"] = r.map(|r| r.views["views"].clone()).unwrap_or(json!([]));
        plugins.push(entry);
    }
    let mut scalars = host_scalars(locale);
    scalars.extend(plugin_scalars(locale).await);
    Ok(json!({ "locale": locale, "plugins": plugins, "scalars": scalars }))
}

/// Every scalar the installed plugins declare, with what to type for it.
async fn plugin_scalars(locale: &str) -> Vec<Json_> {
    let session = crate::plugins::runtime::Session::new();
    let mut out = Vec::new();
    for p in schema::installed_current() {
        for sc in &p.ir.scalars {
            let hint = crate::plugins::scalars::input_hint(&session, &p.plugin, p.scheme, &sc.name, locale).await.ok();
            out.push(json!({
                "name": format!("{}::{}", p.plugin, sc.name),
                "plugin": p.plugin,
                "scheme": p.scheme,
                "display": sc.display.clone().unwrap_or_else(|| sc.name.clone()),
                "description": sc.description,
                "inputHint": hint,
            }));
        }
    }
    out
}

/// `GET /schema?locale=`.
pub async fn schema_route(State(state): State<Arc<AppState>>, Query(p): Query<SchemaParams>, method: Method) -> Response {
    if method != Method::GET {
        return method_not_allowed();
    }
    let locale = p.locale.filter(|l| !l.trim().is_empty()).unwrap_or_else(|| "en".into());
    let generation = schema::generation();
    let cached = BUILT.lock().unwrap_or_else(|e| e.into_inner()).get(&locale).filter(|(g, _)| *g == generation).map(|(_, j)| j.clone());
    let body = match cached {
        Some(j) => j,
        None => match build(&state, &locale).await {
            Ok(j) => {
                BUILT.lock().unwrap_or_else(|e| e.into_inner()).insert(locale.clone(), (generation, j.clone()));
                j
            }
            Err(e) => {
                eprintln!("couldn't describe the installed plugins: {e:#}");
                return error_response(StatusCode::SERVICE_UNAVAILABLE, "unavailable", "The list of plugins can't be read right now.");
            }
        },
    };
    ([(header::ETAG, format!("\"{generation}-{locale}\""))], Json(body)).into_response()
}

/// `GET /schema/{plugin}/{scheme}`.
pub async fn scheme_route(Path((plugin, scheme)): Path<(PluginId, String)>, method: Method) -> Response {
    if method != Method::GET {
        return method_not_allowed();
    }
    let missing = || error_response(StatusCode::NOT_FOUND, "not_found", format!("'{plugin}' has no schema version {scheme}."));
    let Ok(n) = scheme.parse::<i64>() else { return missing() };
    match schema::published(&plugin, n) {
        Ok(p) => Json(scheme_json(&p)).into_response(),
        Err(_) => missing(),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParseRequest {
    pub plugin: PluginId,
    pub scalar: String,
    pub input: String,
    pub scheme: Option<i64>,
    pub locale: Option<String>,
}

/// `POST /parse`.
pub async fn parse_route(method: Method, body: axum::body::Bytes) -> Response {
    if method != Method::POST {
        return method_not_allowed();
    }
    let req: ParseRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => return error_response(StatusCode::BAD_REQUEST, "invalid", format!("The request couldn't be read: {e}")),
    };
    let locale = req.locale.as_deref().unwrap_or("en");
    if req.plugin.as_str() != HOST_PLUGIN {
        let declared = schema::current_version(&req.plugin)
            .ok()
            .map(|cur| req.scheme.unwrap_or(cur))
            .and_then(|s| schema::published(&req.plugin, s).ok())
            .is_some_and(|p| p.ir.scalars.iter().any(|s| s.name == req.scalar));
        if !declared {
            return error_response(StatusCode::NOT_FOUND, "not_found", format!("'{}' has no kind of value called '{}'.", req.plugin, req.scalar));
        }
        let scheme = req.scheme.or_else(|| schema::current_version(&req.plugin).ok()).unwrap_or(1);
        let session = crate::plugins::runtime::Session::new();
        let target = schema::FieldTarget::Scalar { plugin: req.plugin.clone(), name: req.scalar.clone(), version: scheme, format: String::new() };
        return match crate::plugins::scalars::parse(&session, &target, &req.input, locale).await {
            Ok(Ok(value)) => {
                let display = crate::plugins::scalars::format(&session, &target, std::slice::from_ref(&value), locale)
                    .await
                    .ok()
                    .and_then(|mut d| d.pop().flatten());
                Json(json!({ "value": value, "display": display })).into_response()
            }
            Ok(Err(e)) => unparseable(e),
            Err(e) => crate::api::write_error(e, None),
        };
    }
    let Some(h) = HostScalar::from_name(&req.scalar) else {
        return error_response(StatusCode::NOT_FOUND, "not_found", format!("There is no kind of value called '{}'.", req.scalar));
    };
    match h.parse(&req.input, locale) {
        Ok(value) => {
            let display = h.format(&value, locale).ok();
            Json(json!({ "value": value, "display": display })).into_response()
        }
        Err(e) => unparseable(e),
    }
}

fn unparseable(e: crate::scalars::ParseError) -> Response {
    let mut body = json!({ "code": "unparseable", "message": e.message });
    if let Some((a, b)) = e.span {
        body["span"] = json!([a, b]);
    }
    (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({ "error": body }))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::BodyExt;

    async fn call(body: serde_json::Value) -> (StatusCode, serde_json::Value) {
        let r = parse_route(Method::POST, body.to_string().into()).await;
        let status = r.status();
        let bytes = r.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap())
    }

    #[tokio::test]
    async fn typed_values_are_parsed_or_explained() {
        let (status, j) = call(json!({ "plugin": "host", "scalar": "date", "input": "c. 1855" })).await;
        assert_eq!(status, StatusCode::OK, "{j}");
        assert!(j["value"].as_str().unwrap().starts_with('A'));
        assert_eq!(j["display"], json!("about 1855"));

        let (status, j) = call(json!({ "plugin": "host", "scalar": "host::int", "input": "1,850" })).await;
        assert_eq!((status, j["value"].clone()), (StatusCode::OK, json!(1850)));

        let (status, j) = call(json!({ "plugin": "host", "scalar": "date", "input": "next Tuesday-ish" })).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(j["error"]["code"], json!("unparseable"));
        assert!(j["error"]["message"].as_str().is_some_and(|m| !m.is_empty()));

        let (status, _) = call(json!({ "plugin": "host", "scalar": "colour", "input": "red" })).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = call(json!({ "plugin": "github.com/x/none", "scalar": "Thing", "input": "a" })).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[test]
    fn every_host_scalar_explains_itself() {
        let all = host_scalars("en");
        assert_eq!(all.len(), HostScalar::ALL.len());
        assert!(all.iter().any(|s| s["name"] == json!("host::date") && s["inputHint"]["examples"].as_array().is_some_and(|e| !e.is_empty())));
    }
}
