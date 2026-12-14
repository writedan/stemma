/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Phase 5's acceptance tests: stemma-default's summaries, attribution
//! hook, `merge` and `suggestMatches`, against a real Neo4j 5 and the
//! plugin's own WASM (built by `common::default_plugin_dir`).
//!
//! They are `#[ignore]`d. Each one empties the database first, so run them
//! one at a time:
//!
//! ```sh
//! cd backend
//! docker compose up -d --wait
//! rustup target add wasm32-wasip2
//! cargo test --workspace --test default_plugin -- --ignored --test-threads=1
//! ```

mod common;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use neo4rs::{ConfigBuilder, Graph};
use serde_json::{json, Value};
use std::sync::Arc;
use stemma_server::plugins::runtime::{calls, Access, Session};
use stemma_server::plugins::{lifecycle, package};
use stemma_server::schema::PluginId;
use stemma_server::write::{self, Ctx, FieldPatch, ObjId, Origin, Principal, TxnSpec, WriteError, WriteOp, WriteResult};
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
        std::env::set_var("STEMMA_DEFAULT_PLUGINS", common::default_plugin_dir());
        std::env::set_var("STEMMA_BLOB_DIR", std::env::temp_dir().join(format!("stemma-default-blobs-{}", std::process::id())));
    }
    stemma_server::init(&graph).await.unwrap();
    let app = stemma_server::router(Arc::new(graph.clone()));
    (graph, app)
}

async fn http(app: &axum::Router, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(Method::from_bytes(method.as_bytes()).unwrap())
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn in_txn(graph: &Graph, spec: TxnSpec, op: impl Fn() -> WriteOp + Send + Sync) -> Result<WriteResult, WriteError> {
    write::transact(graph, spec, |ctx: &Ctx| {
        let op = op();
        Box::pin(async move { write::apply(ctx, op).await })
    })
    .await
}

async fn one(graph: &Graph, op: impl Fn() -> WriteOp + Send + Sync) -> Result<WriteResult, WriteError> {
    in_txn(graph, TxnSpec::user(Principal::local()), op).await
}

async fn create(graph: &Graph, entity: &str, payload: Value) -> ObjId {
    let entity = entity.to_string();
    one(graph, || WriteOp::Create { plugin: PluginId::new(SD), entity: entity.clone(), payload: payload.clone() })
        .await
        .unwrap_or_else(|e| panic!("creating a {entity} failed: {e}"))
        .id
}

async fn patch(graph: &Graph, id: impl ToString, field: &str, p: Value) {
    let id: ObjId = id.to_string().parse().unwrap();
    let p: FieldPatch = serde_json::from_value(p).unwrap();
    one(graph, || WriteOp::Patch { id, field: field.to_string(), expect_rev: None, patch: p.clone() })
        .await
        .unwrap_or_else(|e| panic!("patching {field} failed: {e}"));
}

fn name(text: &str) -> Value {
    json!({ "conclusion": {}, "nameForms": [ { "fullText": text } ] })
}

fn born(when: &str) -> Value {
    json!({ "conclusion": {}, "type": "Birth", "date": { "value": { "$input": when } } })
}

async fn person(graph: &Graph, names: &[&str], births: &[&str]) -> ObjId {
    create(
        graph,
        "Person",
        json!({
            "subject": { "conclusion": {} },
            "names": names.iter().map(|n| name(n)).collect::<Vec<_>>(),
            "facts": births.iter().map(|b| born(b)).collect::<Vec<_>>(),
        }),
    )
    .await
}

async fn get(app: &axum::Router, id: impl ToString, fields: Value) -> Value {
    let id = id.to_string();
    let (status, v) = http(app, "QUERY", &format!("/objects/{id}"), fields).await;
    assert_eq!(status, StatusCode::OK, "QUERY {id}: {v}");
    v
}

async fn count(graph: &Graph, cypher: &str) -> i64 {
    let mut rows = graph.execute(neo4rs::query(cypher)).await.expect(cypher);
    let row = rows.next().await.unwrap().unwrap();
    row.get::<i64>("c").unwrap()
}

async fn agents(graph: &Graph) -> i64 {
    count(graph, "MATCH (n:Obj:`github.com/writedan/stemma-default::Agent`) RETURN count(n) AS c").await
}

async fn attributions(graph: &Graph) -> i64 {
    count(graph, "MATCH (n:Obj:`github.com/writedan/stemma-default::Attribution`) RETURN count(n) AS c").await
}

fn attribution() -> Value {
    json!({ "field": "attribution", "select": ["created", "modified", { "field": "creator", "select": [] }, { "field": "contributor", "select": [] }] })
}

fn on_subject() -> Value {
    json!({ "field": "subject", "select": [ { "field": "conclusion", "select": [attribution()] } ] })
}

fn on_conclusion() -> Value {
    json!({ "field": "conclusion", "select": [attribution()] })
}

fn stamp_of_person(p: &Value) -> &Value {
    &p["subject"]["conclusion"]["attribution"]
}

fn ids(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|i| i["_id"].as_str().map(str::to_string)).collect()).unwrap_or_default()
}

