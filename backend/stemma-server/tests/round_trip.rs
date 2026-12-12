/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The phase 0 round trip, kept passing since: install the gedcomx schema
//! (as a default plugin), create a Person, QUERY it, patch its names, QUERY
//! again. Since phase 2 records are addressed by `_id` and patches need
//! `If-Match`.
//!
//! Needs Neo4j 5, so it is `#[ignore]`d. Credentials are read from
//! `backend/.env` (or the environment, which takes precedence). To run it:
//!
//! ```sh
//! docker compose up -d --wait        # backend/docker-compose.yml
//! cargo test -p stemma-server --test round_trip -- --ignored
//! ```
//!
//! **The test deletes everything in the database first.**

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use neo4rs::{ConfigBuilder, Graph};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;

const PLUGIN: &str = "github.com%2Fwritedan%2Fstemma-gedcomx";
const ALICE: &str = "urn:stemma:test:alice";

async fn connect() -> Graph {
    dotenv::from_path(concat!(env!("CARGO_MANIFEST_DIR"), "/../.env")).ok();
    let var = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} must be set (backend/.env) to run this test"));
    let config = ConfigBuilder::default()
        .uri(var("NEO4J_URI"))
        .user(var("NEO4J_USER"))
        .password(var("NEO4J_PASSWORD"))
        .build()
        .expect("invalid Neo4j configuration");
    Graph::connect(config).await.expect("couldn't connect to Neo4j")
}

async fn count(graph: &Graph, cypher: &str) -> i64 {
    let mut rows = graph.execute(neo4rs::query(cypher)).await.expect(cypher);
    let row = rows.next().await.expect(cypher).expect("no row returned");
    row.get::<i64>("c").expect("no integer column `c`")
}

async fn fresh_install(graph: &Graph) {
    graph.run(neo4rs::query("MATCH (n) DETACH DELETE n")).await.expect("couldn't clear the database");
    unsafe {
        std::env::set_var("STEMMA_DEFAULT_PLUGINS", concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/gedcomx"));
    }
    stemma_server::init(graph).await.expect("init failed");
}

async fn call(app: &axum::Router, method: Method, uri: &str, body: Value) -> (StatusCode, Value) {
    call_with(app, method, uri, body, &[]).await
}

async fn call_with(app: &axum::Router, method: Method, uri: &str, body: Value, headers: &[(&str, &str)]) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let req = req.body(Body::from(body.to_string())).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!(String::from_utf8_lossy(&bytes)));
    (status, json)
}

fn query_method() -> Method {
    Method::from_bytes(b"QUERY").unwrap()
}

fn full_texts(person: &Value) -> Vec<String> {
    person["names"]
        .as_array()
        .expect("names should be a list")
        .iter()
        .flat_map(|n| n["nameForms"].as_array().expect("nameForms should be a list").clone())
        .map(|f| f["fullText"].as_str().expect("fullText should be text").to_string())
        .collect()
}

const SCHEMA_NODES: &str = "(n:SchemeEntity OR n:SchemeType OR n:SchemeScalar OR n:SchemeHop OR n:SchemeTrigger)";
const BOOKKEEPING: &str = "(n:SchemeEntity OR n:SchemeType OR n:SchemeScalar OR n:SchemeHop OR n:SchemeTrigger \
                           OR n:Scheme OR n:PluginRelease OR n:StemmaState OR n:Change OR n:IdentKey OR n:SearchKey OR n:BlobRef OR n:Job)";

