/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Phase 4's acceptance tests: plugin packages, their lifecycle, capabilities,
//! hooks, functions, imports and migrations, against a real Neo4j 5 and the
//! test plugin (`plugins/test-plugin`, see `common`).
//!
//! They are `#[ignore]`d. Each one empties the database first, so run them
//! one at a time:
//!
//! ```sh
//! cd backend
//! docker compose up -d --wait
//! rustup target add wasm32-wasip2
//! cargo test -p stemma-server --test plugins -- --ignored --test-threads=1
//! ```

mod common;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use common::{TP, TQ};
use http_body_util::BodyExt;
use neo4rs::{ConfigBuilder, Graph};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
use stemma_server::schema::PluginId;
use stemma_server::write::{self, Ctx, FieldPatch, ObjId, Principal, TxnSpec, WriteError, WriteOp, WriteResult};
use tower::ServiceExt;

const SD: &str = "github.com/writedan/stemma-default";

fn path(id: &str) -> String {
    id.replace('/', "%2F")
}

async fn fresh() -> (Graph, axum::Router) {
    dotenv::from_path(concat!(env!("CARGO_MANIFEST_DIR"), "/../.env")).ok();
    let var = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} must be set (backend/.env)"));
    let config = ConfigBuilder::default()
        .uri(var("NEO4J_URI"))
        .user(var("NEO4J_USER"))
        .password(var("NEO4J_PASSWORD"))
        .max_connections(32)
        .build()
        .unwrap();
    let graph = Graph::connect(config).await.unwrap();
    graph.run(neo4rs::query("MATCH (n) DETACH DELETE n")).await.unwrap();
    unsafe {
        std::env::set_var("STEMMA_DEFAULT_PLUGINS", common::default_schema_only());
        std::env::set_var("STEMMA_BLOB_DIR", std::env::temp_dir().join(format!("stemma-plugin-blobs-{}", std::process::id())));
    }
    stemma_server::init(&graph).await.unwrap();
    let app = stemma_server::router(Arc::new(graph.clone()));
    (graph, app)
}

async fn send(app: &axum::Router, method: &str, uri: &str, body: Body) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(Method::from_bytes(method.as_bytes()).unwrap())
        .uri(uri)
        .header("content-type", "application/json")
        .body(body)
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn http(app: &axum::Router, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
    send(app, method, uri, Body::from(body.to_string())).await
}

/// Installs a package, approving it if it waits for approval.
async fn install(app: &axum::Router, bytes: Vec<u8>) -> Value {
    let (status, out) = send(app, "POST", "/plugins", Body::from(bytes)).await;
    assert!(status.is_success(), "install: {status} {out}");
    if status == StatusCode::ACCEPTED {
        let id = out["id"].as_str().unwrap().to_string();
        let (status, out) = http(app, "POST", &format!("/plugins/{}/approve", path(&id)), json!({})).await;
        assert!(status.is_success(), "approve: {status} {out}");
        return out;
    }
    out
}

async fn one(graph: &Graph, op: impl Fn() -> WriteOp + Send + Sync) -> Result<WriteResult, WriteError> {
    write::transact(graph, TxnSpec::user(Principal::local()), |ctx: &Ctx| {
        let op = op();
        Box::pin(async move { write::apply(ctx, op).await })
    })
    .await
}

async fn create_in(graph: &Graph, plugin: &str, entity: &str, payload: Value) -> Result<ObjId, WriteError> {
    let (plugin, entity) = (PluginId::new(plugin), entity.to_string());
    one(graph, || WriteOp::Create { plugin: plugin.clone(), entity: entity.clone(), payload: payload.clone() }).await.map(|r| r.id)
}

async fn memo(graph: &Graph, payload: Value) -> ObjId {
    create_in(graph, TP, "Memo", payload.clone()).await.unwrap_or_else(|e| panic!("creating a memo {payload} failed: {e}"))
}

async fn person(graph: &Graph, name: &str) -> ObjId {
    create_in(graph, SD, "Person", json!({ "subject": { "conclusion": {} }, "names": [ { "conclusion": {}, "nameForms": [ { "fullText": name } ] } ] }))
        .await
        .unwrap()
}