fn edge_ids(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|i| i["edge"]["_id"].as_str().map(str::to_string)).collect()).unwrap_or_default()
}

async fn search(app: &axum::Router, entity: &str, filter: Value) -> Value {
    let (status, v) = http(app, "QUERY", &format!("/plugins/{}/objects/{entity}", path(SD)), json!({ "filter": filter })).await;
    assert_eq!(status, StatusCode::OK, "search {entity}: {v}");
    v
}

async fn call(app: &axum::Router, name: &str, args: Value) -> (StatusCode, Value) {
    http(app, "POST", &format!("/functions/{}/{name}", path(SD)), json!({ "args": args })).await
}

#[tokio::test]
#[ignore = "needs stemma-default's WASM"]
async fn summaries_run_in_the_plugin() {
    unsafe {
        std::env::set_var("STEMMA_BLOB_DIR", std::env::temp_dir().join(format!("stemma-default-runtime-blobs-{}", std::process::id())));
    }
    let bytes = package::pack_dir(&common::default_plugin_dir()).unwrap();
    let pkg = package::read(&bytes).unwrap();
    let stored = stemma_server::blobs::put_bytes(bytes).await.unwrap();
    let r = Arc::new(lifecycle::release_from(&pkg, &stored.hash));
    let s = Session::new();
    let objs = vec![
        json!({ "type": "Birth", "date": { "value": "+1900-03-21" }, "place": { "summary": "Boston" } }).to_string(),
        json!({}).to_string(),
    ];
    let out = calls::summarize(&r, &s, Access::None, "Event", objs, "en").await.unwrap();
    assert_eq!(out[0], Ok("Birth, 21 March 1900, Boston".to_string()));
    assert!(out[1].is_err());
    let person = json!({ "names": [ { "nameForms": [ { "fullText": "John Smith" } ] } ] }).to_string();
    let out = calls::summarize(&r, &s, Access::None, "Person", vec![person], "en").await.unwrap();
    assert_eq!(out[0], Ok("John Smith".to_string()));
}

#[tokio::test]
#[ignore = "needs Neo4j 5 and stemma-default's WASM"]
async fn records_are_labelled_by_their_summaries() {
    let (graph, app) = fresh().await;
    let boston = create(&graph, "Place", json!({ "subject": { "conclusion": {} }, "names": [ { "value": "Boston" } ] })).await;
    let ev = create(
        &graph,
        "Event",
        json!({ "subject": { "conclusion": {} }, "type": "Birth", "date": { "value": "+1900-03-21" }, "place": { "_id": boston.to_string() } }),
    )
    .await;
    let p = person(&graph, &["John Smith"], &[]).await;

    let v = get(&app, ev, json!(["place"])).await;
    assert_eq!(v["place"]["summary"], json!("Boston"));
    let found = search(&app, "Event", json!({ "key": "type", "eq": "Birth" })).await;
    assert_eq!(found["items"][0]["summary"], json!("Birth, 21 March 1900, Boston"), "{found}");
    let found = search(&app, "Person", json!({ "key": "name", "eq": "john smith" })).await;
    assert_eq!(found["items"][0]["_id"], json!(p.to_string()));
    assert_eq!(found["items"][0]["summary"], json!("John Smith"));
    let found = search(&app, "Agent", json!({ "key": "name", "eq": "local" })).await;
    assert_eq!(found["items"][0]["summary"], json!("local"), "the person making changes is labelled by name: {found}");
}

