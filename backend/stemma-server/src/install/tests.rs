/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The install plan for stemma-default must describe the same graph the old
//! `scheme!` generator did (`tests/fixtures/legacy-gedcomx.cypher`, its
//! output at `5c64232`), apart from the planned changes: every node gains
//! `plugin`, scalars are the host's, and `Identifier.value` generates
//! `uuidUrn`. Both sides are reduced to the same text form (nodes by label
//! and name, relationships with their properties) and compared as
//! multisets, so this needs no database. `tests/install.rs` makes the same
//! comparison against a real Neo4j.
//!
//! The schema compared is stemma-default's as it stood when it was checked
//! against the generator (`tests/fixtures/phase1-schema.scheme`): its later
//! changes are its own, and the generator knew nothing of them.

use super::*;
use regex::Regex;
use std::collections::BTreeMap;

const LEGACY: &str = include_str!("../../tests/fixtures/legacy-gedcomx.cypher");
const DEFAULT_SCHEMA: &str = include_str!("../../tests/fixtures/phase1-schema.scheme");
const PLUGIN: &str = "github.com/writedan/stemma-default";

#[derive(Debug, Default)]
struct Shape {
    entities: Vec<String>,
    types: Vec<String>,
    variants: Vec<String>,
    hops: Vec<String>,
    triggers: Vec<String>,
    rels: Vec<String>,
}

impl Shape {
    fn sort(mut self) -> Self {
        for v in [&mut self.entities, &mut self.types, &mut self.variants, &mut self.hops, &mut self.triggers, &mut self.rels] {
            v.sort();
        }
        self
    }
}

fn norm_text(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn legacy_scalar(name: &str) -> String {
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
        other => panic!("unknown legacy scalar {other}"),
    }
    .to_string()
}

#[derive(Debug, Clone, PartialEq)]
enum V {
    S(String),
    B(bool),
    I(i64),
    L(Vec<String>),
    Null,
}

impl V {
    fn show(&self) -> String {
        match self {
            V::S(s) => format!("{:?}", norm_text(s)),
            V::B(b) => b.to_string(),
            V::I(i) => i.to_string(),
            V::L(l) => format!("{l:?}"),
            V::Null => "null".into(),
        }
    }
}

fn props_text(props: &BTreeMap<String, V>, skip: &[&str]) -> String {
    props
        .iter()
        .filter(|(k, v)| !skip.contains(&k.as_str()) && **v != V::Null)
        .map(|(k, v)| format!("{k}={}", v.show()))
        .collect::<Vec<_>>()
        .join(",")
}

/// Swaps every string literal for `"#n"` so the patterns below never trip
/// over brackets or commas inside descriptions.
fn mask(stmt: &str) -> (String, Vec<String>) {
    let mut out = String::new();
    let mut strings = Vec::new();
    let mut chars = stmt.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '"' {
            out.push(c);
            continue;
        }
        let mut s = String::new();
        while let Some(c) = chars.next() {
            match c {
                '\\' => s.push(chars.next().unwrap()),
                '"' => break,
                c => s.push(c),
            }
        }
        out.push_str(&format!("\"#{}\"", strings.len()));
        strings.push(s);
    }
    (out, strings)
}

fn parse_props(text: &str, strings: &[String]) -> BTreeMap<String, V> {
    let mut out = BTreeMap::new();
    let mut depth = 0;
    let mut parts = Vec::new();
    let mut cur = String::new();
    for c in text.chars() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    parts.push(cur);
    let value = |v: &str| -> V {
        let v = v.trim();
        if let Some(i) = v.strip_prefix("\"#").and_then(|r| r.strip_suffix('"')) {
            V::S(strings[i.parse::<usize>().unwrap()].clone())
        } else if v == "true" || v == "false" {
            V::B(v == "true")
        } else if v == "null" {
            V::Null
        } else if let Some(inner) = v.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
            V::L(
                inner
                    .split(',')
                    .map(|x| x.trim())
                    .filter(|x| !x.is_empty())
                    .map(|x| match x.strip_prefix("\"#").and_then(|r| r.strip_suffix('"')) {
                        Some(i) => strings[i.parse::<usize>().unwrap()].clone(),
                        None => x.to_string(),
                    })
                    .collect(),
            )
        } else {
            V::I(v.parse().unwrap_or_else(|_| panic!("can't read {v}")))
        }
    };
    for p in parts {
        if let Some((k, v)) = p.split_once(':') {
            out.insert(k.trim().to_string(), value(v));
        }
    }
    out
}