#[tokio::test]
#[ignore = "needs Neo4j 5 (backend/docker-compose.yml); run with --ignored"]
async fn round_trip() {
    let graph = connect().await;
    fresh_install(&graph).await;

    let unstamped = count(&graph, &format!("MATCH (n) WHERE {SCHEMA_NODES} AND n.plugin IS NULL RETURN count(n) AS c")).await;
    assert_eq!(unstamped, 0, "schema nodes without a plugin");
    assert_eq!(
        count(&graph, "MATCH (n:SchemeEntity {plugin:'github.com/writedan/stemma-gedcomx', name:'Person'}) RETURN count(n) AS c").await,
        1
    );

    let before = count(&graph, "MATCH (n) RETURN count(n) AS c").await;
    stemma_server::init(&graph).await.unwrap();
    assert_eq!(count(&graph, "MATCH (n) RETURN count(n) AS c").await, before, "a second start duplicated nodes");

    let app = stemma_server::router(Arc::new(graph.clone()));
    let person_url = format!("/plugins/{PLUGIN}/objects/Person/{ALICE}");
    let names_selection = json!([
        { "field": "names", "select": [ { "field": "nameForms", "select": ["fullText"] } ] }
    ]);

    let (status, body) = call(
        &app,
        Method::POST,
        &format!("/plugins/{PLUGIN}/objects/Person"),
        json!({
            "subject": {
                "conclusion": {},
                "identifiers": [ { "type": "Primary", "value": ALICE } ]
            },
            "names": [
                { "conclusion": {}, "nameForms": [ { "fullText": "Alice Smith" } ] }
            ]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create failed: {body}");
    let id = body["_id"].as_str().expect("create should return an _id").to_string();

    let unstamped = count(
        &graph,
        &format!(
            "MATCH (n) WHERE NOT {BOOKKEEPING} AND (NOT n:Obj OR n._id IS NULL OR n._rev IS NULL OR n._plugin IS NULL \
             OR n._entity IS NULL OR n._scheme IS NULL) RETURN count(n) AS c"
        ),
    )
    .await;
    assert_eq!(unstamped, 0, "instance nodes without the storage model's properties");

    let (status, person) = call(&app, query_method(), &person_url, names_selection.clone()).await;
    assert_eq!(status, StatusCode::OK, "query failed: {person}");
    assert_eq!(full_texts(&person), vec!["Alice Smith"]);
    assert_eq!(person["_id"], json!(id));
    assert_eq!(person["_rev"], json!(1));
    assert_eq!(person["_entity"], json!("Person"));

    let (status, _) = call(&app, query_method(), &format!("/plugins/other/objects/Person/{ALICE}"), json!([])).await;
    assert_ne!(status, StatusCode::OK, "lookup leaked across plugins");

    let add = json!({ "add": [ { "conclusion": {}, "nameForms": [ { "fullText": "Alice Jones" } ] } ] });
    let (status, _) = call(&app, Method::PATCH, &format!("{person_url}/names"), add.clone()).await;
    assert_eq!(status, StatusCode::PRECONDITION_REQUIRED, "a patch without If-Match should be refused");
    let (status, body) = call_with(&app, Method::PATCH, &format!("{person_url}/names"), add, &[("if-match", "\"1\"")]).await;
    assert_eq!(status, StatusCode::OK, "patch failed: {body}");
    assert_eq!(body["_rev"], json!(2));

    let (status, person) = call(&app, query_method(), &person_url, names_selection).await;
    assert_eq!(status, StatusCode::OK, "query after patch failed: {person}");
    let mut names = full_texts(&person);
    names.sort();
    assert_eq!(names, vec!["Alice Jones", "Alice Smith"]);

    let (status, body) = call(
        &app,
        Method::POST,
        &format!("/plugins/{PLUGIN}/objects/Person"),
        json!({ "subject": { "conclusion": {}, "identifiers": [ { "type": "Primary", "value": "not a uri" } ] } }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "host scalars should reject a bad URI: {body}");

    let (status, body) = call(
        &app,
        Method::POST,
        &format!("/plugins/{PLUGIN}/objects/Person"),
        json!({ "subject": { "conclusion": {} } }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "`auto` should make the identifier: {body}");
    let generated = count(
        &graph,
        "MATCH (i:Obj {_entity: 'Identifier'}) WHERE i.value STARTS WITH 'urn:uuid:' AND i.type = 'Primary' RETURN count(i) AS c",
    )
    .await;
    assert_eq!(generated, 1, "Identifier.value should come from uuidUrn and its type default to Primary");
}