#[tokio::test]
#[ignore = "needs Neo4j 5 and stemma-default's WASM"]
async fn a_new_person_and_each_of_its_names_are_stamped_once() {
    let (graph, app) = fresh().await;
    let p = person(&graph, &["Ann", "Annie", "Anna"], &[]).await;
    assert_eq!(agents(&graph).await, 1);
    assert_eq!(attributions(&graph).await, 4, "one for the person and one for each name");

    let v = get(&app, p, json!([on_subject(), { "field": "names", "select": [on_conclusion()] }])).await;
    let agent = stamp_of_person(&v)["creator"]["_id"].clone();
    assert!(agent.is_string(), "{v}");
    for stamp in std::iter::once(stamp_of_person(&v)).chain(v["names"].as_array().unwrap().iter().map(|n| &n["conclusion"]["attribution"])) {
        assert!(stamp["created"].is_i64(), "{stamp}");
        assert!(stamp["modified"].is_i64(), "{stamp}");
        assert_eq!(stamp["creator"]["_id"], agent);
        assert_eq!(stamp["contributor"]["_id"], agent);
        assert_eq!(stamp["_rev"], json!(1), "written once: {stamp}");
    }
}

#[tokio::test]
#[ignore = "needs Neo4j 5 and stemma-default's WASM"]
async fn a_name_form_edit_stamps_the_name_not_the_person() {
    let (graph, app) = fresh().await;
    let p = person(&graph, &["Jon"], &[]).await;
    let sel = json!([on_subject(), { "field": "names", "select": [on_conclusion(), { "field": "nameForms", "select": ["fullText"] }] }]);
    let before = get(&app, p, sel.clone()).await;
    let form = before["names"][0]["nameForms"][0]["_id"].as_str().unwrap().to_string();
    patch(&graph, &form, "fullText", json!({ "set": "John" })).await;
    let after = get(&app, p, sel).await;
    assert_eq!(stamp_of_person(&after)["_rev"], stamp_of_person(&before)["_rev"], "the person isn't touched");
    let (b, a) = (&before["names"][0]["conclusion"]["attribution"], &after["names"][0]["conclusion"]["attribution"]);
    assert_eq!(a["_rev"].as_i64().unwrap(), b["_rev"].as_i64().unwrap() + 1, "the name is stamped");
    assert_eq!(a["created"], b["created"]);
}

#[tokio::test]
#[ignore = "needs Neo4j 5 and stemma-default's WASM"]
async fn adding_a_name_stamps_the_person_and_creates_the_names_stamp() {
    let (graph, app) = fresh().await;
    let p = person(&graph, &["Jon"], &[]).await;
    let sel = json!([on_subject(), { "field": "names", "select": [on_conclusion()] }]);
    let before = get(&app, p, sel.clone()).await;
    patch(&graph, p, "names", json!({ "add": [ name("Johnny") ] })).await;
    let after = get(&app, p, sel).await;
    assert_eq!(stamp_of_person(&after)["_rev"].as_i64().unwrap(), stamp_of_person(&before)["_rev"].as_i64().unwrap() + 1);
    let new = &after["names"][1]["conclusion"]["attribution"];
    assert!(new["created"].is_i64() && new["creator"]["_id"].is_string(), "{after}");
    assert_eq!(after["names"][0]["conclusion"]["attribution"]["_rev"], before["names"][0]["conclusion"]["attribution"]["_rev"]);
}

#[tokio::test]
#[ignore = "needs Neo4j 5 and stemma-default's WASM"]
async fn removing_a_fact_stamps_the_person() {
    let (graph, app) = fresh().await;
    let p = person(&graph, &["Jon"], &["1855"]).await;
    let before = get(&app, p, json!([on_subject(), { "field": "facts", "select": [] }])).await;
    let fact = before["facts"][0]["_id"].as_str().unwrap().to_string();
    patch(&graph, p, "facts", json!({ "remove": [ { "_id": fact } ] })).await;
    let after = get(&app, p, json!([on_subject()])).await;
    assert_eq!(stamp_of_person(&after)["_rev"].as_i64().unwrap(), stamp_of_person(&before)["_rev"].as_i64().unwrap() + 1);
}

