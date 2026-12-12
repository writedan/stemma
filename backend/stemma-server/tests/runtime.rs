/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The plugin runtime on its own (4e), with no database: calling exports,
//! the imports each export may use, and the limits.
//!
//! They need the test plugin's WASM (see `common`), so they are
//! `#[ignore]`d:
//!
//! ```sh
//! rustup target add wasm32-wasip2
//! cargo test -p stemma-server --test runtime -- --ignored
//! ```

mod common;

use serde_json::{json, Value};
use std::sync::Arc;
use stemma_server::plugins::registry::Release;
use stemma_server::plugins::runtime::{calls, Access, Session};
use stemma_server::plugins::{lifecycle, package};
use stemma_server::write::{Acting, Origin, Principal, WriteError};

async fn release() -> Arc<Release> {
    unsafe {
        std::env::set_var("STEMMA_BLOB_DIR", std::env::temp_dir().join(format!("stemma-runtime-blobs-{}", std::process::id())));
    }
    let bytes = common::tp();
    let pkg = package::read(&bytes).unwrap();
    let stored = stemma_server::blobs::put_bytes(bytes).await.unwrap();
    Arc::new(lifecycle::release_from(&pkg, &stored.hash))
}

async fn probe(r: &Arc<Release>, s: &Arc<Session>, what: &str) -> Result<Value, WriteError> {
    let args = json!({ "what": what, "record": "" }).to_string();
    let out = calls::call_function(r, s, Access::None, false, Acting::of(r, Origin::Function), Principal::local(), "probe", args).await?;
    Ok(serde_json::from_str(&out).unwrap())
}

#[tokio::test]
#[ignore = "needs the test plugin's WASM"]
async fn a_plugin_formats_reads_and_keys_its_scalars() {
    let r = release().await;
    let s = Session::new();
    let shown = calls::format_many(&r, &s, "Grid", vec!["\"AB12\"".into(), "\"bad\"".into()], "en").await.unwrap();
    assert_eq!(shown[0], Ok("Grid AB 12".to_string()));
    assert!(shown[1].is_err());
    assert_eq!(calls::parse(&r, &s, "Grid", "ab 12", "en").await.unwrap().unwrap(), "\"AB12\"");
    let e = calls::parse(&r, &s, "Grid", "nope", "en").await.unwrap().unwrap_err();
    assert!(e.message.contains("two letters"), "{}", e.message);
    assert_eq!(e.span, Some((0, 4)));
    let hint = calls::input_hint(&r, &s, "Grid", "en").await.unwrap();
    assert_eq!(hint.examples, vec!["AB12".to_string(), "XY99".to_string()]);
    let keys = calls::index_keys(&r, &s, "Grid", vec!["\"AB12\"".into()], None).await.unwrap();
    assert_eq!(keys, vec![Ok(vec!["ab12".to_string()])]);
}

#[tokio::test]
#[ignore = "needs the test plugin's WASM"]
async fn summaries_and_generators_answer() {
    let r = release().await;
    let s = Session::new();
    let labels = calls::summarize(&r, &s, Access::None, "Memo", vec![json!({ "text": "Hello" }).to_string(), json!({}).to_string()], "en").await.unwrap();
    assert_eq!(labels[0], Ok("Hello".to_string()));
    assert!(labels[1].is_err(), "a record the plugin can't summarize falls back");
    let a = calls::generate(&r, &s, Access::None, "serial", "{}".into()).await.unwrap();
    let b = calls::generate(&r, &s, Access::None, "serial", "{}".into()).await.unwrap();
    assert!(a.starts_with("\"memo-") && a != b, "each call gets a fresh seed: {a} {b}");
}

#[tokio::test]
#[ignore = "needs the test plugin's WASM"]
async fn formatting_may_not_read() {
    let r = release().await;
    let e = calls::format_many(&r, &Session::new(), "Grid", vec!["\"QU00\"".into()], "en").await.unwrap_err();
    assert!(matches!(&e, WriteError::PluginFailed { message, .. } if message.contains("`query`")), "{e:?}");
}

#[tokio::test]
#[ignore = "needs the test plugin's WASM"]
async fn a_query_function_may_not_lock() {
    let r = release().await;
    let e = probe(&r, &Session::new(), "lock").await.unwrap_err();
    assert!(matches!(&e, WriteError::PluginFailed { message, .. } if message.contains("`lock`")), "{e:?}");
}

#[tokio::test]
#[ignore = "needs the test plugin's WASM"]
async fn fuel_stops_a_runaway_loop() {
    let r = release().await;
    let s = Session::new();
    let started = std::time::Instant::now();
    let e = probe(&r, &s, "spin").await.unwrap_err();
    assert!(matches!(&e, WriteError::PluginFailed { message, .. } if message.contains("more work")), "{e:?}");
    assert!(started.elapsed() < std::time::Duration::from_secs(5), "fuel ran out before the time limit");
    assert_eq!(probe(&r, &s, "clock").await.unwrap()["nowMs"].is_i64(), true, "a stopped instance isn't reused");
}

#[tokio::test]
#[ignore = "needs the test plugin's WASM"]
async fn the_clock_is_the_calls_time() {
    let r = release().await;
    let before = chrono::Utc::now().timestamp_millis();
    let t = probe(&r, &Session::new(), "clock").await.unwrap();
    let after = chrono::Utc::now().timestamp_millis();
    let now = t["nowMs"].as_i64().unwrap();
    assert!(before <= now && now <= after, "{t}");
    assert_eq!(t["wasi"], t["nowMs"], "WASI's clock says the call's time, not the real one");
}

#[tokio::test]
#[ignore = "needs the test plugin's WASM"]
async fn instances_are_reused_within_a_session() {
    let r = release().await;
    let s = Session::new();
    for _ in 0..20 {
        probe(&r, &s, "clock").await.unwrap();
    }
    assert_eq!(s.depth(), 0);
}
