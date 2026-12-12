/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Phase 3's acceptance tests: reading, searching and files, against a real
//! Neo4j 5, through the HTTP routes.
//!
//! They are `#[ignore]`d. Each one empties the database first, so run them
//! one at a time:
//!
//! ```sh
//! cd backend
//! docker compose up -d --wait
//! cargo test -p stemma-server --test read_api -- --ignored --test-threads=1
//! ```

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use neo4rs::{ConfigBuilder, Graph};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use stemma_server::blobs;
use stemma_server::schema::PluginId;
use stemma_server::write::{self, Ctx, FieldPatch, ObjId, Principal, TxnSpec, WriteError, WriteOp, WriteResult};
use tokio::sync::Barrier;
use tower::ServiceExt;

const GX: &str = "github.com/writedan/stemma-gedcomx";
const GX_PATH: &str = "github.com%2Fwritedan%2Fstemma-gedcomx";

fn blob_dir() -> PathBuf {
    std::env::temp_dir().join(format!("stemma-read-api-blobs-{}", std::process::id()))
}

async fn fresh() -> Graph {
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
        std::env::set_var("STEMMA_DEFAULT_PLUGINS", concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/gedcomx"));
        std::env::set_var("STEMMA_BLOB_DIR", blob_dir());
    }
    stemma_server::init(&graph).await.unwrap();
    graph
}

fn gx() -> PluginId {
    PluginId::new(GX)
}

async fn one(graph: &Graph, op: impl Fn() -> WriteOp + Send + Sync) -> Result<WriteResult, WriteError> {
    write::transact(graph, TxnSpec::user(Principal::local()), |ctx: &Ctx| {
        let op = op();
        Box::pin(async move { write::apply(ctx, op).await })
    })
    .await
}

async fn create(graph: &Graph, entity: &str, payload: Value) -> ObjId {
    let entity = entity.to_string();
    one(graph, || WriteOp::Create { plugin: gx(), entity: entity.clone(), payload: payload.clone() })
        .await
        .unwrap_or_else(|e| panic!("creating a {entity} failed: {e}"))
        .id
}

fn patch_op(id: ObjId, field: &str, p: Value) -> WriteOp {
    let patch: FieldPatch = serde_json::from_value(p).unwrap();
    WriteOp::Patch { id, field: field.to_string(), expect_rev: None, patch }
}