async fn call(app: &axum::Router, plugin: &str, name: &str, args: Value) -> (StatusCode, Value) {
    http(app, "POST", &format!("/functions/{}/{name}", path(plugin)), json!({ "args": args })).await
}

async fn probe(app: &axum::Router, what: &str, record: impl ToString) -> (StatusCode, Value) {
    call(app, TP, "probe", json!({ "what": what, "record": record.to_string() })).await
}

async fn act(app: &axum::Router, what: &str, record: impl ToString) -> (StatusCode, Value) {
    call(app, TP, "act", json!({ "what": what, "record": record.to_string() })).await
}

async fn get(app: &axum::Router, id: ObjId, fields: Value) -> Value {
    let (status, v) = http(app, "QUERY", &format!("/objects/{id}"), fields).await;
    assert_eq!(status, StatusCode::OK, "QUERY {id}: {v}");
    v
}

async fn shown(app: &axum::Router, id: ObjId, fields: Value) -> Value {
    let (status, v) = http(app, "QUERY", &format!("/objects/{id}?display=1&locale=en"), fields).await;
    assert_eq!(status, StatusCode::OK, "QUERY {id}: {v}");
    v
}

async fn count(graph: &Graph, cypher: &str) -> i64 {
    let mut rows = graph.execute(neo4rs::query(cypher)).await.expect(cypher);
    rows.next().await.expect(cypher).expect("no row").get::<i64>("c").expect("no column c")
}

async fn memos_saying(graph: &Graph, text: &str) -> i64 {
    let mut rows = graph
        .execute(neo4rs::query("MATCH (n:Obj {_root: true, text: $t}) RETURN count(n) AS c").param("t", text))
        .await
        .unwrap();
    rows.next().await.unwrap().unwrap().get::<i64>("c").unwrap()
}

async fn wait_for(app: &axum::Router, uri: &str, until: impl Fn(&Value) -> bool) -> Value {
    wait_up_to(app, uri, Duration::from_secs(300), until).await
}

