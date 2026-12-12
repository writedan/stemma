/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Phase 1 acceptance tests that need Neo4j 5. They share one database, so
//! run them one at a time:
//!
//! ```sh
//! docker compose up -d --wait
//! cargo test -p stemma-server --test install -- --ignored --test-threads=1
//! ```
//!
//! **Each test deletes everything in the database first.**

use neo4rs::{BoltType, ConfigBuilder, Graph};
use std::collections::BTreeMap;
use stemma_server::install::{self, Publication};
use stemma_server::schema::{self, PluginId};

const GEDCOMX_ID: &str = "github.com/writedan/stemma-gedcomx";
const LEGACY: &str = include_str!("fixtures/legacy-gedcomx.cypher");

async fn fresh() -> Graph {
    dotenv::from_path(concat!(env!("CARGO_MANIFEST_DIR"), "/../.env")).ok();
    let var = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} must be set (backend/.env)"));
    let config = ConfigBuilder::default()
        .uri(var("NEO4J_URI"))
        .user(var("NEO4J_USER"))
        .password(var("NEO4J_PASSWORD"))
        .build()
        .unwrap();
    let graph = Graph::connect(config).await.unwrap();
    graph.run(neo4rs::query("MATCH (n) DETACH DELETE n")).await.unwrap();
    install::ensure_host_scalars(&graph).await.unwrap();
    install::load_cache(&graph).await.unwrap();
    graph
}

