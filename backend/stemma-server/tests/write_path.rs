/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Phase 2's acceptance tests: the storage model, the write path and
//! search-key maintenance, against a real Neo4j 5.
//!
//! They are `#[ignore]`d. Each one empties the database first, so run them
//! one at a time:
//!
//! ```sh
//! cd backend
//! docker compose up -d --wait
//! cargo test -p stemma-server --test write_path -- --ignored --test-threads=1
//! ```
//!
//! The concurrency tests are really concurrent: separate tasks, each with
//! its own transaction, lined up with a barrier.

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use neo4rs::{ConfigBuilder, Graph};
use query_builder::query;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use stemma_server::schema::PluginId;
use stemma_server::write::{self, nodes, Ctx, FieldPatch, ObjId, Principal, TxnSpec, WriteError, WriteOp, WriteResult};
use tokio::sync::Barrier;
use tower::ServiceExt;

const GX: &str = "github.com/writedan/stemma-gedcomx";
const GX_PATH: &str = "github.com%2Fwritedan%2Fstemma-gedcomx";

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
        std::env::set_var("STEMMA_BLOB_DIR", std::env::temp_dir().join(format!("stemma-write-path-blobs-{}", std::process::id())));
    }
    stemma_server::init(&graph).await.unwrap();
    graph
}

fn gx() -> PluginId {
    PluginId::new(GX)
}

fn spec() -> TxnSpec {
    TxnSpec::user(Principal::local())
}