async fn wait_up_to(app: &axum::Router, uri: &str, limit: Duration, until: impl Fn(&Value) -> bool) -> Value {
    let started = Instant::now();
    loop {
        let (status, v) = http(app, "GET", uri, Value::Null).await;
        assert_eq!(status, StatusCode::OK, "{uri}: {v}");
        if until(&v) {
            return v;
        }
        assert!(started.elapsed() < limit, "{uri} never finished: {v}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

fn code(v: &Value) -> &str {
    v["error"]["code"].as_str().or_else(|| v["code"].as_str()).unwrap_or_default()
}

// ---------------------------------------------------------------------
// Installing and upgrading
// ---------------------------------------------------------------------

#[tokio::test]
#[ignore = "needs Neo4j and the test plugin's WASM"]
async fn a_new_plugin_waits_for_approval_and_upgrades_keep_their_schema() {
    let (_graph, app) = fresh().await;
    let (status, out) = send(&app, "POST", "/plugins", Body::from(common::tp())).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{out}");
    assert_eq!(out["state"], "pending_approval");
    let (status, _) = call(&app, TP, "echo", json!({ "memo": "" })).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "a plugin waiting for approval doesn't run");
    let (status, first) = http(&app, "POST", &format!("/plugins/{}/approve", path(TP)), json!({})).await;
    assert!(status.is_success(), "{first}");
    assert_eq!(first["state"], "active");
    let scheme = first["scheme"].as_i64().unwrap();

    let same = install(&app, common::tp_version("1.0.1")).await;
    assert_eq!(same["state"], "active", "same capabilities: no approval needed");
    assert_eq!(same["scheme"].as_i64(), Some(scheme), "the same schema is served under the same number");
    assert_eq!(same["publication"], "unchanged");

    let described = common::package(
        |m| m.replace("version = \"1.0.0\"", "version = \"1.0.2\""),
        |s| s.replace("/// A short note.", "/// A short note, for testing."),
    );
    let described = install(&app, described).await;
    assert_eq!(described["scheme"].as_i64(), Some(scheme), "a description change keeps the number");
    assert_eq!(described["publication"], "metadata");

    let wider = common::package(|m| m.replace("version = \"1.0.0\"", "version = \"1.0.3\"").replace("call = []", "call = [\"stemma::*\"]"), |s| s);
    let (status, out) = send(&app, "POST", "/plugins", Body::from(wider)).await;
    assert_eq!(status, StatusCode::ACCEPTED, "wider capabilities wait for approval: {out}");
    let (_, list) = http(&app, "GET", &format!("/plugins/{}", path(TP)), Value::Null).await;
    let active: Vec<&str> = list["releases"].as_array().unwrap().iter().filter(|r| r["state"] == "active").filter_map(|r| r["version"].as_str()).collect();
    assert_eq!(active, vec!["1.0.2"], "the older release keeps serving meanwhile: {list}");
    let (status, out) = http(&app, "POST", &format!("/plugins/{}/approve", path(TP)), json!({})).await;
    assert!(status.is_success(), "{out}");
    assert_eq!(out["version"], "1.0.3");

    let older = common::tp_version("0.9.0");
    let (status, out) = send(&app, "POST", "/plugins", Body::from(older)).await;
    assert_eq!(status, StatusCode::CONFLICT, "going backwards is refused: {out}");
}

#[tokio::test]
#[ignore = "needs Neo4j and the test plugin's WASM"]
async fn a_broken_package_is_refused_whole() {
    let (graph, app) = fresh().await;
    let bad = common::package(|m| m.replace("generators = [\"serial\"]", "generators = [\"nope\"]"), |s| s);
    let (status, out) = send(&app, "POST", "/plugins", Body::from(bad)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{out}");
    let (status, out) = send(&app, "POST", "/plugins", Body::from(b"not a zip".to_vec())).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{out}");
    assert_eq!(count(&graph, &format!("MATCH (r:PluginRelease {{id: '{TP}'}}) RETURN count(r) AS c")).await, 0);
}

// ---------------------------------------------------------------------
// Scalars, summaries and search
// ---------------------------------------------------------------------

#[tokio::test]
#[ignore = "needs Neo4j and the test plugin's WASM"]
async fn plugin_scalars_read_show_and_search() {
    let (graph, app) = fresh().await;
    install(&app, common::tp()).await;
    let id = memo(&graph, json!({ "grid": { "$input": "ab 12" } })).await;
    let v = shown(&app, id, json!(["grid", "key"])).await;
    assert_eq!(v["grid"]["value"], "AB12", "{v}");
    assert_eq!(v["grid"]["display"], "Grid AB 12", "{v}");
    assert!(v["key"]["value"].as_str().unwrap_or_default().starts_with("memo-"), "the plugin's generator filled the key: {v}");

    let e = create_in(&graph, TP, "Memo", json!({ "grid": { "$input": "nope" } })).await.unwrap_err();
    assert!(e.to_string().contains("two letters"), "{e}");

    let (status, parsed) = http(&app, "POST", "/parse", json!({ "plugin": TP, "scalar": "Grid", "input": "xy99" })).await;
    assert_eq!(status, StatusCode::OK, "{parsed}");

    let (status, page) = http(&app, "QUERY", &format!("/plugins/{}/objects/Memo", path(TP)), json!({ "filter": { "key": "grid", "eq": "ab12" } })).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(stemma_server::read::search::ids_of(&page), vec![id]);

    let text = memo(&graph, json!({ "text": "Hello" })).await;
    let owner = person(&graph, "Ann").await;
    one(&graph, || WriteOp::Patch {
        id: text,
        field: "person".into(),
        expect_rev: None,
        patch: serde_json::from_value::<FieldPatch>(json!({ "set": { "_id": owner.to_string() } })).unwrap(),
    })
    .await
    .unwrap();
    let (_, refs) = http(&app, "GET", &format!("/objects/{owner}/_referrers"), Value::Null).await;
    assert_eq!(refs["items"][0]["id"], json!(text.to_string()), "{refs}");

    let (status, found) = http(&app, "QUERY", &format!("/plugins/{}/objects/Memo", path(TP)), json!({ "filter": { "key": "text", "eq": "hello" } })).await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(found["items"][0]["summary"], "Hello", "the plugin's summary names the memo: {found}");
    assert_eq!(page["items"][0]["summary"], "Memo at AB12", "a memo with only a grid reference is summarized by it: {page}");
}

// ---------------------------------------------------------------------
// Hooks
// ---------------------------------------------------------------------

#[tokio::test]
#[ignore = "needs Neo4j and the test plugin's WASM"]
async fn before_hooks_may_change_or_refuse_but_not_write() {
    let (graph, app) = fresh().await;
    install(&app, common::tp()).await;
    let id = memo(&graph, json!({ "text": "shout" })).await;
    assert_eq!(get(&app, id, json!(["text"])).await["text"], "SHOUT");

    let e = create_in(&graph, TP, "Memo", json!({ "text": "refuse" })).await.unwrap_err();
    assert!(matches!(&e, WriteError::Refused { message, .. } if message.contains("may not say")), "{e:?}");

    let e = create_in(&graph, TP, "Memo", json!({ "text": "create in before" })).await.unwrap_err();
    assert!(matches!(e, WriteError::PluginFailed { .. }), "a before hook can't write: {e:?}");
    assert_eq!(memos_saying(&graph, "sneaky").await, 0);

    let e = create_in(&graph, TP, "Memo", json!({ "text": "smuggle" })).await.unwrap_err();
    assert!(matches!(e, WriteError::Forbidden(_) | WriteError::Refused { .. }), "a hook can't add records it may not write: {e:?}");
    assert_eq!(memos_saying(&graph, "smuggle").await, 0);
}

#[tokio::test]
#[ignore = "needs Neo4j and the test plugin's WASM"]
async fn after_hooks_run_in_the_same_transaction() {
    let (graph, app) = fresh().await;
    install(&app, common::tp()).await;
    let id = memo(&graph, json!({ "text": "plain" })).await;
    let (status, out) = call(&app, TP, "touch", json!({ "memo": id.to_string() })).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    let v = get(&app, id, json!(["count", "text"])).await;
    assert_eq!(v["count"], 1);
    assert_eq!(v["text"], "touched", "the after hook on count ran: {v}");
    let (_, history) = http(&app, "GET", &format!("/objects/{id}/_history"), Value::Null).await;
    assert!(history.to_string().contains(TP), "the history says the plugin did it: {history}");
}

#[tokio::test]
#[ignore = "needs Neo4j and the test plugin's WASM"]
async fn two_plugins_hooking_each_other_stop() {
    let (graph, app) = fresh().await;
    install(&app, common::tp()).await;
    install(&app, common::tq()).await;
    create_in(&graph, TQ, "Memo", json!({ "text": "start" })).await.unwrap();
    assert_eq!(memos_saying(&graph, &format!("saw {TQ}")).await, 1, "the first plugin saw the second's memo");
    let total = count(&graph, "MATCH (n:Obj {_root: true}) WHERE n.text STARTS WITH 'saw ' RETURN count(n) AS c").await;
    assert!(total <= 2, "the chain stopped instead of looping: {total}");
}

// ---------------------------------------------------------------------
// Capabilities and the imports each export may use
// ---------------------------------------------------------------------

#[tokio::test]
#[ignore = "needs Neo4j and the test plugin's WASM"]
async fn a_plugin_reads_only_what_it_was_allowed() {
    let (graph, app) = fresh().await;
    install(&app, common::tp()).await;
    let ann = person(&graph, "Ann Smith").await;
    let (status, out) = probe(&app, "read", ann).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert!(out.to_string().contains("Ann Smith"), "{out}");

    let (status, out) = probe(&app, "unroll", ann).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "events weren't granted: {out}");

    let (status, out) = probe(&app, "lock", ann).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "a query function can't lock: {out}");
    assert_eq!(code(&out), "plugin_failed");

    let (status, out) = probe(&app, "call", ann).await;
    assert!(status.is_client_error() || status == StatusCode::BAD_GATEWAY, "no call capability: {status} {out}");
}

#[tokio::test]
#[ignore = "needs Neo4j and the test plugin's WASM"]
async fn a_plugin_writes_only_its_own_records() {
    let (graph, app) = fresh().await;
    install(&app, common::tp()).await;
    let (status, out) = act(&app, "nest-foreign", "").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "gx names aren't the plugin's to write: {out}");
    assert_eq!(memos_saying(&graph, "nested").await, 0);

    let ann = person(&graph, "Ann").await;
    let (status, out) = act(&app, "delete", ann).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{out}");
    assert_eq!(count(&graph, &format!("MATCH (n:Obj {{_id: '{ann}'}}) RETURN count(n) AS c")).await, 1);

    let a = memo(&graph, json!({ "text": "a", "tags": [ { "label": "x" } ] })).await;
    let b = memo(&graph, json!({ "text": "b" })).await;
    let (status, out) = act(&app, "relink", format!("{a} {b}")).await;
    assert_eq!(status, StatusCode::OK, "relinking its own records: {out}");
    let (status, out) = act(&app, "log", "").await;
    assert_eq!(status, StatusCode::OK, "{out}");
}

