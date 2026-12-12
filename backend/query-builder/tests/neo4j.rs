/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Execution tests for the phase 1a additions. They need Neo4j 5 (see
//! `backend/docker-compose.yml`) and are `#[ignore]`d:
//!
//! ```sh
//! cargo test -p query-builder --features neo4rs --test neo4j -- --ignored --test-threads=1
//! ```
//!
//! Each test only touches nodes labelled `QbTest`.

#![cfg(feature = "neo4rs")]

use neo4rs::{ConfigBuilder, Graph};
use query_builder::neo4rs::{ensure, execute, execute_in, ErrorKind};
use query_builder::schema::SchemaOp;
use query_builder::values::{PropertyValue, RowValue};
use query_builder::query;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

async fn connect() -> Graph {
    dotenv::from_path(concat!(env!("CARGO_MANIFEST_DIR"), "/../.env")).ok();
    let var = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} must be set (backend/.env)"));
    let config = ConfigBuilder::default()
        .uri(var("NEO4J_URI"))
        .user(var("NEO4J_USER"))
        .password(var("NEO4J_PASSWORD"))
        .build()
        .unwrap();
    let graph = Graph::connect(config).await.unwrap();
    execute(&graph, &query!("MATCH (n:QbTest) DETACH DELETE n")).await.unwrap();
    graph
}

fn int(v: &RowValue) -> i64 {
    match v {
        RowValue::Scalar(PropertyValue::Integer(i)) => *i,
        other => panic!("expected an integer, got {other:?}"),
    }
}

fn row(pairs: &[(&str, PropertyValue)]) -> BTreeMap<String, PropertyValue> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn unwind_map_rows_and_multiple_labels() {
    let graph = connect().await;
    let rows = PropertyValue::MapArray(vec![
        row(&[("id", "a".into()), ("name", "Alice".into())]),
        row(&[("id", "b".into()), ("name", "Bob".into())]),
    ]);
    let q = query!("UNWIND $rows AS row CREATE (n:QbTest:`github.com/x/y::Person` {id: row.id}) SET n.name = row.name")
        .param("rows", rows);
    execute(&graph, &q).await.unwrap();

    let r = execute(
        &graph,
        &query!("MATCH (n:QbTest:`github.com/x/y::Person`) RETURN n ORDER BY n.id"),
    )
    .await
    .unwrap();
    assert_eq!(r.len(), 2);
    let n = r.nodes_for("n").into_iter().next().unwrap();
    assert!(n.labels.contains(&"QbTest".to_string()));
    assert!(n.labels.contains(&"github.com/x/y::Person".to_string()));
    assert_eq!(n.properties["name"], PropertyValue::from("Alice"));
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn exists_subqueries_filter() {
    let graph = connect().await;
    execute(
        &graph,
        &query!("CREATE (a:QbTest {k: 'a'})-[:R]->(b:QbTest {k: 'b'}), (c:QbTest {k: 'c'})"),
    )
    .await
    .unwrap();
    let r = execute(
        &graph,
        &query!("MATCH (n:QbTest) WHERE EXISTS { MATCH (n)-[:R]->(m:QbTest) WHERE m.k = 'b' } RETURN n.k AS k"),
    )
    .await
    .unwrap();
    assert_eq!(r.len(), 1);
    let r = execute(
        &graph,
        &query!("MATCH (n:QbTest) WHERE NOT EXISTS { MATCH (n)-[:R]-() } RETURN n.k AS k"),
    )
    .await
    .unwrap();
    assert_eq!(r.len(), 1);
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn lock_blocks_a_second_transaction_until_commit() {
    let graph = Arc::new(connect().await);
    execute(&graph, &query!("CREATE (:QbTest {k: 'locked', v: 0})")).await.unwrap();

    let lock = || query!("MATCH (n:QbTest {k: 'locked'}) LOCK n WITH n RETURN n.v AS v");
    let mut first = graph.start_txn().await.unwrap();
    execute_in(&mut first, &lock()).await.unwrap();

    let g = graph.clone();
    let second = tokio::spawn(async move {
        let mut txn = g.start_txn().await.unwrap();
        let r = execute_in(&mut txn, &lock()).await.unwrap();
        let seen = int(&r.rows[0].columns["v"]);
        txn.commit().await.unwrap();
        seen
    });

    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!second.is_finished(), "the second LOCK should wait for the first transaction");

    execute_in(&mut first, &query!("MATCH (n:QbTest {k: 'locked'}) SET n.v = 1")).await.unwrap();
    first.commit().await.unwrap();

    let seen = tokio::time::timeout(Duration::from_secs(10), second).await.unwrap().unwrap();
    assert_eq!(seen, 1, "the second transaction should read the first one's committed write");
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn ensure_is_idempotent_and_violations_are_classified() {
    let graph = connect().await;
    let ops = [
        SchemaOp::Unique { label: "QbTestKey".into(), prop: "k".into() },
        SchemaOp::Index { label: "QbTest".into(), props: vec!["k".into(), "v".into()] },
    ];
    ensure(&graph, &ops).await.unwrap();
    ensure(&graph, &ops).await.unwrap();

    execute(&graph, &query!("MATCH (n:QbTestKey) DETACH DELETE n")).await.unwrap();
    let create = || query!("CREATE (:QbTestKey {k: $k})").param("k", "dup");
    execute(&graph, &create()).await.unwrap();
    let e = execute(&graph, &create()).await.unwrap_err();
    assert!(matches!(e.kind(), ErrorKind::ConstraintViolation { .. }), "{e:?}");
    let info = e.constraint().expect("constraint details");
    assert_eq!(info.label.as_deref(), Some("QbTestKey"));
    assert_eq!(info.property.as_deref(), Some("k"));
    execute(&graph, &query!("MATCH (n:QbTestKey) DETACH DELETE n")).await.unwrap();
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn uncommitted_transactions_are_invisible_and_roll_back() {
    let graph = connect().await;
    let mut txn = graph.start_txn().await.unwrap();
    execute_in(&mut txn, &query!("CREATE (:QbTest {k: 'tx'})")).await.unwrap();
    let inside = execute_in(&mut txn, &query!("MATCH (n:QbTest {k: 'tx'}) RETURN count(n) AS c")).await.unwrap();
    assert_eq!(int(&inside.rows[0].columns["c"]), 1);
    txn.rollback().await.unwrap();
    let after = execute(&graph, &query!("MATCH (n:QbTest {k: 'tx'}) RETURN count(n) AS c")).await.unwrap();
    assert_eq!(int(&after.rows[0].columns["c"]), 0);
}