fn node_key(label: &str, props: &BTreeMap<String, V>) -> String {
    let name = |k: &str| match props.get(k) {
        Some(V::S(s)) => s.clone(),
        Some(V::I(i)) => i.to_string(),
        other => panic!("node {label} has no {k}: {other:?}"),
    };
    match label {
        "SchemeScalar" => format!("Scalar:{}", legacy_scalar(&name("name"))),
        "SchemeHop" => format!("Hop:{}.{}#{}", name("owner"), name("field"), name("order")),
        "SchemeEntity" => format!("Entity:{}", name("name")),
        "SchemeType" => format!("Type:{}", name("name")),
        "SchemeTrigger" => format!("Trigger:{}", name("name")),
        other => panic!("unexpected label {other}"),
    }
}

fn legacy_shape() -> Shape {
    let node_re = Regex::new(r"\((\w*):(Scheme\w+) \{([^{}]*)\}\)").unwrap();
    let rel_re = Regex::new(r"MERGE \(([^()]*)\)(<-|-)\[:(\w+)(?: \{([^{}]*)\})?\](->|-)\(([^()]*)\)").unwrap();
    let set_re = Regex::new(r"SET (\w+)\.(\w+) = ([^,\n]+)").unwrap();
    let set_multi_re = Regex::new(r"(?m)^SET (\w+)\.direction = (.*)$").unwrap();
    let row_re = Regex::new(r"\{(name:[^{}]*)\}").unwrap();
    let mut shape = Shape::default();

    for raw in LEGACY.split(";\n") {
        let (stmt, strings) = mask(raw);
        if stmt.contains("MERGE (n:SchemeEntity") {
            for c in row_re.captures_iter(&stmt) {
                let p = parse_props(&c[1], &strings);
                shape.entities.push(format!("{}|{}", node_key("SchemeEntity", &p), props_text(&p, &["name"])));
            }
            continue;
        }
        if stmt.contains("MERGE (n:SchemeType {scheme:1, name:s.name})") {
            for c in row_re.captures_iter(&stmt) {
                let p = parse_props(&c[1], &strings);
                shape.types.push(format!("{}|{}", node_key("SchemeType", &p), props_text(&p, &["name"])));
            }
            continue;
        }
        if stmt.contains("MERGE (n:SchemeScalar") {
            continue;
        }

        let mut vars: BTreeMap<String, String> = BTreeMap::new();
        let mut inline: BTreeMap<String, BTreeMap<String, V>> = BTreeMap::new();
        for c in node_re.captures_iter(&stmt) {
            let props = parse_props(&c[3], &strings);
            let key = node_key(&c[2], &props);
            if !c[1].is_empty() {
                vars.insert(c[1].to_string(), key.clone());
            }
            inline.insert(c[0].to_string(), props);
        }
        let resolve = |inner: &str| -> String {
            let inner = inner.trim();
            if let Some(k) = vars.get(inner) {
                return k.clone();
            }
            let whole = format!("({inner})");
            let c = node_re.captures(&whole).unwrap_or_else(|| panic!("can't read node {inner}"));
            node_key(&c[2], &parse_props(&c[3], &strings))
        };

        for c in rel_re.captures_iter(&stmt) {
            let left = resolve(&c[1]);
            let right = resolve(&c[6]);
            let (from, to) = if &c[2] == "<-" { (right.clone(), left.clone()) } else { (left.clone(), right.clone()) };
            let mut props = c.get(4).map(|m| parse_props(m.as_str(), &strings)).unwrap_or_default();
            if from == "Entity:Identifier" && props.get("name") == Some(&V::S("value".into())) {
                props.insert("generate".into(), V::S("uuidUrn".into()));
            }
            shape.rels.push(format!("{from} -[{}|{}]-> {to}", &c[3], props_text(&props, &[])));
            if &c[3] == "HAS_TYPE" {
                let child_inner = if &c[2] == "<-" { &c[1] } else { &c[6] };
                let whole = format!("({})", child_inner.trim());
                if let Some(n) = node_re.captures(&whole) {
                    let p = parse_props(&n[3], &strings);
                    shape.variants.push(format!("{from}>{to}|{}", props_text(&p, &["name", "scheme"])));
                }
            }
        }

        for c in set_multi_re.captures_iter(&stmt) {
            let line = format!("{}.direction = {}", &c[1], &c[2]);
            let props: BTreeMap<String, V> = line
                .split(", ")
                .map(|kv| {
                    let (k, v) = kv.split_once(" = ").unwrap();
                    let k = k.split('.').nth(1).unwrap().to_string();
                    (k.clone(), parse_props(&format!("{k}:{v}"), &strings).remove(&k).unwrap())
                })
                .collect();
            shape.hops.push(format!("{}|{}", vars[&c[1]], props_text(&props, &[])));
        }

        for c in set_re.captures_iter(&stmt) {
            if &c[1] == "t" && &c[2] == "via" {
                let key = &vars["t"];
                let node = inline
                    .iter()
                    .find(|(k, _)| k.starts_with("(t:SchemeTrigger"))
                    .map(|(_, p)| p.clone())
                    .unwrap();
                let mut p: BTreeMap<String, V> = node.into_iter().filter(|(k, _)| k == "entity").collect();
                p.insert("via".into(), V::B(c[3].trim() == "true"));
                shape.triggers.push(format!("{key}|{}", props_text(&p, &[])));
            }
        }
    }
    shape.sort()
}