// ---------------------------------------------------------------------
// Limits
// ---------------------------------------------------------------------

#[tokio::test]
#[ignore = "needs Neo4j and the test plugin's WASM"]
async fn a_runaway_plugin_is_stopped_and_its_writes_undone() {
    let (graph, app) = fresh().await;
    install(&app, common::tp()).await;
    let (status, out) = act(&app, "spin-after-write", "").await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{out}");
    assert_eq!(code(&out), "plugin_failed");
    assert_eq!(memos_saying(&graph, "never kept").await, 0);
    let (status, out) = act(&app, "log", "").await;
    assert_eq!(status, StatusCode::OK, "the plugin still works afterwards: {out}");
}

#[tokio::test]
#[ignore = "needs Neo4j and the test plugin's WASM"]
async fn waiting_for_a_lock_doesnt_count_against_the_plugin() {
    let (graph, app) = fresh().await;
    install(&app, common::tp()).await;
    let id = memo(&graph, json!({ "text": "held" })).await;
    let holder = {
        let graph = graph.clone();
        tokio::spawn(async move {
            write::transact(&graph, TxnSpec::user(Principal::local()), |ctx: &Ctx| {
                Box::pin(async move {
                    let patch = serde_json::from_value::<FieldPatch>(json!({ "set": "holding" })).unwrap();
                    let r = write::apply(ctx, WriteOp::Patch { id, field: "text".into(), expect_rev: None, patch }).await?;
                    tokio::time::sleep(Duration::from_secs(6)).await;
                    Ok(r)
                })
            })
            .await
        })
    };
    tokio::time::sleep(Duration::from_millis(500)).await;
    let (status, out) = act(&app, "wait-lock", id).await;
    holder.await.unwrap().unwrap();
    assert_eq!(status, StatusCode::OK, "six seconds waiting on the database isn't the plugin's time: {out}");
    assert_eq!(get(&app, id, json!(["text"])).await["text"], "waited");
}

