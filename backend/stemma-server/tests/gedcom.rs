/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Phase 5b's acceptance tests: stemma-default's `importGedcom` and
//! `exportGedcom` through the HTTP API, against a real Neo4j 5 and the
//! plugin's own WASM. The plugin's unit tests cover the reading and
//! mapping themselves; these cover the import job around them: the review,
//! the user's lists, photos, re-importing, undoing and exporting.
//!
//! They are `#[ignore]`d, and each empties the database first:
//!
//! ```sh
//! cd backend
//! docker compose up -d --wait
//! cargo test --workspace --test gedcom -- --ignored --test-threads=1
//! ```

mod common;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use neo4rs::{ConfigBuilder, Graph};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tower::ServiceExt;

const SD: &str = "github.com/writedan/stemma-default";
const SMITH: &str = include_str!("fixtures/smith.ged");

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
        std::env::set_var("STEMMA_BLOB_DIR", std::env::temp_dir().join(format!("stemma-gedcom-blobs-{}", std::process::id())));
    }
    stemma_server::init(&graph).await.unwrap();
    let app = stemma_server::router(Arc::new(graph.clone()));
    (graph, app)
}

async fn send(app: &axum::Router, req: Request<Body>) -> (StatusCode, Vec<u8>) {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    (status, res.into_body().collect().await.unwrap().to_bytes().to_vec())
}