fn pv(v: &PropertyValue) -> V {
    match v {
        PropertyValue::String(s) => V::S(s.clone()),
        PropertyValue::Boolean(b) => V::B(*b),
        PropertyValue::Integer(i) => V::I(*i),
        PropertyValue::StringArray(l) => V::L(l.clone()),
        PropertyValue::Null => V::Null,
        other => panic!("unexpected {other:?}"),
    }
}

fn text(row: &Row, k: &str) -> String {
    match row.get(k) {
        Some(PropertyValue::String(s)) => s.clone(),
        Some(PropertyValue::Integer(i)) => i.to_string(),
        other => panic!("row has no {k}: {other:?}"),
    }
}

fn label_key(label: &str, name: &str) -> String {
    match label {
        "SchemeEntity" => format!("Entity:{name}"),
        "SchemeType" => format!("Type:{name}"),
        "SchemeScalar" => format!("Scalar:{name}"),
        other => panic!("{other}"),
    }
}

fn pick(row: &Row, keys: &[&str]) -> BTreeMap<String, V> {
    keys.iter().filter_map(|k| row.get(*k).map(|v| (k.to_string(), pv(v)))).collect()
}

fn hop_key(row: &Row, order: &str) -> String {
    format!("Hop:{}.{}#{}", text(row, "owner"), text(row, "field"), text(row, order))
}