#[tokio::test]
#[ignore = "needs Neo4j and the test plugin's WASM"]
async fn the_plugins_clock_is_the_requests() {
    let (_graph, app) = fresh().await;
    install(&app, common::tp()).await;
    let before = chrono::Utc::now().timestamp_millis();
    let (status, out) = probe(&app, "clock", "").await;
    let after = chrono::Utc::now().timestamp_millis();
    assert_eq!(status, StatusCode::OK, "{out}");
    let now = out["result"]["nowMs"].as_i64().unwrap();
    assert!(before <= now && now <= after, "{out}");
    assert_eq!(out["result"]["wasi"], out["result"]["nowMs"]);
}

// ---------------------------------------------------------------------
// Migrations
// ---------------------------------------------------------------------

fn two() -> Vec<u8> {
    common::package(
        |m| format!("{}\n[migrations]\nfrom = [\"^1\"]\n", m.replace("version = \"1.0.0\"", "version = \"2.0.0\"")),
        |s| s.replace("    text: host::string opt,", "    title: host::string,\n    text: host::string opt,"),
    )
}

#[tokio::test]
#[ignore = "needs Neo4j and the test plugin's WASM"]
async fn a_new_major_version_migrates_records_one_by_one() {
    let (graph, app) = fresh().await;
    let first = install(&app, common::tp()).await;
    let old = first["scheme"].as_i64().unwrap();
    let mut ids = Vec::new();
    for i in 0..100 {
        let text = if i == 50 { "fail".to_string() } else { format!("memo {i}") };
        ids.push(memo(&graph, json!({ "text": text })).await);
    }
    let ann = person(&graph, "Ann").await;
    let ann_name: String = {
        let mut rows = graph
            .execute(neo4rs::query("MATCH (:Obj {_id: $id})-[:HAS_VALUE {name: 'names'}]->(n:Obj) RETURN n._id AS c").param("id", ann.to_string()))
            .await
            .unwrap();
        rows.next().await.unwrap().unwrap().get::<String>("c").unwrap()
    };
    let thief = memo(&graph, json!({ "text": format!("steal {ann_name}") })).await;

    let second = install(&app, two()).await;
    assert_ne!(second["scheme"].as_i64(), Some(old));
    assert_eq!(get(&app, ids[0], json!(["text"])).await["text"], "memo 0", "old records still read before migrating");

    let (_, overview) = http(&app, "GET", "/migrations", Value::Null).await;
    assert!(overview.to_string().contains("Memo"), "{overview}");

    let (status, out) = http(&app, "POST", &format!("/objects/{thief}/_migrate"), json!({})).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "a migration can't take another record's parts: {out}");

    let (status, out) = http(&app, "POST", &format!("/migrations/{}/Memo/run?from={old}", path(TP)), json!({})).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{out}");
    let job = out["job"].as_str().unwrap().to_string();
    let done = wait_for(&app, &format!("/migrations/jobs/{job}"), |v| v["state"] == "done").await;
    let failures = done["failures"].as_array().unwrap();
    assert_eq!(failures.len(), 2, "the memo that says fail, and the thief: {done}");
    assert!(failures.iter().any(|f| f["_id"] == json!(ids[50])), "{done}");
    assert_eq!(get(&app, ids[0], json!(["title"])).await["title"], "memo 0");
    let behind = format!("MATCH (n:Obj {{_root: true, _plugin: '{TP}', _entity: 'Memo', _scheme: {old}}}) RETURN collect(n._id) AS c");
    let mut rows = graph.execute(neo4rs::query(&behind)).await.unwrap();
    let mut left: Vec<String> = rows.next().await.unwrap().unwrap().get("c").unwrap();
    left.sort();
    let mut expected = vec![ids[50].to_string(), thief.to_string()];
    expected.sort();
    assert_eq!(left, expected, "only the two that failed are left on the old schema");
}