fn statements(cypher: &str) -> Vec<String> {
    cypher
        .split(";\n")
        .map(|s| s.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n"))
        .map(|s| s.trim().trim_end_matches(';').trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn legacy_scalar(name: &str) -> &str {
    match name {
        "String" => "string",
        "Bytes" => "blob",
        "Uri" => "uri",
        "LanguageTag" => "language",
        "DateRepr" => "date",
        "Timestamp" => "timestamp",
        "u64" | "usize" => "int",
        "f64" => "float",
        "Point" => "point",
        other => other,
    }
}

fn show(v: &BoltType) -> String {
    match v {
        BoltType::String(s) => format!("{:?}", s.value.split_whitespace().collect::<Vec<_>>().join(" ")),
        BoltType::Boolean(b) => b.value.to_string(),
        BoltType::Integer(i) => i.value.to_string(),
        BoltType::List(l) => format!("[{}]", l.value.iter().map(show).collect::<Vec<_>>().join(",")),
        other => format!("{other:?}"),
    }
}

/// Every schema node and relationship in one plugin's space (`None` for the
/// legacy, unstamped nodes), as comparable text.
async fn shape(graph: &Graph, plugin: Option<&str>) -> (Vec<String>, Vec<String>) {
    let filter = match plugin {
        Some(_) => "a.plugin = $plugin",
        None => "a.plugin IS NULL AND a.scheme = 1",
    };
    let node_key = |labels: &[String], props: &BTreeMap<String, BoltType>| -> String {
        let label = labels.iter().find(|l| l.starts_with("Scheme")).cloned().unwrap_or_default();
        let get = |k: &str| props.get(k).map(show).unwrap_or_default().trim_matches('"').to_string();
        match label.as_str() {
            "SchemeScalar" => format!("Scalar:{}", legacy_scalar(&get("name"))),
            "SchemeHop" => format!("Hop:{}.{}#{}", get("owner"), get("field"), get("order")),
            other => format!("{other}:{}", get("name")),
        }
    };
    let props_text = |props: &BTreeMap<String, BoltType>, skip: &[&str]| -> String {
        props
            .iter()
            .filter(|(k, _)| !["plugin", "scheme"].contains(&k.as_str()) && !skip.contains(&k.as_str()))
            .map(|(k, v)| format!("{k}={}", show(v)))
            .collect::<Vec<_>>()
            .join(",")
    };

    let mut q = neo4rs::query(&format!(
        "MATCH (a) WHERE {filter} AND (a:SchemeEntity OR a:SchemeType OR a:SchemeHop OR a:SchemeTrigger) \
         RETURN labels(a) AS l, properties(a) AS p"
    ));
    if let Some(p) = plugin {
        q = q.param("plugin", p);
    }
    let mut rows = graph.execute(q).await.unwrap();
    let mut nodes = Vec::new();
    while let Some(r) = rows.next().await.unwrap() {
        let labels: Vec<String> = r.get("l").unwrap();
        let props: BTreeMap<String, BoltType> = r.get("p").unwrap();
        nodes.push(format!("{}|{}", node_key(&labels, &props), props_text(&props, &[])));
    }

    let mut q = neo4rs::query(&format!(
        "MATCH (a)-[r]->(b) WHERE {filter} RETURN labels(a) AS la, properties(a) AS pa, type(r) AS t, \
         properties(r) AS pr, labels(b) AS lb, properties(b) AS pb"
    ));
    if let Some(p) = plugin {
        q = q.param("plugin", p);
    }
    let mut rows = graph.execute(q).await.unwrap();
    let mut rels = Vec::new();
    while let Some(r) = rows.next().await.unwrap() {
        let la: Vec<String> = r.get("la").unwrap();
        let pa: BTreeMap<String, BoltType> = r.get("pa").unwrap();
        let lb: Vec<String> = r.get("lb").unwrap();
        let pb: BTreeMap<String, BoltType> = r.get("pb").unwrap();
        let t: String = r.get("t").unwrap();
        let mut pr: BTreeMap<String, BoltType> = r.get("pr").unwrap();
        let from = node_key(&la, &pa);
        if plugin.is_none() && from == "SchemeEntity:Identifier" && pr.get("name").map(show).as_deref() == Some("\"value\"") {
            pr.insert("generate".into(), BoltType::from("uuidUrn"));
        }
        let end_props = if lb.iter().any(|l| l == "SchemeScalar") { String::new() } else { props_text(&pb, &[]) };
        rels.push(format!("{from} -[{t}|{}]-> {}|{end_props}", props_text(&pr, &[]), node_key(&lb, &pb)));
    }
    nodes.sort();
    rels.sort();
    (nodes, rels)
}

fn assert_same(what: &str, legacy: &[String], ours: &[String]) {
    let mut extra: Vec<&String> = ours.iter().collect();
    let mut missing = Vec::new();
    for l in legacy {
        match extra.iter().position(|o| *o == l) {
            Some(i) => {
                extra.remove(i);
            }
            None => missing.push(l),
        }
    }
    assert!(missing.is_empty() && extra.is_empty(), "{what} differ.\nmissing: {missing:#?}\nextra: {extra:#?}");
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn gedcomx_installs_like_the_legacy_generator() {
    let graph = fresh().await;
    for stmt in statements(LEGACY) {
        graph.run(neo4rs::query(&stmt)).await.unwrap_or_else(|e| panic!("legacy statement failed: {e}\n{stmt}"));
    }

    let dir = stemma_server::plugins::load_dir(std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../plugins/gedcomx"
    )))
    .unwrap();
    let publication = stemma_server::plugins::install_dir(&graph, &dir).await.unwrap();
    assert_eq!(publication, Publication::New { scheme: 1 });

    let (legacy_nodes, legacy_rels) = shape(&graph, None).await;
    let (nodes, rels) = shape(&graph, Some(GEDCOMX_ID)).await;
    assert!(legacy_rels.len() > 400, "the legacy schema didn't install: {} relationships", legacy_rels.len());
    assert_same("nodes", &legacy_nodes, &nodes);
    assert_same("relationships", &legacy_rels, &rels);

    let mut rows = graph
        .execute(
            neo4rs::query("MATCH (s:Scheme {plugin: $p}) RETURN s.scheme AS scheme, s.source AS source, s.hash AS hash, s.pins AS pins, s.ir AS ir")
                .param("p", GEDCOMX_ID),
        )
        .await
        .unwrap();
    let row = rows.next().await.unwrap().expect("a :Scheme node");
    assert_eq!(row.get::<i64>("scheme").unwrap(), 1);
    assert_eq!(row.get::<String>("source").unwrap(), "1.0.0");
    assert_eq!(row.get::<String>("hash").unwrap(), stemma_scheme::structural_hash(&dir.schema));
    assert_eq!(row.get::<String>("pins").unwrap(), "{}");
    let ir: stemma_scheme::Schema = serde_json::from_str(&row.get::<String>("ir").unwrap()).unwrap();
    assert_eq!(ir, dir.schema);
    assert!(rows.next().await.unwrap().is_none(), "only one :Scheme node");

    let host = graph
        .execute(neo4rs::query("MATCH (n:SchemeScalar {plugin: 'host', scheme: 0}) RETURN count(n) AS c"))
        .await
        .unwrap()
        .next()
        .await
        .unwrap()
        .unwrap()
        .get::<i64>("c")
        .unwrap();
    assert_eq!(host, 10);
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn metadata_changes_stay_in_place_and_structural_changes_publish() {
    let graph = fresh().await;
    let id = PluginId::new("github.com/test/meta");
    let v1 = stemma_scheme::parse("/// Old words.\nentity Thing { id: host::uri identify generate(\"uuid\") }").unwrap();
    let reworded = stemma_scheme::parse(
        "/// New words.\nentity Thing (display = \"A thing\") { /// The ID.\n id: host::uri identify generate(\"uuid\") }",
    )
    .unwrap();
    let grown = stemma_scheme::parse(
        "/// New words.\nentity Thing { id: host::uri identify generate(\"uuid\"), note: host::string opt }",
    )
    .unwrap();

    assert_eq!(install::publish(&graph, &id, &v1, "1.0.0").await.unwrap(), Publication::New { scheme: 1 });
    assert_eq!(install::publish(&graph, &id, &v1, "1.0.1").await.unwrap(), Publication::Unchanged { scheme: 1 });
    assert_eq!(install::publish(&graph, &id, &reworded, "1.0.2").await.unwrap(), Publication::MetadataUpdated { scheme: 1 });

    let one = |cypher: &str| {
        let graph = graph.clone();
        let cypher = cypher.to_string();
        async move {
            let mut rows = graph.execute(neo4rs::query(&cypher)).await.unwrap();
            rows.next().await.unwrap().unwrap()
        }
    };
    let row = one("MATCH (e:SchemeEntity {plugin: 'github.com/test/meta', scheme: 1, name: 'Thing'})-[r:HAS_FIELD {name: 'id'}]->() \
                   RETURN e.description AS d, e.display AS l, r.description AS fd, count(*) AS c").await;
    assert_eq!(row.get::<String>("d").unwrap(), "New words.");
    assert_eq!(row.get::<String>("l").unwrap(), "A thing");
    assert_eq!(row.get::<String>("fd").unwrap(), "The ID.");
    assert_eq!(one("MATCH (s:Scheme {plugin: 'github.com/test/meta'}) RETURN count(s) AS c").await.get::<i64>("c").unwrap(), 1);

    assert_eq!(install::publish(&graph, &id, &grown, "2.0.0").await.unwrap(), Publication::New { scheme: 2 });
    assert_eq!(one("MATCH (s:Scheme {plugin: 'github.com/test/meta'}) RETURN count(s) AS c").await.get::<i64>("c").unwrap(), 2);
    assert_eq!(
        one("MATCH (e:SchemeEntity {plugin: 'github.com/test/meta', name: 'Thing'}) RETURN count(e) AS c").await.get::<i64>("c").unwrap(),
        2
    );

    schema::cache_replace(Vec::new());
    install::load_cache(&graph).await.unwrap();
    assert_eq!(schema::current_version(&id).unwrap(), 2);
    let old = schema::published(&id, 1).unwrap();
    assert_eq!(old.ir.entities[0].display.as_deref(), Some("A thing"));
    assert_eq!(old.source, "1.0.0");
    assert_eq!(schema::entity_fields(&id, "Thing", 1).unwrap().len(), 1);
    assert_eq!(schema::entity_fields(&id, "Thing", 2).unwrap().len(), 2);

    let broken = stemma_scheme::parse("entity Thing { id: Nope identify }").unwrap();
    let e = install::publish(&graph, &id, &broken, "3.0.0").await.unwrap_err();
    assert!(e.to_string().contains("does not resolve"), "{e}");
    assert_eq!(schema::current_version(&id).unwrap(), 2);
}

#[tokio::test]
#[ignore = "needs Neo4j 5"]
async fn dependencies_are_pinned_and_checked() {
    let graph = fresh().await;
    let base = PluginId::new("github.com/test/base");
    let user = PluginId::new("github.com/test/user");
    let b = stemma_scheme::parse("entity Person { id: host::uri identify generate(\"uuid\") }\ntype Kind { A(default) }").unwrap();
    install::publish(&graph, &base, &b, "1.0.0").await.unwrap();

    let u = stemma_scheme::parse(
        "use base = \"github.com/test/base\" ^1;\nentity Note { id: host::uri identify generate(\"uuid\"), about: base::Person opt ref, kind: base::KindType }",
    )
    .unwrap();
    assert_eq!(install::publish(&graph, &user, &u, "1.0.0").await.unwrap(), Publication::New { scheme: 1 });
    assert_eq!(schema::published(&user, 1).unwrap().pins.get("github.com/test/base"), Some(&1));

    let mut rows = graph
        .execute(neo4rs::query(
            "MATCH (:SchemeEntity {plugin: 'github.com/test/user', name: 'Note'})-[r:HAS_FIELD]->(t) \
             RETURN r.name AS n, t.plugin AS p, t.scheme AS s, r.byName AS byName ORDER BY n",
        ))
        .await
        .unwrap();
    let mut seen = Vec::new();
    while let Some(r) = rows.next().await.unwrap() {
        seen.push((r.get::<String>("n").unwrap(), r.get::<String>("p").unwrap(), r.get::<i64>("s").unwrap(), r.get::<Option<bool>>("byName").unwrap()));
    }
    assert_eq!(
        seen,
        vec![
            ("about".to_string(), "github.com/test/base".to_string(), 1, Some(true)),
            ("id".to_string(), "host".to_string(), 0, None),
            ("kind".to_string(), "github.com/test/base".to_string(), 1, None),
        ]
    );

    let fields = schema::entity_fields(&user, "Note", 1).unwrap();
    let kind = fields.iter().find(|f| f.name == "kind").unwrap();
    assert_eq!(kind.target, schema::FieldTarget::Type { plugin: base.clone(), name: "KindType".into(), version: 1 });

    let missing = stemma_scheme::parse("use gone = \"github.com/test/gone\" ^1;\nentity X { y: gone::Y opt }").unwrap();
    let e = install::publish(&graph, &PluginId::new("github.com/test/x"), &missing, "1.0.0").await.unwrap_err();
    assert!(e.to_string().contains("isn't installed"), "{e}");
}