fn plan_shape(plan: &Plan) -> Shape {
    let mut shape = Shape::default();
    for r in plan.rows("entities") {
        shape.entities.push(format!("Entity:{}|{}", text(r, "name"), props_text(&pick(r, &["description", "display"]), &[])));
    }
    for r in plan.rows("types") {
        shape.types.push(format!("Type:{}|{}", text(r, "name"), props_text(&pick(r, &["description", "display", "exhaustive"]), &[])));
    }
    for step in &plan.steps {
        let label = step.name.split(':').nth(1).unwrap_or("");
        for r in &step.rows {
            let rel = |from: String, ty: &str, props: BTreeMap<String, V>, to: String| format!("{from} -[{ty}|{}]-> {to}", props_text(&props, &[]));
            match step.name.split(':').next().unwrap() {
                "fields" => {
                    let props = pick(
                        r,
                        &["name", "cardinality", "optional", "via", "identify", "auto", "kind", "ref", "within", "withinScope", "withinList", "generate", "derived", "path", "description", "display", "byName"],
                    );
                    shape.rels.push(rel(format!("Entity:{}", text(r, "owner")), "HAS_FIELD", props, label_key(label, &text(r, "tname"))));
                }
                "via targets" => shape.rels.push(rel(
                    format!("Entity:{}", text(r, "ename")),
                    "HAS_TARGET",
                    BTreeMap::new(),
                    label_key(label, &text(r, "tname")),
                )),
                "hops" => shape.hops.push(format!("{}|{}", hop_key(r, "order"), props_text(&pick(r, &["direction", "property", "cardinality", "optional"]), &[]))),
                "hop heads" => {
                    let mut p = BTreeMap::new();
                    p.insert("name".into(), V::S(text(r, "field")));
                    shape.rels.push(rel(format!("Entity:{}", text(r, "owner")), "HAS_DERIVED_PATH", p, hop_key(r, "order")));
                }
                "hop next" => shape.rels.push(rel(hop_key(r, "order"), "NEXT", BTreeMap::new(), hop_key(r, "next"))),
                "hop FROM" | "hop TO" => shape.rels.push(rel(
                    hop_key(r, "order"),
                    if step.name.starts_with("hop FROM") { "FROM" } else { "TO" },
                    BTreeMap::new(),
                    label_key(label, &text(r, "xname")),
                )),
                "variants" | "groups" => {
                    let from = format!("Type:{}", text(r, "parent"));
                    let to = format!("Type:{}", text(r, "name"));
                    shape.rels.push(rel(from.clone(), "HAS_TYPE", pick(r, &["default"]), to.clone()));
                    if step.name == "variants" {
                        shape.variants.push(format!("{from}>{to}|{}", props_text(&pick(r, &["description", "display"]), &[])));
                    }
                }
                "variant fields" => {
                    let mut p = pick(r, &["ref"]);
                    p.insert("name".into(), V::S(text(r, "field")));
                    p.insert("cardinality".into(), V::S("one".into()));
                    p.insert("optional".into(), V::B(false));
                    shape.rels.push(rel(format!("Type:{}", text(r, "name")), "HAS_FIELD", p, label_key(label, &text(r, "tname"))));
                }
                "triggers" => shape.triggers.push(format!("Trigger:{}|{}", text(r, "label"), props_text(&pick(r, &["via", "entity"]), &[]))),
                "trigger edges" | "trigger entities" | "trigger FROM" | "trigger TO" | "trigger kinds" => {
                    let (ty, props) = match step.name.split(':').next().unwrap() {
                        "trigger edges" => ("ON_EDGE", BTreeMap::new()),
                        "trigger entities" => ("ON_ENTITY", BTreeMap::new()),
                        "trigger kinds" => ("HAS_KIND", pick(r, &["property"])),
                        n if n.ends_with("FROM") => ("FROM", pick(r, &["field"])),
                        _ => ("TO", pick(r, &["field"])),
                    };
                    let target_label = if label.is_empty() {
                        if ty == "HAS_KIND" { "SchemeType" } else { "SchemeEntity" }
                    } else {
                        label
                    };
                    shape.rels.push(rel(format!("Trigger:{}", text(r, "label")), ty, props, label_key(target_label, &text(r, "xname"))));
                }
                "scalars" | "entities" | "types" | "scheme" => {}
                other => panic!("unexpected step {other}"),
            }
        }
    }
    shape.sort()
}

fn assert_same(what: &str, legacy: &[String], ours: &[String]) {
    let mut missing: Vec<&String> = Vec::new();
    let mut extra: Vec<&String> = ours.iter().collect();
    for l in legacy {
        match extra.iter().position(|o| *o == l) {
            Some(i) => {
                extra.remove(i);
            }
            None => missing.push(l),
        }
    }
    assert!(
        missing.is_empty() && extra.is_empty(),
        "{what} differ from the legacy generator.\nmissing ({}):\n  {}\nextra ({}):\n  {}",
        missing.len(),
        missing.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n  "),
        extra.len(),
        extra.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n  ")
    );
}