async fn one(graph: &Graph, op: impl Fn() -> WriteOp + Send + Sync) -> Result<WriteResult, WriteError> {
    write::transact(graph, spec(), |ctx: &Ctx| {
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

fn person(identifier: &str, names: &[&str]) -> Value {
    json!({
        "subject": { "conclusion": {}, "identifiers": [ { "type": "Primary", "value": identifier } ] },
        "names": names.iter().map(|n| json!({ "conclusion": {}, "nameForms": [ { "fullText": n } ] })).collect::<Vec<_>>()
    })
}

fn patch_op(id: ObjId, field: &str, rev: Option<i64>, p: Value) -> WriteOp {
    let patch: FieldPatch = serde_json::from_value(p).unwrap();
    WriteOp::Patch { id, field: field.to_string(), expect_rev: rev, patch }
}

async fn count(graph: &Graph, cypher: &str) -> i64 {
    let mut rows = graph.execute(neo4rs::query(cypher)).await.expect(cypher);
    rows.next().await.expect(cypher).expect("no row").get::<i64>("c").expect("no column c")
}

async fn ids(graph: &Graph, cypher: &str, id: ObjId) -> Vec<ObjId> {
    let q = query!(cypher).param("id", id.to_string());
    let r = query_builder::neo4rs::execute(graph, &q).await.expect(cypher);
    r.rows.iter().filter_map(|row| nodes::id_col(row, "id")).collect()
}

async fn rev(graph: &Graph, id: ObjId) -> i64 {
    let mut rows = graph
        .execute(neo4rs::query("MATCH (n:Obj {_id: $id}) RETURN n._rev AS c").param("id", id.to_string()))
        .await
        .unwrap();
    rows.next().await.unwrap().expect("record is gone").get::<i64>("c").unwrap()
}

async fn exists(graph: &Graph, id: ObjId) -> bool {
    let mut rows = graph
        .execute(neo4rs::query("MATCH (n:Obj {_id: $id}) RETURN count(n) AS c").param("id", id.to_string()))
        .await
        .unwrap();
    rows.next().await.unwrap().unwrap().get::<i64>("c").unwrap() == 1
}

async fn name_keys(graph: &Graph, root: ObjId) -> Vec<String> {
    let mut rows = graph
        .execute(
            neo4rs::query("MATCH (s:SearchKey {key: 'name'})-[:OF]->(n:Obj {_id: $id}) RETURN s.v AS v ORDER BY v")
                .param("id", root.to_string()),
        )
        .await
        .unwrap();
    let mut out = Vec::new();
    while let Some(r) = rows.next().await.unwrap() {
        out.push(r.get::<String>("v").unwrap());
    }
    out
}

const NAME_FORMS: &str = "MATCH (p:Obj {_id: $id})-[:HAS_VALUE {name: 'names'}]->(:Obj)-[:HAS_VALUE {name: 'nameForms'}]->(f:Obj) RETURN f._id AS id ORDER BY f.fullText";
const NAMES: &str = "MATCH (p:Obj {_id: $id})-[:HAS_VALUE {name: 'names'}]->(n:Obj) RETURN n._id AS id ORDER BY n._id";
const IDENTIFIERS: &str = "MATCH (p:Obj {_id: $id})-[:HAS_VALUE {name: 'subject'}]->(:Obj)-[:HAS_VALUE {name: 'identifiers'}]->(i:Obj) RETURN i._id AS id ORDER BY i.value";

async fn lookup(graph: &Graph, entity: &str, value: &str) -> Result<ObjId, WriteError> {
    let (entity, value) = (entity.to_string(), value.to_string());
    write::transact(graph, spec(), |ctx: &Ctx| {
        let (entity, value) = (entity.clone(), value.clone());
        Box::pin(async move {
            let mut c = ctx.lock().await;
            write::ident::lookup(&mut c, &gx(), &entity, &value).await.map(|id| WriteResult { id })
        })
    })
    .await
    .map(|r| r.id)
}

async fn http(app: &axum::Router, method: Method, uri: &str, body: Value, headers: &[(&str, &str)]) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let res = app.clone().oneshot(req.body(Body::from(body.to_string())).unwrap()).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

// ---------------------------------------------------------------------
// Storage model
// ---------------------------------------------------------------------

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn every_node_follows_the_storage_model() {
    let graph = fresh().await;
    let p = create(&graph, "Person", person("urn:test:a", &["Ann Lee"])).await;
    assert_eq!(rev(&graph, p).await, 1);
    let bad = count(
        &graph,
        "MATCH (n:Obj) WHERE n._id IS NULL OR n._rev IS NULL OR n._plugin IS NULL OR n._entity IS NULL OR n._scheme IS NULL RETURN count(n) AS c",
    )
    .await;
    assert_eq!(bad, 0);
    let labelled = count(&graph, "MATCH (n:Obj:`github.com/writedan/stemma-gedcomx::Person`) RETURN count(n) AS c").await;
    assert_eq!(labelled, 1);
    assert_eq!(count(&graph, "MATCH (n:Obj {_root: true}) RETURN count(n) AS c").await, 1);
    assert_eq!(count(&graph, "MATCH (k:IdentKey)-[:IDENTIFIES]->(:Obj) RETURN count(k) AS c").await, 1);
    assert_eq!(count(&graph, "MATCH ()-[r:PARTICIPANT_IN|MEMBER_OF|RELATIONSHIP|JURISDICTION_OF]->() RETURN count(r) AS c").await, 0);
    assert_eq!(name_keys(&graph, p).await, vec!["ann lee"]);
    assert_eq!(lookup(&graph, "Person", "urn:test:a").await.unwrap(), p);
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn a_node_created_and_patched_in_one_batch_stays_at_rev_1() {
    let graph = fresh().await;
    let r = write::transact(&graph, spec(), |ctx: &Ctx| {
        Box::pin(async move {
            let p = write::apply(ctx, WriteOp::Create { plugin: gx(), entity: "Person".into(), payload: person("urn:test:b", &[]) }).await?;
            write::apply(ctx, patch_op(p.id, "names", None, json!({ "add": [ { "conclusion": {}, "nameForms": [ { "fullText": "Bo" } ] } ] }))).await?;
            write::apply(ctx, patch_op(p.id, "names", None, json!({ "add": [ { "conclusion": {}, "nameForms": [ { "fullText": "Bea" } ] } ] }))).await?;
            Ok(p)
        })
    })
    .await
    .unwrap();
    assert_eq!(rev(&graph, r.id).await, 1);
    one(&graph, || patch_op(r.id, "names", Some(1), json!({ "add": [ { "conclusion": {}, "nameForms": [ { "fullText": "B" } ] } ] })))
        .await
        .unwrap();
    assert_eq!(rev(&graph, r.id).await, 2);
}

// ---------------------------------------------------------------------
// Concurrency
// ---------------------------------------------------------------------

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn of_many_writers_with_the_same_if_match_exactly_one_wins() {
    let graph = fresh().await;
    let p = create(&graph, "Person", person("urn:test:c", &[])).await;
    let n = 8;
    let barrier = Arc::new(Barrier::new(n));
    let mut tasks = Vec::new();
    for i in 0..n {
        let (graph, barrier) = (graph.clone(), barrier.clone());
        tasks.push(tokio::spawn(async move {
            barrier.wait().await;
            let text = format!("Writer {i}");
            one(&graph, || patch_op(p, "names", Some(1), json!({ "add": [ { "conclusion": {}, "nameForms": [ { "fullText": text.clone() } ] } ] })))
                .await
        }));
    }
    let mut ok = 0;
    for t in tasks {
        match t.await.unwrap() {
            Ok(_) => ok += 1,
            Err(WriteError::Conflict { current_rev, .. }) => assert_eq!(current_rev, Some(2)),
            Err(e) => panic!("unexpected error: {e:?}"),
        }
    }
    assert_eq!(ok, 1);
    assert_eq!(rev(&graph, p).await, 2);
    assert_eq!(name_keys(&graph, p).await.len(), 1);
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn edits_to_different_children_both_reach_the_search_keys() {
    let graph = fresh().await;
    let p = create(&graph, "Person", person("urn:test:d", &["Alpha One", "Beta Two"])).await;
    let forms = ids(&graph, NAME_FORMS, p).await;
    assert_eq!(forms.len(), 2);
    let barrier = Arc::new(Barrier::new(2));
    let mut tasks = Vec::new();
    for (form, text) in [(forms[0], "Alpha Changed"), (forms[1], "Beta Changed")] {
        let (graph, barrier) = (graph.clone(), barrier.clone());
        tasks.push(tokio::spawn(async move {
            barrier.wait().await;
            one(&graph, || patch_op(form, "fullText", Some(1), json!({ "set": text }))).await
        }));
    }
    for t in tasks {
        t.await.unwrap().unwrap();
    }
    assert_eq!(name_keys(&graph, p).await, vec!["alpha changed", "beta changed"]);
    assert_eq!(rev(&graph, p).await, 1, "a child's own change bumps the child, not the person");
    assert_eq!(rev(&graph, forms[0]).await, 2);
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn deleting_and_linking_at_once_never_loses_a_link_silently() {
    for round in 0..5 {
        let graph = fresh().await;
        let x = create(&graph, "Person", person(&format!("urn:test:x{round}"), &[])).await;
        let y = create(&graph, "Person", person(&format!("urn:test:y{round}"), &[])).await;
        let barrier = Arc::new(Barrier::new(2));
        let (g1, b1) = (graph.clone(), barrier.clone());
        let del = tokio::spawn(async move {
            b1.wait().await;
            one(&g1, || WriteOp::Delete { id: x, expect_rev: Some(1) }).await
        });
        let (g2, b2) = (graph.clone(), barrier.clone());
        let link = tokio::spawn(async move {
            b2.wait().await;
            one(&g2, || WriteOp::Create {
                plugin: gx(),
                entity: "Relationship".into(),
                payload: json!({ "subject": { "conclusion": {} }, "person1": { "_id": x.to_string() }, "person2": { "_id": y.to_string() } }),
            })
            .await
        });
        let (del, link) = (del.await.unwrap(), link.await.unwrap());
        match (&del, &link) {
            (Ok(_), Err(WriteError::Invalid(_))) => assert!(!exists(&graph, x).await),
            (Err(WriteError::Blocked { blockers }), Ok(r)) => {
                assert_eq!(blockers[0].id, r.id);
                assert!(exists(&graph, x).await);
            }
            other => panic!("round {round}: deleting and linking both did something unexpected: {other:?}"),
        }
        let dangling = count(&graph, "MATCH (r:Obj {_entity: 'Relationship'}) WHERE NOT (r)-[:HAS_VALUE {name: 'person1'}]->() RETURN count(r) AS c").await;
        assert_eq!(dangling, 0);
    }
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn moving_and_patching_at_once_leave_both_roots_keys_right() {
    let graph = fresh().await;
    let a = create(&graph, "Person", person("urn:test:ma", &["Zed Quill"])).await;
    let b = create(&graph, "Person", person("urn:test:mb", &["Bea Bell"])).await;
    let name = ids(&graph, NAMES, a).await[0];
    let form = ids(&graph, NAME_FORMS, a).await[0];
    let barrier = Arc::new(Barrier::new(2));
    let (g1, b1) = (graph.clone(), barrier.clone());
    let mv = tokio::spawn(async move {
        b1.wait().await;
        one(&g1, || WriteOp::Move { child: name, new_owner: b, field: "names".into() }).await
    });
    let (g2, b2) = (graph.clone(), barrier.clone());
    let pt = tokio::spawn(async move {
        b2.wait().await;
        one(&g2, || patch_op(form, "fullText", Some(1), json!({ "set": "Zed Rook" }))).await
    });
    mv.await.unwrap().unwrap();
    pt.await.unwrap().unwrap();
    assert_eq!(name_keys(&graph, a).await, Vec::<String>::new());
    assert_eq!(name_keys(&graph, b).await, vec!["bea bell", "zed rook"]);
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn two_records_claiming_one_identifier_at_once_leave_one() {
    let graph = fresh().await;
    let barrier = Arc::new(Barrier::new(2));
    let mut tasks = Vec::new();
    for _ in 0..2 {
        let (graph, barrier) = (graph.clone(), barrier.clone());
        tasks.push(tokio::spawn(async move {
            barrier.wait().await;
            one(&graph, || WriteOp::Create { plugin: gx(), entity: "Person".into(), payload: person("urn:test:same", &[]) }).await
        }));
    }
    let mut results = Vec::new();
    for t in tasks {
        results.push(t.await.unwrap());
    }
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1, "{results:?}");
    assert!(results.iter().any(|r| matches!(r, Err(WriteError::Invalid(_)))), "{results:?}");
    assert_eq!(count(&graph, "MATCH (n:Obj {_entity: 'Person'}) RETURN count(n) AS c").await, 1);
}

// ---------------------------------------------------------------------
// Retries and poisoning
// ---------------------------------------------------------------------

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn a_forced_deadlock_is_retried_and_both_succeed() {
    let graph = fresh().await;
    let a = create(&graph, "Person", person("urn:test:da", &[])).await;
    let b = create(&graph, "Person", person("urn:test:db", &[])).await;
    let barrier = Arc::new(Barrier::new(2));
    let attempts = Arc::new(AtomicUsize::new(0));
    let mut tasks = Vec::new();
    for (first, second) in [(a, b), (b, a)] {
        let (graph, barrier, attempts) = (graph.clone(), barrier.clone(), attempts.clone());
        tasks.push(tokio::spawn(async move {
            write::transact(&graph, spec(), |ctx: &Ctx| {
                let (barrier, attempts) = (barrier.clone(), attempts.clone());
                Box::pin(async move {
                    let n = attempts.fetch_add(1, Ordering::SeqCst);
                    let mut c = ctx.lock().await;
                    nodes::lock(&mut c, &[first]).await?;
                    if n < 2 {
                        barrier.wait().await;
                    }
                    nodes::lock(&mut c, &[second]).await?;
                    Ok(())
                })
            })
            .await
        }));
    }
    for t in tasks {
        t.await.unwrap().unwrap();
    }
    assert!(attempts.load(Ordering::SeqCst) >= 3, "one side should have been retried");
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn invalid_is_not_retried_and_a_poisoned_attempt_fails_fast() {
    let graph = fresh().await;
    let attempts = Arc::new(AtomicUsize::new(0));
    let r = write::transact(&graph, spec(), |ctx: &Ctx| {
        let attempts = attempts.clone();
        Box::pin(async move {
            attempts.fetch_add(1, Ordering::SeqCst);
            write::apply(ctx, WriteOp::Create { plugin: gx(), entity: "Person".into(), payload: json!({ "nope": 1 }) }).await
        })
    })
    .await;
    assert!(matches!(r, Err(WriteError::Invalid(_))), "{r:?}");
    assert_eq!(attempts.load(Ordering::SeqCst), 1);

    let p = create(&graph, "Person", person("urn:test:poison", &[])).await;
    let r = write::transact(&graph, spec(), |ctx: &Ctx| {
        Box::pin(async move {
            let mut c = ctx.lock().await;
            let clash = query!("CREATE (:Obj {_id: $id})").param("id", p.to_string());
            let first = c.write(clash).await;
            assert!(matches!(first, Err(WriteError::Database(_))), "{first:?}");
            let then = c.read(query!("MATCH (n:Obj) RETURN count(n) AS c")).await;
            assert!(matches!(then, Err(WriteError::Poisoned)), "{then:?}");
            drop(c);
            let after = write::apply(ctx, WriteOp::Delete { id: p, expect_rev: None }).await;
            assert!(matches!(after, Err(WriteError::Poisoned)), "{after:?}");
            Ok(())
        })
    })
    .await;
    assert!(matches!(r, Err(WriteError::Poisoned)), "{r:?}");
    assert!(exists(&graph, p).await);
}

// ---------------------------------------------------------------------
// Delete
// ---------------------------------------------------------------------

async fn artifact_with_media(graph: &Graph, identifier: &str) -> (ObjId, ObjId) {
    let file = stemma_server::blobs::put_bytes(format!("a photograph for {identifier}").into_bytes()).await.unwrap();
    let art = create(
        graph,
        "Artifact",
        json!({ "identifiers": [ { "type": "Primary", "value": identifier } ], "type": "Photograph",
                "media": [ { "mime": "image/jpeg", "data": file.hash } ] }),
    )
    .await;
    let media = ids(graph, "MATCH (a:Obj {_id: $id})-[:HAS_VALUE {name: 'media'}]->(m:Obj) RETURN m._id AS id", art).await[0];
    (art, media)
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn deleting_media_someone_points_at_is_blocked() {
    let graph = fresh().await;
    let (art, media) = artifact_with_media(&graph, "urn:test:art").await;
    let p = create(
        &graph,
        "Person",
        json!({ "subject": { "conclusion": {}, "artifacts": [ { "target": { "_id": media.to_string() } } ] } }),
    )
    .await;
    let r = one(&graph, || WriteOp::Delete { id: art, expect_rev: Some(1) }).await;
    let Err(WriteError::Blocked { blockers }) = r else { panic!("{r:?}") };
    assert_eq!(blockers.len(), 1);
    assert_eq!(blockers[0].entity, "MediaReference");
    assert_eq!(blockers[0].reason, "required");
    assert!(exists(&graph, art).await && exists(&graph, media).await && exists(&graph, p).await);
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn deleting_an_event_someone_took_part_in_is_blocked() {
    let graph = fresh().await;
    let ev = create(&graph, "Event", json!({ "subject": { "conclusion": {} }, "type": "Birth" })).await;
    create(
        &graph,
        "Person",
        json!({ "subject": { "conclusion": {} }, "events": [ { "edge": { "conclusion": {}, "type": "Principal" }, "target": { "_id": ev.to_string() } } ] }),
    )
    .await;
    let r = one(&graph, || WriteOp::Delete { id: ev, expect_rev: Some(1) }).await;
    let Err(WriteError::Blocked { blockers }) = r else { panic!("{r:?}") };
    assert_eq!(blockers[0].entity, "EventRole");
    assert_eq!(blockers[0].reason, "points_here");
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn deleting_a_person_unlinks_optional_refs_and_purges_everything() {
    let graph = fresh().await;
    let p = create(&graph, "Person", person("urn:test:gone", &["Gone Person"])).await;
    let agent = create(&graph, "Agent", json!({ "person": { "_id": p.to_string() } })).await;
    one(&graph, || patch_op(p, "names", Some(1), json!({ "add": [ { "conclusion": {}, "nameForms": [ { "fullText": "Second" } ] } ] })))
        .await
        .unwrap();
    let closure = count(&graph, "MATCH (n:Obj) RETURN count(n) AS c").await;
    assert!(closure > 2);

    one(&graph, || WriteOp::Delete { id: p, expect_rev: Some(2) }).await.unwrap();

    assert!(!exists(&graph, p).await);
    assert!(exists(&graph, agent).await);
    assert_eq!(rev(&graph, agent).await, 2, "unlinking writes the referrer");
    assert_eq!(count(&graph, "MATCH (:Obj {_entity: 'Agent'})-[:HAS_VALUE {name: 'person'}]->() RETURN count(*) AS c").await, 0);
    assert_eq!(count(&graph, "MATCH (n:Obj) WHERE n._entity IN ['Name', 'NameForm', 'Subject', 'Person'] RETURN count(n) AS c").await, 0);
    let p_id = p.to_string();
    assert_eq!(count(&graph, &format!("MATCH (c:Change {{_obj: '{p_id}'}}) RETURN count(c) AS c")).await, 0);
    assert_eq!(count(&graph, "MATCH (c:Change) WHERE c.new CONTAINS 'Second' OR c.old CONTAINS 'Second' RETURN count(c) AS c").await, 0);
    assert_eq!(count(&graph, "MATCH (k:IdentKey) WHERE k.k CONTAINS 'urn:test:gone' RETURN count(k) AS c").await, 0);
    assert_eq!(count(&graph, "MATCH (s:SearchKey) WHERE s.v CONTAINS 'gone' RETURN count(s) AS c").await, 0);
    let unlinked = count(
        &graph,
        &format!("MATCH (:Obj {{_entity: 'Agent'}})-[:HAS_CHANGE]->(c:Change {{field: 'person', old: '\\\"{p_id}\\\"'}}) RETURN count(c) AS c"),
    )
    .await;
    assert_eq!(unlinked, 1, "the unlink is recorded on the agent, by _id");
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn a_removed_name_leaves_no_trace_of_its_text() {
    let graph = fresh().await;
    let p = create(&graph, "Person", person("urn:test:hist", &["Kept Name"])).await;
    one(&graph, || patch_op(p, "names", Some(1), json!({ "add": [ { "conclusion": {}, "nameForms": [ { "fullText": "Secret Text" } ] } ] })))
        .await
        .unwrap();
    let secret = ids(&graph, NAMES, p).await[1];
    let form = ids(&graph, "MATCH (:Obj {_id: $id})-[:HAS_VALUE {name: 'nameForms'}]->(f:Obj) RETURN f._id AS id", secret).await[0];
    one(&graph, || patch_op(form, "fullText", Some(1), json!({ "set": "Secret Text Edited" }))).await.unwrap();
    assert_eq!(count(&graph, "MATCH (c:Change) WHERE c.new CONTAINS 'Secret' RETURN count(c) AS c").await, 1);

    one(&graph, || patch_op(p, "names", Some(2), json!({ "remove": [ { "_id": secret.to_string() } ] }))).await.unwrap();

    assert_eq!(count(&graph, "MATCH (c:Change) WHERE c.new CONTAINS 'Secret' OR c.old CONTAINS 'Secret' RETURN count(c) AS c").await, 0);
    assert!(!exists(&graph, secret).await && !exists(&graph, form).await);
    assert_eq!(name_keys(&graph, p).await, vec!["kept name"]);
    let removal = count(&graph, &format!("MATCH (c:Change {{_obj: '{p}', field: 'names', old: '\\\"{secret}\\\"'}}) RETURN count(c) AS c")).await;
    assert_eq!(removal, 1);

    let app = stemma_server::router(Arc::new(graph.clone()));
    let (status, page) = http(&app, Method::GET, &format!("/objects/{p}/_history?limit=2"), json!(null), &[]).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["items"].as_array().unwrap().len(), 2);
    assert_eq!(page["items"][0]["old"], json!(secret.to_string()), "newest first");
    let next = page["next"].as_str().unwrap();
    let (_, rest) = http(&app, Method::GET, &format!("/objects/{p}/_history?cursor={next}"), json!(null), &[]).await;
    assert_eq!(rest["items"].as_array().unwrap().len(), 1);
    assert_eq!(rest["items"][0]["op"], json!("create"));
}

// ---------------------------------------------------------------------
// Relink and move
// ---------------------------------------------------------------------

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn relink_moves_every_pointer_and_never_duplicates() {
    let graph = fresh().await;
    let a = create(&graph, "Person", person("urn:test:ra", &[])).await;
    let b = create(&graph, "Person", person("urn:test:rb", &[])).await;
    let c = create(&graph, "Person", person("urn:test:rc", &[])).await;
    let rel = create(
        &graph,
        "Relationship",
        json!({ "subject": { "conclusion": {} }, "type": "Couple", "person1": { "_id": b.to_string() }, "person2": { "_id": c.to_string() } }),
    )
    .await;
    let agent = create(&graph, "Agent", json!({ "person": { "_id": b.to_string() } })).await;
    one(&graph, || WriteOp::Relink { from: b, to: a }).await.unwrap();
    let p1 = ids(&graph, "MATCH (:Obj {_id: $id})-[:HAS_VALUE {name: 'person1'}]->(p:Obj) RETURN p._id AS id", rel).await;
    assert_eq!(p1, vec![a]);
    let ap = ids(&graph, "MATCH (:Obj {_id: $id})-[:HAS_VALUE {name: 'person'}]->(p:Obj) RETURN p._id AS id", agent).await;
    assert_eq!(ap, vec![a]);
    assert_eq!(rev(&graph, rel).await, 2);

    let ag1 = create(&graph, "Agent", json!({})).await;
    let ag2 = create(&graph, "Agent", json!({})).await;
    let src = create(&graph, "Source", json!({ "authors": [ { "_id": ag1.to_string() }, { "_id": ag2.to_string() } ] })).await;
    one(&graph, || WriteOp::Relink { from: ag2, to: ag1 }).await.unwrap();
    let authors = ids(&graph, "MATCH (:Obj {_id: $id})-[:HAS_VALUE {name: 'authors'}]->(p:Obj) RETURN p._id AS id", src).await;
    assert_eq!(authors, vec![ag1]);

    assert!(matches!(one(&graph, || WriteOp::Relink { from: a, to: a }).await, Err(WriteError::Invalid(_))));
    assert!(matches!(one(&graph, || WriteOp::Relink { from: a, to: ag1 }).await, Err(WriteError::Invalid(_))));
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn move_keeps_identity_and_refuses_what_it_must() {
    let graph = fresh().await;
    let a = create(&graph, "Person", person("urn:test:moa", &["Moved Name", "Stays"])).await;
    let b = create(&graph, "Person", person("urn:test:mob", &[])).await;
    let names = ids(&graph, NAMES, a).await;
    let name = names[0];
    one(&graph, || patch_op(name, "type", Some(1), json!({ "set": "BirthName" }))).await.unwrap();
    one(&graph, || WriteOp::Move { child: name, new_owner: b, field: "names".into() }).await.unwrap();
    assert_eq!(ids(&graph, NAMES, b).await, vec![name]);
    assert_eq!(count(&graph, &format!("MATCH (c:Change {{_obj: '{name}'}}) RETURN count(c) AS c")).await, 2);
    assert_eq!(name_keys(&graph, a).await, vec!["stays"]);
    assert_eq!(name_keys(&graph, b).await, vec!["moved name"]);

    let form = ids(&graph, "MATCH (:Obj {_id: $id})-[:HAS_VALUE {name: 'nameForms'}]->(f:Obj) RETURN f._id AS id", name).await[0];
    let cycle = one(&graph, || WriteOp::Move { child: name, new_owner: form, field: "parts".into() }).await;
    assert!(matches!(&cycle, Err(WriteError::Invalid(m)) if m.contains("inside itself")), "{cycle:?}");
    let root = one(&graph, || WriteOp::Move { child: a, new_owner: b, field: "names".into() }).await;
    assert!(matches!(root, Err(WriteError::Invalid(_))));
    let wrong = one(&graph, || WriteOp::Move { child: name, new_owner: b, field: "facts".into() }).await;
    assert!(matches!(wrong, Err(WriteError::Invalid(_))));

    let subj_a = ids(&graph, "MATCH (:Obj {_id: $id})-[:HAS_VALUE {name: 'subject'}]->(s:Obj) RETURN s._id AS id", a).await[0];
    one(&graph, || patch_op(subj_a, "identifiers", Some(1), json!({ "add": [ { "type": "Primary", "value": "urn:test:moa2" } ] })))
        .await
        .unwrap();
    let extra = ids(&graph, IDENTIFIERS, a).await[1];
    let subj_b = ids(&graph, "MATCH (:Obj {_id: $id})-[:HAS_VALUE {name: 'subject'}]->(s:Obj) RETURN s._id AS id", b).await[0];
    one(&graph, || WriteOp::Move { child: extra, new_owner: subj_b, field: "identifiers".into() }).await.unwrap();
    assert_eq!(lookup(&graph, "Person", "urn:test:moa2").await.unwrap(), b);
    assert_eq!(lookup(&graph, "Person", "urn:test:moa").await.unwrap(), a);
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn a_move_that_would_break_a_within_ref_is_refused() {
    let graph = fresh().await;
    let (art1, media) = artifact_with_media(&graph, "urn:test:w1").await;
    let art2 = create(&graph, "Artifact", json!({ "type": "Document" })).await;
    let src = create(
        &graph,
        "Source",
        json!({ "artifacts": [ { "artifact": { "_id": art1.to_string() }, "media": { "_id": media.to_string() } } ] }),
    )
    .await;
    let r = one(&graph, || WriteOp::Move { child: media, new_owner: art2, field: "media".into() }).await;
    assert!(matches!(&r, Err(WriteError::Invalid(m)) if m.contains("break")), "{r:?}");
    let still = ids(&graph, "MATCH (:Obj {_id: $id})-[:HAS_VALUE {name: 'media'}]->(m:Obj) RETURN m._id AS id", art1).await;
    assert_eq!(still, vec![media]);
    assert!(exists(&graph, src).await);

    let elsewhere = create(&graph, "Person", json!({ "subject": { "conclusion": {}, "artifacts": [ { "target": { "_id": media.to_string() } } ] } })).await;
    let r = one(&graph, || WriteOp::Delete { id: src, expect_rev: Some(1) }).await;
    r.unwrap();
    one(&graph, || WriteOp::Move { child: media, new_owner: art2, field: "media".into() }).await.unwrap();
    assert!(exists(&graph, elsewhere).await, "an entity-scoped within still holds after the move");
}

// ---------------------------------------------------------------------
// Batch, idempotency and identifiers, over HTTP
// ---------------------------------------------------------------------

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn batches_are_atomic_and_idempotent() {
    let graph = fresh().await;
    let app = stemma_server::router(Arc::new(graph.clone()));
    let good = json!({ "ops": [
        { "op": "create", "as": "$p1", "plugin": GX, "entity": "Person", "payload": person("urn:test:bp1", &["Batch One"]) },
        { "op": "create", "as": "$p2", "plugin": GX, "entity": "Person", "payload": person("urn:test:bp2", &[]) },
        { "op": "create", "plugin": GX, "entity": "Relationship", "payload": {
            "subject": { "conclusion": {} }, "person1": { "_id": "$p1" }, "person2": { "_id": "$p2" } } },
        { "op": "patch", "id": "$p2", "field": "names", "patch": { "add": [ { "conclusion": {}, "nameForms": [ { "fullText": "Batch Two" } ] } ] } }
    ]});
    let key = [("idempotency-key", "batch-1")];
    let (status, first) = http(&app, Method::POST, "/batch", good.clone(), &key).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first["results"].as_array().unwrap().len(), 4);
    let p2: ObjId = first["results"][1]["_id"].as_str().unwrap().parse().unwrap();
    assert_eq!(rev(&graph, p2).await, 1);

    let (status, again) = http(&app, Method::POST, "/batch", good.clone(), &key).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again, first, "a repeat returns the stored outcome");
    assert_eq!(count(&graph, "MATCH (n:Obj {_entity: 'Person'}) RETURN count(n) AS c").await, 2);

    let (status, body) = http(&app, Method::POST, "/batch", json!({ "ops": [] }), &key).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");

    let bad = json!({ "ops": [
        { "op": "create", "as": "$p", "plugin": GX, "entity": "Person", "payload": person("urn:test:bp3", &[]) },
        { "op": "create", "plugin": GX, "entity": "Person", "payload": person("urn:test:bp1", &[]) }
    ]});
    let (status, body) = http(&app, Method::POST, "/batch", bad, &[]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"]["index"], json!(1));
    assert_eq!(count(&graph, "MATCH (n:Obj {_entity: 'Person'}) RETURN count(n) AS c").await, 2, "nothing from the failed batch stays");

    let p1 = first["results"][0]["_id"].as_str().unwrap().to_string();
    let (status, _) = http(&app, Method::DELETE, &format!("/objects/{p1}"), json!(null), &[("if-match", "\"1\"")]).await;
    assert_eq!(status, StatusCode::CONFLICT, "the relationship needs person1");
    let rel = first["results"][2]["_id"].as_str().unwrap().to_string();
    let (status, _) = http(&app, Method::DELETE, &format!("/objects/{rel}"), json!(null), &[("if-match", "\"1\"")]).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(count(&graph, "MATCH (i:Idem) RETURN count(i) AS c").await, 0, "records mentioning a deleted _id are purged");
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn identifiers_are_unique_and_follow_patches() {
    let graph = fresh().await;
    let app = stemma_server::router(Arc::new(graph.clone()));
    let create_url = format!("/plugins/{GX_PATH}/objects/Person");
    let (status, body) = http(&app, Method::POST, &create_url, person("urn:test:id1", &["Id One"]), &[]).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let p: ObjId = body["_id"].as_str().unwrap().parse().unwrap();
    let (status, body) = http(&app, Method::POST, &create_url, person("URN:test:id1", &[]), &[]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "a duplicate identifier is refused: {body}");

    let ident = ids(&graph, IDENTIFIERS, p).await[0];
    let (status, body) = http(&app, Method::PATCH, &format!("/objects/{ident}/value"), json!({ "set": "urn:test:id2" }), &[("if-match", "1")]).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["_rev"], json!(2));
    let (status, found) = http(&app, Method::from_bytes(b"QUERY").unwrap(), &format!("{create_url}/urn:test:id2"), json!(["names"]), &[]).await;
    assert_eq!(status, StatusCode::OK, "since phase 3 a bare entity field is read collapsed: {found}");
    assert_eq!(found["names"][0]["_entity"], json!("Name"));
    let sel = json!([ { "field": "names", "select": [ { "field": "nameForms", "select": ["fullText"] } ] } ]);
    let (status, found) = http(&app, Method::from_bytes(b"QUERY").unwrap(), &format!("{create_url}/urn:test:id2"), sel.clone(), &[]).await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(found["_id"], json!(p.to_string()));
    let (status, _) = http(&app, Method::from_bytes(b"QUERY").unwrap(), &format!("{create_url}/urn:test:id1"), sel, &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "the old identifier no longer finds it");

    let (status, body) = http(&app, Method::POST, &create_url, person("urn:test:id1", &[]), &[("idempotency-key", "k1")]).await;
    assert_eq!(status, StatusCode::CREATED, "the old identifier is free again: {body}");
    let (status, again) = http(&app, Method::POST, &create_url, person("urn:test:id1", &[]), &[("idempotency-key", "k1")]).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(again, body);
    let (status, _) = http(&app, Method::PATCH, &format!("/objects/{p}/names"), json!({ "add": [] }), &[("if-match", "\"7\"")]).await;
    assert_eq!(status, StatusCode::CONFLICT, "a stale If-Match is refused");
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn reindex_rebuilds_every_key() {
    let graph = fresh().await;
    let p = create(&graph, "Person", person("urn:test:ri", &["Müller"])).await;
    create(
        &graph,
        "Event",
        json!({ "subject": { "conclusion": {} }, "type": "Birth", "date": { "value": "A+1855" } }),
    )
    .await;
    graph.run(neo4rs::query("MATCH (s:SearchKey) DETACH DELETE s")).await.unwrap();
    let n = stemma_server::admin::reindex(&graph, Some(GX)).await.unwrap();
    assert_eq!(n, 2);
    assert_eq!(name_keys(&graph, p).await, vec!["muller"]);
    assert_eq!(count(&graph, "MATCH (s:SearchKey {key: 'date'}) WHERE s.v < s.v2 RETURN count(s) AS c").await, 1);
    assert_eq!(count(&graph, "MATCH (s:SearchKey {key: 'type', v: 'Birth'}) RETURN count(s) AS c").await, 1);
}