#[tokio::test]
#[ignore = "needs Neo4j 5 and stemma-default's WASM"]
async fn an_event_role_edit_stamps_the_role() {
    let (graph, app) = fresh().await;
    let ev = create(&graph, "Event", json!({ "subject": { "conclusion": {} }, "type": "Birth" })).await;
    let p = create(
        &graph,
        "Person",
        json!({ "subject": { "conclusion": {} }, "events": [ { "edge": { "conclusion": {}, "type": "Principal", "details": { "value": "the baby" } }, "target": { "_id": ev.to_string() } } ] }),
    )
    .await;
    let sel = json!([on_subject(), { "field": "events", "select": [], "edge": [on_conclusion(), { "field": "details", "select": ["value"] }] }]);
    let before = get(&app, p, sel.clone()).await;
    let role = &before["events"][0]["edge"];
    assert!(role["conclusion"]["attribution"]["created"].is_i64(), "a new role is stamped: {before}");
    let details = role["details"]["_id"].as_str().unwrap().to_string();
    patch(&graph, &details, "value", json!({ "set": "the first child" })).await;
    let after = get(&app, p, sel).await;
    let (b, a) = (&role["conclusion"]["attribution"], &after["events"][0]["edge"]["conclusion"]["attribution"]);
    assert_eq!(a["_rev"].as_i64().unwrap(), b["_rev"].as_i64().unwrap() + 1);
    assert_eq!(stamp_of_person(&after)["_rev"], stamp_of_person(&before)["_rev"]);
}

#[tokio::test]
#[ignore = "needs Neo4j 5 and stemma-default's WASM"]
async fn imported_attribution_is_untouched() {
    let (graph, app) = fresh().await;
    let spec = TxnSpec { origin: Origin::Import, import: Some(uuid::Uuid::now_v7()), ..TxnSpec::user(Principal::local()) };
    let payload = json!({ "subject": { "conclusion": { "attribution": { "created": 5, "modified": 6 } } }, "names": [ name("Old Record") ] });
    let p = in_txn(&graph, spec, || WriteOp::Create { plugin: PluginId::new(SD), entity: "Person".into(), payload: payload.clone() }).await.unwrap().id;
    let v = get(&app, p, json!([on_subject()])).await;
    assert_eq!(stamp_of_person(&v)["created"], json!(5));
    assert_eq!(stamp_of_person(&v)["modified"], json!(6));
    assert!(stamp_of_person(&v)["creator"].is_null());
    assert_eq!(agents(&graph).await, 0);
}

#[tokio::test]
#[ignore = "needs Neo4j 5 and stemma-default's WASM"]
async fn concurrent_first_edits_make_one_agent() {
    let (graph, _app) = fresh().await;
    let barrier = Arc::new(tokio::sync::Barrier::new(4));
    let mut tasks = Vec::new();
    for i in 0..4 {
        let (graph, barrier) = (graph.clone(), barrier.clone());
        tasks.push(tokio::spawn(async move {
            barrier.wait().await;
            person(&graph, &[&format!("Person {i}")], &[]).await
        }));
    }
    for t in tasks {
        t.await.unwrap();
    }
    assert_eq!(agents(&graph).await, 1);
}