async fn http(app: &axum::Router, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(Method::from_bytes(method.as_bytes()).unwrap())
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let (status, bytes) = send(app, req).await;
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn upload(app: &axum::Router, bytes: Vec<u8>) -> String {
    let (status, body) = send(app, Request::builder().method(Method::POST).uri("/blobs").body(Body::from(bytes)).unwrap()).await;
    assert_eq!(status, StatusCode::CREATED);
    serde_json::from_slice::<Value>(&body).unwrap()["hash"].as_str().unwrap().to_string()
}

async fn download(app: &axum::Router, hash: &str) -> Vec<u8> {
    let (status, body) = send(app, Request::builder().uri(format!("/blobs/{hash}")).body(Body::empty()).unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    body
}

async fn settle(app: &axum::Router, id: &str) -> Value {
    let started = Instant::now();
    loop {
        let (status, v) = http(app, "GET", &format!("/imports/{id}"), Value::Null).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        if v["state"] != "running" {
            return v;
        }
        assert!(started.elapsed() < Duration::from_secs(300), "the import never finished: {v}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

async fn start(app: &axum::Router, file: &str, photo: &str) -> String {
    let body = json!({ "input": file, "name": "smith.ged", "media": { "john.jpg": photo } });
    let (status, out) = http(app, "POST", &format!("/imports/{}/importGedcom", path(SD)), body).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{out}");
    out["import"].as_str().unwrap().to_string()
}

/// Every new word answered "add it as new", or with the import's own
/// suggestion.
fn answers(questions: &Value) -> Value {
    let mut out = Vec::new();
    for list in questions["lists"].as_array().unwrap() {
        for w in list["words"].as_array().unwrap() {
            let mut a = json!({ "plugin": list["plugin"], "type": list["type"], "words": w["words"] });
            a["as"] = match w["suggest"].as_str() {
                Some(s) => json!({ "same": s }),
                None => json!("new"),
            };
            if let Some(u) = list["under"].as_str() {
                a["under"] = json!(u);
            }
            out.push(a);
        }
    }
    json!({ "choices": out })
}

async fn search(app: &axum::Router, entity: &str, filter: Value) -> Value {
    let (status, v) = http(app, "QUERY", &format!("/plugins/{}/objects/{entity}", path(SD)), json!({ "filter": filter, "limit": 500 })).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    v
}

async fn count(graph: &Graph, entity: &str) -> i64 {
    let mut rows = graph.execute(neo4rs::query("MATCH (n:Obj {_entity: $e, _root: true}) RETURN count(n) AS c").param("e", entity)).await.unwrap();
    rows.next().await.unwrap().unwrap().get::<i64>("c").unwrap()
}

#[tokio::test]
#[ignore = "needs Neo4j 5 and stemma-default's WASM"]
async fn a_file_is_reviewed_brought_in_again_and_undone() {
    let (graph, app) = fresh().await;
    let file = upload(&app, SMITH.as_bytes().to_vec()).await;
    let photo = upload(&app, vec![0xFF, 0xD8, 0xFF, 0xE0]).await;

    let id = start(&app, &file, &photo).await;
    let waiting = settle(&app, &id).await;
    assert_eq!(waiting["state"], "needs_review", "{waiting}");
    let questions = &waiting["questions"];
    let words: Vec<&str> = questions["lists"].as_array().unwrap().iter().flat_map(|l| l["words"].as_array().unwrap().iter().filter_map(|w| w["words"].as_str())).collect();
    for w in ["Carpenter", "Roman Catholic", "Bar Exam", "Fever"] {
        assert!(words.contains(&w), "{w} should be asked about: {questions}");
    }
    let (status, out) = http(&app, "POST", &format!("/imports/{id}/answers"), answers(questions)).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    let done = settle(&app, &id).await;
    assert_eq!(done["state"], "done", "{done}");
    let lines = done["summary"]["lines"].to_string();
    assert!(lines.contains("4 people, 2 families, 1 source, 1 place"), "{lines}");
    assert!(lines.contains("missing.jpg"), "{lines}");

    let (_, religions) = http(&app, "GET", &format!("/choices/{}/ReligionType", path(SD)), Value::Null).await;
    assert!(religions.to_string().contains("Roman Catholic"), "{religions}");
    let found = search(&app, "Person", json!({ "key": "name", "eq": "john smith jr" })).await;
    assert_eq!(found["items"].as_array().unwrap().len(), 1, "{found}");
    assert_eq!(count(&graph, "Person").await, 4);
    assert_eq!(count(&graph, "Relationship").await, 5);
    assert_eq!(count(&graph, "Place").await, 1);

    let again = start(&app, &file, &photo).await;
    let second = settle(&app, &again).await;
    assert_eq!(second["state"], "done", "the words are known now, so nothing is asked: {second}");
    assert_eq!(second["created"], 0, "{second}");
    assert_eq!(count(&graph, "Person").await, 4);

    let (status, out) = http(&app, "DELETE", &format!("/imports/{id}"), Value::Null).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{out}");
    let started = Instant::now();
    while count(&graph, "Person").await > 0 {
        assert!(started.elapsed() < Duration::from_secs(60), "undoing never finished");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(count(&graph, "Relationship").await, 0);
    let (_, religions) = http(&app, "GET", &format!("/choices/{}/ReligionType", path(SD)), Value::Null).await;
    assert!(religions.to_string().contains("Roman Catholic"), "choices added during the review stay: {religions}");
}

#[tokio::test]
#[ignore = "needs Neo4j 5 and stemma-default's WASM"]
async fn an_export_comes_back_as_the_same_tree() {
    let (graph, app) = fresh().await;
    let file = upload(&app, SMITH.as_bytes().to_vec()).await;
    let photo = upload(&app, vec![0xFF, 0xD8, 0xFF, 0xE0]).await;
    let id = start(&app, &file, &photo).await;
    let waiting = settle(&app, &id).await;
    http(&app, "POST", &format!("/imports/{id}/answers"), answers(&waiting["questions"])).await;
    assert_eq!(settle(&app, &id).await["state"], "done");

    let (status, out) = http(&app, "POST", &format!("/functions/{}/exportGedcom", path(SD)), json!({ "args": {} })).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    let result = &out["result"];
    assert_eq!(result["people"], 4, "{result}");
    assert_eq!(result["name"], "family-tree.zip", "John's photo goes with the file: {result}");
    let zip = download(&app, result["file"].as_str().unwrap()).await;
    assert!(zip.starts_with(b"PK"));
    let text = String::from_utf8_lossy(&zip).to_string();
    for want in ["1 NAME John /Smith/ Jr", "1 OCCU Carpenter", "2 PEDI adopted", "1 _UID urn:stemma:gedcom-uid:4A6F686E"] {
        assert!(text.contains(want), "missing {want:?}");
    }

    let (status, out) = http(&app, "DELETE", &format!("/imports/{id}"), Value::Null).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{out}");
    let started = Instant::now();
    while count(&graph, "Person").await > 0 {
        assert!(started.elapsed() < Duration::from_secs(60), "undoing never finished");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let back = upload(&app, zip).await;
    let (status, out) = http(&app, "POST", &format!("/imports/{}/importGedcom", path(SD)), json!({ "input": back })).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{out}");
    let again = out["import"].as_str().unwrap().to_string();
    let done = settle(&app, &again).await;
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(count(&graph, "Person").await, 4);
    assert_eq!(count(&graph, "Relationship").await, 5);
    let found = search(&app, "Person", json!({ "key": "name", "eq": "john smith jr" })).await;
    assert_eq!(found["items"].as_array().unwrap().len(), 1, "{found}");
}