fn person(names: &[(&str, Option<&str>)], births: &[&str]) -> Value {
    json!({
        "subject": { "conclusion": {} },
        "names": names.iter().map(|(n, lang)| {
            let mut form = json!({ "fullText": n });
            if let Some(l) = lang {
                form["lang"] = json!(l);
            }
            json!({ "conclusion": {}, "nameForms": [form] })
        }).collect::<Vec<_>>(),
        "facts": births.iter().map(|b| json!({ "conclusion": {}, "type": "Birth", "date": { "value": { "$input": b } } })).collect::<Vec<_>>()
    })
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

async fn search(app: &axum::Router, entity: &str, body: Value) -> Value {
    let (status, page) = http(app, "QUERY", &format!("/plugins/{GX_PATH}/objects/{entity}"), body.clone()).await;
    assert_eq!(status, StatusCode::OK, "search {body}: {page}");
    page
}

async fn found(app: &axum::Router, filter: Value) -> HashSet<ObjId> {
    let page = search(app, "Person", json!({ "filter": filter, "limit": 500 })).await;
    stemma_server::read::search::ids_of(&page).into_iter().collect()
}

async fn count(graph: &Graph, cypher: &str) -> i64 {
    let mut rows = graph.execute(neo4rs::query(cypher)).await.expect(cypher);
    rows.next().await.expect(cypher).expect("no row").get::<i64>("c").expect("no column c")
}

// ---------------------------------------------------------------------
// QUERY
// ---------------------------------------------------------------------

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn a_collapsed_event_place_has_an_id_and_summary_and_opens() {
    let graph = fresh().await;
    let app = stemma_server::router(Arc::new(graph.clone()));
    let place = create(
        &graph,
        "Place",
        json!({ "subject": { "conclusion": {}, "identifiers": [ { "type": "Primary", "value": "urn:test:springfield" } ] },
                "names": [ { "value": "Springfield" } ] }),
    )
    .await;
    let event = create(
        &graph,
        "Event",
        json!({ "subject": { "conclusion": {} }, "type": "Birth", "date": { "value": { "$input": "c. 1855" } }, "place": { "_id": place.to_string() } }),
    )
    .await;

    let (status, ev) = http(&app, "QUERY", &format!("/objects/{event}"), json!(["place", "type"])).await;
    assert_eq!(status, StatusCode::OK, "{ev}");
    assert_eq!(ev["_entity"], json!("Event"));
    assert_eq!(ev["_container"], Value::Null);
    assert_eq!(ev["type"], json!("Birth"));
    let p = &ev["place"];
    assert_eq!(p["_id"], json!(place.to_string()));
    assert_eq!(p["_entity"], json!("Place"));
    assert_eq!(p["_identifiers"], json!(["urn:test:springfield"]));
    assert_eq!(p["summary"], json!("urn:test:springfield"));

    let (status, opened) = http(&app, "QUERY", &format!("/objects/{}", p["_id"].as_str().unwrap()), json!(["names"])).await;
    assert_eq!(status, StatusCode::OK, "{opened}");
    assert_eq!(opened["_rev"], json!(1));
    assert_eq!(opened["names"][0]["summary"].as_str().map(|s| s.len()), Some(36), "a nested record without identifiers is summarized by its _id");

    let (status, shown) = http(&app, "QUERY", &format!("/objects/{event}?display=1&locale=en"), json!(["type", { "field": "date", "select": ["value"] }])).await;
    assert_eq!(status, StatusCode::OK, "{shown}");
    assert_eq!(shown["type"], json!({ "value": "Birth", "display": "Birth" }));
    assert_eq!(shown["date"]["value"]["display"], json!("about 1855"));

    let deep = (0..9).fold(json!(["value"]), |inner, _| json!([{ "field": "x", "select": inner }]));
    let (status, _) = http(&app, "QUERY", &format!("/objects/{event}"), deep).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "selections deeper than 8 are refused");
    let (status, _) = http(&app, "QUERY", &format!("/objects/{event}"), json!(["nickname"])).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn via_fields_read_as_edge_and_target() {
    let graph = fresh().await;
    let app = stemma_server::router(Arc::new(graph.clone()));
    let ev = create(&graph, "Event", json!({ "subject": { "conclusion": {} }, "type": "Birth" })).await;
    let p = create(
        &graph,
        "Person",
        json!({ "subject": { "conclusion": {} }, "events": [ { "edge": { "conclusion": {}, "type": "Principal" }, "target": { "_id": ev.to_string() } } ] }),
    )
    .await;
    let (status, full) = http(&app, "QUERY", &format!("/objects/{p}"), json!([{ "field": "events", "select": ["type"], "edge": ["type"] }])).await;
    assert_eq!(status, StatusCode::OK, "{full}");
    assert_eq!(full["events"][0]["edge"]["type"], json!("Principal"));
    assert_eq!(full["events"][0]["target"]["type"], json!("Birth"));
    let (_, collapsed) = http(&app, "QUERY", &format!("/objects/{p}"), json!(["events"])).await;
    assert_eq!(collapsed["events"][0]["target"]["_id"], json!(ev.to_string()));
    assert!(collapsed["events"][0]["target"]["summary"].is_string());
}

// ---------------------------------------------------------------------
// Search
// ---------------------------------------------------------------------

async fn many_people(graph: &Graph, n: usize) -> Vec<ObjId> {
    let mut ids = Vec::new();
    for chunk in (0..n).collect::<Vec<_>>().chunks(100) {
        let chunk = chunk.to_vec();
        let made = write::transact(graph, TxnSpec::user(Principal::local()), |ctx: &Ctx| {
            let chunk = chunk.clone();
            Box::pin(async move {
                let mut out = Vec::new();
                for i in chunk {
                    let name = format!("P{:04}", n - 1 - i);
                    let payload = person(&[(&name, None)], &[]);
                    out.push(write::apply(ctx, WriteOp::Create { plugin: gx(), entity: "Person".into(), payload }).await?);
                }
                Ok(out)
            })
        })
        .await
        .unwrap();
        ids.extend(made.into_iter().map(|r| r.id));
    }
    ids
}

async fn every_page(app: &axum::Router, mut body: Value) -> Vec<ObjId> {
    let mut all = Vec::new();
    loop {
        let page = search(app, "Person", body.clone()).await;
        let ids = stemma_server::read::search::ids_of(&page);
        assert!(ids.len() <= body["limit"].as_u64().unwrap() as usize);
        all.extend(ids);
        match page["next"].as_str() {
            Some(next) => body["cursor"] = json!(next),
            None => return all,
        }
    }
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn a_thousand_people_page_correctly_even_while_being_edited() {
    let graph = fresh().await;
    let app = stemma_server::router(Arc::new(graph.clone()));
    let ids = many_people(&graph, 1000).await;

    let by_name = every_page(&app, json!({ "limit": 97, "sort": { "key": "name" }, "filter": { "key": "name", "prefix": "P" } })).await;
    let mut reversed = ids.clone();
    reversed.reverse();
    assert_eq!(by_name, reversed, "names were given in reverse");
    let down = every_page(&app, json!({ "limit": 250, "sort": { "key": "name", "order": "desc" }, "filter": { "key": "name", "prefix": "p" } })).await;
    assert_eq!(down, ids);

    let stop = Arc::new(AtomicBool::new(false));
    let (g, s, edited) = (graph.clone(), stop.clone(), ids.clone());
    let (started, first_edit) = tokio::sync::oneshot::channel();
    let editor = tokio::spawn(async move {
        let mut started = Some(started);
        let mut i = 0;
        while !s.load(Ordering::SeqCst) {
            let id = edited[(i * 37) % edited.len()];
            one(&g, || patch_op(id, "names", json!({ "add": [ { "conclusion": {}, "nameForms": [ { "fullText": format!("Edit {i}") } ] } ] })))
                .await
                .unwrap();
            if let Some(tx) = started.take() {
                let _ = tx.send(());
            }
            i += 1;
        }
        i
    });
    first_edit.await.unwrap();
    let paged = every_page(&app, json!({ "limit": 97 })).await;
    stop.store(true, Ordering::SeqCst);
    assert!(editor.await.unwrap() > 0, "the edits ran alongside the paging");
    assert_eq!(paged.len(), 1000);
    assert_eq!(paged.iter().collect::<HashSet<_>>().len(), 1000, "no record appears twice");
    assert_eq!(paged, ids, "unsorted, records come in the order they were created");

    let page = search(&app, "Person", json!({ "limit": 3, "select": [ { "field": "names", "select": [ { "field": "nameForms", "select": ["fullText"] } ] } ] })).await;
    assert_eq!(page["items"].as_array().unwrap().len(), 3);
    assert!(page["items"][0]["summary"].as_str().unwrap().starts_with("urn:uuid:"));
    assert!(page["items"][0]["names"][0]["nameForms"][0]["fullText"].is_string());
    let (status, _) = http(&app, "QUERY", &format!("/plugins/{GX_PATH}/objects/Person"), json!({ "limit": 501 })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn dates_match_by_overlap() {
    let graph = fresh().await;
    let app = stemma_server::router(Arc::new(graph.clone()));
    let about = create(&graph, "Person", person(&[("About", None)], &["c. 1855"])).await;
    let twice = create(&graph, "Person", person(&[("Twice", None)], &["1850", "1900"])).await;
    let open = create(&graph, "Person", person(&[("Open", None)], &["1900 to ?"])).await;
    let ancient = create(&graph, "Person", person(&[("Ancient", None)], &["100 BC"])).await;
    create(&graph, "Person", person(&[("Unknown", None)], &[])).await;

    let range = |from: &str, to: &str| json!({ "key": "birth", "overlaps": { "from": from, "to": to } });
    assert!(found(&app, range("1850", "1860")).await.contains(&about));
    assert!(found(&app, range("1840", "1850")).await.contains(&about));
    assert!(!found(&app, range("1880", "1890")).await.contains(&about));
    assert!(!found(&app, range("1870", "1880")).await.contains(&twice), "one date must overlap on its own");
    assert!(found(&app, range("1950", "1960")).await.contains(&open));
    assert_eq!(found(&app, json!({ "key": "birth", "exists": false })).await.len(), 1);

    let page = search(&app, "Person", json!({ "sort": { "key": "birth" }, "filter": { "key": "birth", "exists": true } })).await;
    assert_eq!(stemma_server::read::search::ids_of(&page)[0], ancient, "BCE sorts first");
    let page = search(&app, "Person", json!({ "sort": { "key": "birth", "order": "desc" }, "limit": 1 })).await;
    assert_eq!(stemma_server::read::search::ids_of(&page), vec![open], "an open end is the latest");
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn names_match_without_accents_or_by_language() {
    let graph = fresh().await;
    let app = stemma_server::router(Arc::new(graph.clone()));
    let muller = create(&graph, "Person", person(&[("Müller", Some("de"))], &[])).await;
    let ist = create(&graph, "Person", person(&[("İstanbul", Some("tr"))], &[])).await;
    assert_eq!(found(&app, json!({ "key": "name", "eq": "muller" })).await, HashSet::from([muller]));
    assert_eq!(found(&app, json!({ "key": "name", "eq": "istanbul" })).await, HashSet::from([ist]));
    assert_eq!(found(&app, json!({ "key": "name", "eq": "istanbul", "lang": "tr" })).await, HashSet::from([ist]));
    assert_eq!(found(&app, json!({ "key": "name", "prefix": "MÜL" })).await, HashSet::from([muller]));
    assert_eq!(found(&app, json!({ "not": { "key": "name", "eq": "muller" } })).await, HashSet::from([ist]));
    let either = json!({ "or": [ { "key": "name", "eq": "muller" }, { "key": "name", "eq": "istanbul" } ] });
    assert_eq!(found(&app, either).await.len(), 2);
}

// ---------------------------------------------------------------------
// Files
// ---------------------------------------------------------------------

fn file_path(hash: &str) -> PathBuf {
    blob_dir().join(&hash[..2]).join(hash)
}

async fn upload(app: &axum::Router, bytes: &'static [u8]) -> String {
    let req = Request::builder().method(Method::POST).uri("/blobs").body(Body::from(bytes)).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let j: Value = serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    j["hash"].as_str().unwrap().to_string()
}

fn artifact(hash: &str) -> Value {
    json!({ "type": "Photograph", "media": [ { "mime": "image/jpeg", "data": hash } ] })
}

fn age(hash: &str) {
    let old = SystemTime::now() - Duration::from_secs(3 * 24 * 60 * 60);
    std::fs::File::options().append(true).open(file_path(hash)).unwrap().set_modified(old).unwrap();
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn files_live_exactly_as_long_as_something_uses_them() {
    let graph = fresh().await;
    let app = stemma_server::router(Arc::new(graph.clone()));
    let shared = upload(&app, b"a shared photograph").await;
    let a = create(&graph, "Artifact", artifact(&shared)).await;
    let b = create(&graph, "Artifact", artifact(&shared)).await;
    assert_eq!(count(&graph, "MATCH (:BlobRef)-[r:USED_BY]->(:Obj) RETURN count(r) AS c").await, 2);

    one(&graph, || WriteOp::Delete { id: a, expect_rev: Some(1) }).await.unwrap();
    assert!(file_path(&shared).exists(), "a file another record still uses survives");
    one(&graph, || WriteOp::Delete { id: b, expect_rev: Some(1) }).await.unwrap();
    assert!(!file_path(&shared).exists(), "the last reference took the file with it");
    assert_eq!(count(&graph, "MATCH (:BlobRef)-[r:USED_BY]->(:Obj) RETURN count(r) AS c").await, 0);
    blobs::sweep(&graph, &*blobs::store(), blobs::ORPHAN_AGE).await.unwrap();
    let records_refs = "MATCH (b:BlobRef) WHERE NOT EXISTS { MATCH (b)-[:USED_BY]->(:PluginRelease) } RETURN count(b) AS c";
    assert_eq!(count(&graph, records_refs).await, 0, "the sweep forgets unused references");

    let missing = "f".repeat(64);
    let r = one(&graph, || WriteOp::Create { plugin: gx(), entity: "Artifact".into(), payload: artifact(&missing) }).await;
    assert!(matches!(&r, Err(WriteError::Invalid(m)) if m.contains("hasn't been uploaded")), "{r:?}");

    let first = upload(&app, b"first scan").await;
    let second = upload(&app, b"second scan").await;
    let art = create(&graph, "Artifact", artifact(&first)).await;
    let media = {
        let q = query_builder::query!("MATCH (:Obj {_id: $id})-[:HAS_VALUE {name: 'media'}]->(m:Obj) RETURN m._id AS id").param("id", art.to_string());
        let r = query_builder::neo4rs::execute(&graph, &q).await.unwrap();
        stemma_server::write::nodes::id_col(&r.rows[0], "id").unwrap()
    };
    one(&graph, || patch_op(media, "data", json!({ "set": second }))).await.unwrap();
    assert!(!file_path(&first).exists(), "replacing a file removes the old one");
    assert!(file_path(&second).exists());
    let refs = count(&graph, &format!("MATCH (b:BlobRef {{hash: '{second}'}})-[:USED_BY]->(:Obj) RETURN count(b) AS c")).await;
    assert_eq!(refs, 1);
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn deleting_and_referring_at_once_never_leaves_a_dangling_file() {
    let graph = fresh().await;
    let app = stemma_server::router(Arc::new(graph.clone()));
    for round in 0..5 {
        let hash = upload(&app, b"contested").await;
        let a = create(&graph, "Artifact", artifact(&hash)).await;
        let barrier = Arc::new(Barrier::new(2));
        let (g1, b1) = (graph.clone(), barrier.clone());
        let del = tokio::spawn(async move {
            b1.wait().await;
            one(&g1, || WriteOp::Delete { id: a, expect_rev: Some(1) }).await
        });
        let (g2, b2, h2) = (graph.clone(), barrier.clone(), hash.clone());
        let add = tokio::spawn(async move {
            b2.wait().await;
            one(&g2, || WriteOp::Create { plugin: gx(), entity: "Artifact".into(), payload: artifact(&h2) }).await
        });
        del.await.unwrap().unwrap();
        let used = count(&graph, &format!("MATCH (b:BlobRef {{hash: '{hash}'}})-[:USED_BY]->(:Obj) RETURN count(b) AS c")).await;
        match add.await.unwrap() {
            Ok(_) => {
                assert!(file_path(&hash).exists(), "round {round}: a record refers to a file that is gone");
                assert_eq!(used, 1);
            }
            Err(WriteError::Invalid(m)) => {
                assert!(m.contains("hasn't been uploaded"), "{m}");
                assert_eq!(used, 0);
            }
            Err(e) => panic!("round {round}: {e:?}"),
        }
        graph.run(neo4rs::query("MATCH (n:Obj) DETACH DELETE n")).await.unwrap();
        graph.run(neo4rs::query("MATCH (b:BlobRef) WHERE NOT EXISTS { MATCH (b)-[:USED_BY]->(:PluginRelease) } DETACH DELETE b")).await.unwrap();
    }
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn the_sweep_spares_fresh_and_used_files() {
    let graph = fresh().await;
    let app = stemma_server::router(Arc::new(graph.clone()));
    let orphan = upload(&app, b"never used").await;
    let used = upload(&app, b"used").await;
    create(&graph, "Artifact", artifact(&used)).await;
    age(&orphan);
    age(&used);
    upload(&app, b"never used").await;
    assert_eq!(blobs::sweep(&graph, &*blobs::store(), blobs::ORPHAN_AGE).await.unwrap(), 0, "a re-upload protects an orphan");
    assert!(file_path(&orphan).exists());
    age(&orphan);
    assert_eq!(blobs::sweep(&graph, &*blobs::store(), blobs::ORPHAN_AGE).await.unwrap(), 1);
    assert!(!file_path(&orphan).exists());
    assert!(file_path(&used).exists(), "a file a record uses is never swept");
}

// ---------------------------------------------------------------------
// Schema
// ---------------------------------------------------------------------

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn the_schema_describes_gedcomx_and_how_to_type_values() {
    let graph = fresh().await;
    let app = stemma_server::router(Arc::new(graph.clone()));
    let (status, s) = http(&app, "GET", "/schema?locale=en", Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{s}");
    let gx = s["plugins"].as_array().unwrap().iter().find(|p| p["plugin"] == json!(GX)).expect("gedcomx is listed");
    assert_eq!(gx["manifest"]["alias"], json!("gedcomx"));
    assert_eq!(gx["scheme"], json!(1));
    assert!(gx["ir"]["entities"].as_array().unwrap().iter().any(|e| e["name"] == json!("Person")));
    assert!(gx["views"].as_array().unwrap().iter().any(|v| v["entity"] == json!("Person")));
    let date = s["scalars"].as_array().unwrap().iter().find(|h| h["name"] == json!("host::date")).unwrap();
    assert!(date["inputHint"]["text"].as_str().unwrap().contains("about"));

    let (status, one) = http(&app, "GET", &format!("/schema/{GX_PATH}/1"), Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(one["source"], json!("1.0.0"));
    assert!(one["hash"].as_str().is_some_and(|h| !h.is_empty()));
    let (status, _) = http(&app, "GET", &format!("/schema/{GX_PATH}/99"), Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