// ---------------------------------------------------------------------
// Imports
// ---------------------------------------------------------------------

async fn upload(app: &axum::Router, bytes: Vec<u8>) -> String {
    let req = Request::builder().method(Method::POST).uri("/blobs").body(Body::from(bytes)).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let j: Value = serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    j["hash"].as_str().unwrap().to_string()
}

/// Which of the 20,000 imported memos are missing, and whether they exist
/// without this import's tag, for when the count comes up short.
async fn missing_imports(graph: &Graph, import: &str) -> String {
    let mut rows = graph
        .execute(neo4rs::query("MATCH (n:Obj {_root: true}) WHERE n.key STARTS WITH 'imp-' RETURN n.key AS k, n._import AS i"))
        .await
        .unwrap();
    let mut tagged = std::collections::HashSet::new();
    let mut untagged = std::collections::HashSet::new();
    while let Some(r) = rows.next().await.unwrap() {
        let k: String = r.get("k").unwrap();
        let n: usize = k.trim_start_matches("imp-").parse().unwrap();
        if r.get::<Option<String>>("i").unwrap().as_deref() == Some(import) {
            tagged.insert(n);
        } else {
            untagged.insert(n);
        }
    }
    let missing: Vec<usize> = (0..20_000).filter(|n| !tagged.contains(n)).collect();
    let untagged_missing = missing.iter().filter(|n| untagged.contains(n)).count();
    format!(
        "{} memos missing from the import (first {:?}, last {:?}); {} of them exist without its tag",
        missing.len(),
        missing.first(),
        missing.last(),
        untagged_missing
    )
}