fn default_plan() -> Plan {
    let schema = stemma_scheme::parse(DEFAULT_SCHEMA).unwrap();
    plan(&PluginId::new(PLUGIN), 1, &schema, "1.0.0", &BTreeMap::new()).unwrap()
}

#[test]
fn the_plan_matches_the_legacy_generator() {
    let legacy = legacy_shape();
    let ours = plan_shape(&default_plan());
    assert!(legacy.rels.len() > 400, "legacy fixture read badly: {} relationships", legacy.rels.len());
    assert_same("entities", &legacy.entities, &ours.entities);
    assert_same("types", &legacy.types, &ours.types);
    assert_same("variants", &legacy.variants, &ours.variants);
    assert_same("derived-path hops", &legacy.hops, &ours.hops);
    assert_same("triggers", &legacy.triggers, &ours.triggers);
    assert_same("relationships", &legacy.rels, &ours.rels);
}

#[test]
fn every_plan_statement_is_valid_and_stamped() {
    let plan = default_plan();
    for step in &plan.steps {
        let q = step.query();
        q.check_params().unwrap_or_else(|e| panic!("{}: {e}", step.name));
        for r in &step.rows {
            assert_eq!(r.get("plugin").or(r.get("eplugin")), Some(&PropertyValue::String(PLUGIN.into())), "{}", step.name);
        }
    }
    let scheme = &plan.step("scheme").unwrap().rows[0];
    assert_eq!(scheme["source"], PropertyValue::String("1.0.0".into()));
    assert_eq!(scheme["hash"], PropertyValue::String(stemma_scheme::structural_hash(&stemma_scheme::parse(DEFAULT_SCHEMA).unwrap())));
    let host_targets: Vec<_> = plan.rows("fields:SchemeScalar").iter().map(|r| text(r, "tplugin")).collect();
    assert!(!host_targets.is_empty() && host_targets.iter().all(|p| p == "host"));
}

#[test]
fn metadata_plans_only_touch_labels() {
    let schema = stemma_scheme::parse(DEFAULT_SCHEMA).unwrap();
    let plan = metadata_plan(&PluginId::new(PLUGIN), 3, &schema).unwrap();
    for step in &plan.steps {
        assert!(!step.cypher.contains("MERGE") && !step.cypher.contains("CREATE"), "{}", step.name);
        step.query().check_params().unwrap();
    }
    assert!(plan.rows("metadata:fields").iter().all(|r| r["scheme"] == PropertyValue::Integer(3)));
}

#[test]
fn cross_plugin_targets_pin_the_dependency() {
    let dep_schema = stemma_scheme::parse("entity Person { id: host::uri identify }\ntype Kind { A(default) }").unwrap();
    let dep = Arc::new(Published {
        plugin: PluginId::new("github.com/x/dep"),
        scheme: 7,
        source: "1.2.0".into(),
        hash: stemma_scheme::structural_hash(&dep_schema),
        pins: BTreeMap::new(),
        ir: dep_schema,
    });
    let mine = stemma_scheme::parse(
        "use dep = \"github.com/x/dep\" ^1;\nentity Mine { owner: dep::Person ref, kind: dep::KindType, id: host::uri identify }",
    )
    .unwrap();
    let mut deps = BTreeMap::new();
    deps.insert("github.com/x/dep".to_string(), dep);
    let plan = plan(&PluginId::new("github.com/x/mine"), 2, &mine, "0.1.0", &deps).unwrap();
    let fields = plan.rows("fields:");
    let owner = fields.iter().find(|r| text(r, "name") == "owner").unwrap();
    assert_eq!(text(owner, "tplugin"), "github.com/x/dep");
    assert_eq!(owner["tscheme"], PropertyValue::Integer(7));
    assert_eq!(owner["byName"], PropertyValue::Boolean(true));
    let kind = fields.iter().find(|r| text(r, "name") == "kind").unwrap();
    assert_eq!(kind["byName"], PropertyValue::Null);
    let scheme = &plan.step("scheme").unwrap().rows[0];
    assert_eq!(scheme["pins"], PropertyValue::String("{\"github.com/x/dep\":7}".into()));
}