#[tokio::test]
#[ignore = "needs Neo4j 5 and stemma-default's WASM"]
async fn merge_moves_everything_to_a_and_removes_b() {
    let (graph, app) = fresh().await;
    let src = create(&graph, "Source", json!({ "titles": [ { "value": "1900 Census" } ] })).await;
    let art = create(&graph, "Artifact", json!({ "type": "Document" })).await;
    let ev = create(&graph, "Event", json!({ "subject": { "conclusion": {} }, "type": "Baptism" })).await;
    let grp = create(&graph, "Group", json!({ "subject": { "conclusion": {} }, "names": [ { "value": "St Mary's" } ] })).await;
    let a = person(&graph, &["John Smith"], &[]).await;
    let c = person(&graph, &["Mary Smith"], &[]).await;
    let b = create(
        &graph,
        "Person",
        json!({
            "subject": {
                "identifiers": [ { "value": "urn:test:b-one" } ],
                "conclusion": {
                    "confidence": "High",
                    "sources": [ { "source": { "_id": src.to_string() } } ],
                    "notes": [ { "text": "Found in the parish book" } ],
                    "analyses": [ { "_id": art.to_string() } ]
                }
            },
            "names": [ name("J. Smith"), name("Johnny Smith") ],
            "facts": [ born("1855") ],
            "events": [ { "edge": { "conclusion": {}, "type": "Principal" }, "target": { "_id": ev.to_string() } } ],
            "roles": [ { "edge": { "conclusion": {} }, "target": { "_id": grp.to_string() } } ]
        }),
    )
    .await;
    let rel = create(
        &graph,
        "Relationship",
        json!({ "subject": { "conclusion": {} }, "type": "Couple", "person1": { "_id": b.to_string() }, "person2": { "_id": c.to_string() } }),
    )
    .await;
    let agent = create(&graph, "Agent", json!({ "names": [ { "value": "A researcher" } ], "person": { "_id": b.to_string() } })).await;

    let sel = json!([
        { "field": "names", "select": [] },
        { "field": "facts", "select": [] },
        { "field": "events", "select": [], "edge": [] },
        { "field": "roles", "select": [], "edge": [] },
        { "field": "subject", "select": [
            { "field": "identifiers", "select": ["value", "type"] },
            { "field": "conclusion", "select": ["confidence", { "field": "sources", "select": [] }, { "field": "notes", "select": [] }, { "field": "analyses", "select": [] }] }
        ] }
    ]);
    let old = get(&app, b, sel.clone()).await;

    let (status, out) = call(&app, "merge", json!({ "a": a.to_string(), "b": b.to_string() })).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(out["result"], json!(a.to_string()));

    let (status, _) = http(&app, "QUERY", &format!("/objects/{b}"), json!([])).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "b is gone");

    let now = get(&app, a, sel).await;
    let has_all = |field: &str, f: fn(&Value) -> Vec<String>| {
        let (was, is) = (f(&old[field]), f(&now[field]));
        assert!(!was.is_empty(), "b had {field}");
        assert!(was.iter().all(|i| is.contains(i)), "{field}: {was:?} should all be in {is:?}");
    };
    has_all("names", ids);
    has_all("facts", ids);
    has_all("events", edge_ids);
    has_all("roles", edge_ids);
    let (oc, nc) = (&old["subject"]["conclusion"], &now["subject"]["conclusion"]);
    for field in ["sources", "notes", "analyses"] {
        let (was, is) = (ids(&oc[field]), ids(&nc[field]));
        assert!(!was.is_empty() && was.iter().all(|i| is.contains(i)), "{field}: {was:?} should all be in {is:?}");
    }
    assert_eq!(nc["confidence"], json!("High"), "a had no confidence, so b's is kept");

    let moved = now["subject"]["identifiers"].as_array().unwrap().iter().find(|i| i["value"] == json!("urn:test:b-one")).expect("b's identifier is on a");
    assert_eq!(moved["type"], json!("Deprecated"));
    let (status, found) = http(&app, "QUERY", &format!("/plugins/{}/objects/Person/{}", path(SD), "urn%3Atest%3Ab-one"), json!([])).await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(found["_id"], json!(a.to_string()), "b's identifier finds a");

    assert_eq!(get(&app, rel, json!([{ "field": "person1", "select": [] }])).await["person1"]["_id"], json!(a.to_string()));
    assert_eq!(get(&app, agent, json!([{ "field": "person", "select": [] }])).await["person"]["_id"], json!(a.to_string()));
    let left = count(&graph, &format!("MATCH (n {{_id: '{b}'}}) RETURN count(n) AS c")).await;
    assert_eq!(left, 0);
}

#[tokio::test]
#[ignore = "needs Neo4j 5 and stemma-default's WASM"]
async fn a_person_cant_be_merged_with_himself() {
    let (graph, app) = fresh().await;
    let a = person(&graph, &["John Smith"], &[]).await;
    let (status, out) = call(&app, "merge", json!({ "a": a.to_string(), "b": a.to_string() })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{out}");
    get(&app, a, json!([])).await;
}

#[tokio::test]
#[ignore = "needs Neo4j 5 and stemma-default's WASM"]
async fn possible_duplicates_share_a_name_and_rank_by_dates() {
    let (graph, app) = fresh().await;
    let p = person(&graph, &["John Smith"], &["1855"]).await;
    let close = person(&graph, &["JOHN SMITH"], &["about 1856"]).await;
    let far = person(&graph, &["John Smith"], &["1920"]).await;
    person(&graph, &["Mary Jones"], &["1855"]).await;
    let (status, out) = call(&app, "suggestMatches", json!({ "person": p.to_string() })).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    let got: Vec<String> = ids(&out["result"]);
    assert_eq!(got, [close.to_string(), far.to_string()], "{out}");
    assert_eq!(out["result"][0]["reasons"], json!(["Has the same name", "Was born about the same time"]));
}