#[tokio::test]
#[ignore = "needs Neo4j and the test plugin's WASM"]
async fn a_large_import_resumes_and_undoes() {
    let (graph, app) = fresh().await;
    install(&app, common::tp()).await;
    let items: Vec<Value> = (0..20_000)
        .map(|i| {
            let mut v = json!({ "key": format!("imp-{i}"), "text": format!("imported {i}") });
            if i == 10_250 {
                v["failUnless"] = json!("late");
            }
            v
        })
        .collect();
    let hash = upload(&app, serde_json::to_vec(&items).unwrap()).await;
    let (status, out) = http(&app, "POST", &format!("/imports/{}/importMemos", path(TP)), json!({ "input": hash })).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{out}");
    let id = out["import"].as_str().unwrap().to_string();
    let uri = format!("/imports/{id}");
    let started = Instant::now();

    let long = Duration::from_secs(1800);
    let stopped = wait_up_to(&app, &uri, long, |v| v["state"] != "running").await;
    let secs = started.elapsed().as_secs_f64();
    println!("imported {} records in {secs:.0} seconds, {:.0} a second", stopped["created"], stopped["created"].as_f64().unwrap_or(0.0) / secs);
    assert_eq!(stopped["state"], "failed", "{stopped}");
    assert_eq!(stopped["created"], 10_000, "whole chunks were kept: {stopped}");
    assert!(stopped["error"].as_str().unwrap_or_default().contains("late"), "{stopped}");

    memo(&graph, json!({ "key": "late", "text": "made by hand" })).await;
    let (status, out) = http(&app, "POST", &format!("/imports/{id}/resume"), json!({})).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    let done = wait_up_to(&app, &uri, long, |v| v["state"] != "running").await;
    assert_eq!(done["state"], "done", "{done}");
    if done["created"] != 20_000 {
        println!("{}", missing_imports(&graph, &id).await);
    }
    assert_eq!(done["created"], 20_000, "{done}");
    assert_eq!(count(&graph, "MATCH (n:Obj {_root: true}) WHERE n.key STARTS WITH 'imp-' RETURN count(n) AS c").await, 20_000);

    let (status, out) = http(&app, "DELETE", &uri, Value::Null).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{out}");
    let gone = wait_up_to(&app, &uri, long, |v| v["state"] != "deleting").await;
    assert_eq!(gone["state"], "deleted", "{gone}");
    assert_eq!(count(&graph, "MATCH (n:Obj {_root: true}) WHERE n.key STARTS WITH 'imp-' RETURN count(n) AS c").await, 0);
    assert_eq!(memos_saying(&graph, "made by hand").await, 1, "records the import didn't make stay");
}

// ---------------------------------------------------------------------
// Uninstalling
// ---------------------------------------------------------------------

#[tokio::test]
#[ignore = "needs Neo4j and the test plugin's WASM"]
async fn uninstalling_with_records_needs_purge() {
    let (graph, app) = fresh().await;
    install(&app, common::tp()).await;
    memo(&graph, json!({ "text": "keep me" })).await;
    let (status, out) = http(&app, "DELETE", &format!("/plugins/{}", path(TP)), Value::Null).await;
    assert_eq!(status, StatusCode::CONFLICT, "{out}");
    let (status, out) = http(&app, "DELETE", &format!("/plugins/{}?purge=true", path(TP)), Value::Null).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{out}");
    wait_for(&app, &format!("/plugins/{}/uninstall", path(TP)), |v| v["state"] == "done").await;
    assert_eq!(memos_saying(&graph, "keep me").await, 0);
    assert_eq!(count(&graph, &format!("MATCH (r:PluginRelease {{id: '{TP}'}}) RETURN count(r) AS c")).await, 0);
}