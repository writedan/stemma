/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Installing schemas into the graph (phase 1e).
//!
//! This module writes Cypher directly, which only the write-path modules
//! may do: the schema graph is the host's own bookkeeping, not instance
//! data, so none of the write path's rules (revisions, history, hooks)
//! apply to it.
//!
//! A schema is installed as the same nodes and relationships the old
//! `scheme!` generator produced (`stemma-data/src/scheme.rs`, "Cypher
//! Output"), every one stamped with `plugin` and `scheme`, plus one
//! `:Scheme {plugin, scheme, source, hash, pins, ir}` node (D45). The IR is
//! kept on that node so the in-memory cache (`schema.rs`) can be rebuilt at
//! startup without re-reading the shapes.
//!
//! The work is first laid out as a [`Plan`]: a list of statements, each run
//! once over a list of rows (`UNWIND $rows AS row ...`). Building the plan
//! needs no database, so it can be checked in unit tests; running it is a
//! single transaction.
//!
//! Publishing (D41): a schema whose structure matches the plugin's current
//! scheme doesn't get a new scheme. If only descriptions or display labels
//! changed, they are updated on the current scheme's nodes in place.

use crate::scalars::{HostScalar, HOST_PLUGIN, HOST_SCHEME};
use crate::schema::{self, PluginId, Published};
use anyhow::{anyhow, Context, Result};
use neo4rs::{Graph, Txn};
use query_builder::neo4rs::{execute, execute_in};
use query_builder::values::{PropertyValue, RowValue};
use query_builder::{query, Query};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use stemma_scheme::{
    DeriveHop, Deps, EntityDecl, QualifiedName, Schema, SchemaDiff, TriggerDecl, TypeDecl, VariantPayload,
};

pub type Row = BTreeMap<String, PropertyValue>;

const ENTITY: &str = "SchemeEntity";
const TYPE: &str = "SchemeType";
const SCALAR: &str = "SchemeScalar";
const LABELS: [&str; 3] = [ENTITY, TYPE, SCALAR];

/// One statement and the rows it runs over.
#[derive(Debug, Clone)]
pub struct Step {
    pub name: String,
    pub cypher: String,
    pub rows: Vec<Row>,
}

impl Step {
    pub fn query(&self) -> Query {
        query!(self.cypher).param("rows", PropertyValue::MapArray(self.rows.clone()))
    }
}

#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub steps: Vec<Step>,
}

impl Plan {
    fn push(&mut self, name: impl Into<String>, cypher: impl Into<String>, rows: Vec<Row>) {
        if !rows.is_empty() {
            self.steps.push(Step { name: name.into(), cypher: cypher.into(), rows });
        }
    }

    pub fn step(&self, name: &str) -> Option<&Step> {
        self.steps.iter().find(|s| s.name == name)
    }

    /// Every row of every step whose name starts with `prefix`.
    pub fn rows(&self, prefix: &str) -> Vec<&Row> {
        self.steps
            .iter()
            .filter(|s| s.name.starts_with(prefix))
            .flat_map(|s| s.rows.iter())
            .collect()
    }
}

fn s(v: impl Into<String>) -> PropertyValue {
    PropertyValue::String(v.into())
}

fn opt_s(v: &Option<String>) -> PropertyValue {
    v.clone().map(PropertyValue::String).unwrap_or(PropertyValue::Null)
}

fn flag(b: bool) -> PropertyValue {
    if b { PropertyValue::Boolean(true) } else { PropertyValue::Null }
}

fn row<const N: usize>(pairs: [(&str, PropertyValue); N]) -> Row {
    pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

/// A schema node a relationship points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeRef {
    pub label: &'static str,
    pub plugin: String,
    pub scheme: i64,
    pub name: String,
    pub by_name: bool,
}

impl NodeRef {
    fn put(&self, row: &mut Row, prefix: &str) {
        row.insert(format!("{prefix}plugin"), s(&self.plugin));
        row.insert(format!("{prefix}scheme"), PropertyValue::Integer(self.scheme));
        row.insert(format!("{prefix}name"), s(&self.name));
    }
}

/// Resolves names while planning: the schema being installed, plus the
/// current scheme of each of its dependencies.
struct Resolver<'a> {
    plugin: &'a str,
    scheme: i64,
    schema: &'a Schema,
    deps: &'a BTreeMap<String, Arc<Published>>,
}

fn all_types(schema: &Schema) -> Vec<&TypeDecl> {
    fn walk<'a>(t: &'a TypeDecl, out: &mut Vec<&'a TypeDecl>) {
        out.push(t);
        for v in &t.variants {
            if let VariantPayload::Group { group } = &v.payload {
                walk(group, out);
            }
        }
    }
    let mut out = Vec::new();
    for t in &schema.types {
        walk(t, &mut out);
    }
    out
}

impl<'a> Resolver<'a> {
    /// `(schema, plugin, scheme)` that `qn`'s namespace refers to, from the
    /// point of view of `within` (a schema with its own aliases).
    fn space(&self, within: &'a Schema, within_plugin: &'a str, within_scheme: i64, qn: &QualifiedName) -> Result<(&'a Schema, &'a str, i64)> {
        match &qn.ns {
            None => Ok((within, within_plugin, within_scheme)),
            Some(alias) => {
                let u = within
                    .uses
                    .iter()
                    .find(|u| &u.alias == alias)
                    .ok_or_else(|| anyhow!("unknown alias '{alias}' in '{qn}'"))?;
                let p = self.deps.get(&u.plugin).ok_or_else(|| anyhow!("'{}' isn't installed", u.plugin))?;
                Ok((&p.ir, p.plugin.as_str(), p.scheme))
            }
        }
    }

    fn node_in(&self, within: &'a Schema, within_plugin: &'a str, within_scheme: i64, qn: &QualifiedName, is_ref: bool) -> Result<NodeRef> {
        if qn.is_host() {
            return Ok(NodeRef { label: SCALAR, plugin: HOST_PLUGIN.into(), scheme: HOST_SCHEME, name: qn.name.clone(), by_name: false });
        }
        let (schema, plugin, scheme) = self.space(within, within_plugin, within_scheme, qn)?;
        let label = if schema.entities.iter().any(|e| e.name == qn.name) {
            ENTITY
        } else if all_types(schema).iter().any(|t| t.name == qn.name) {
            TYPE
        } else if schema.scalars.iter().any(|s| s.name == qn.name) {
            SCALAR
        } else {
            return Err(anyhow!("'{qn}' isn't declared"));
        };
        Ok(NodeRef {
            label,
            plugin: plugin.to_string(),
            scheme,
            name: qn.name.clone(),
            by_name: is_ref && qn.ns.is_some(),
        })
    }

    fn node(&self, qn: &QualifiedName, is_ref: bool) -> Result<NodeRef> {
        self.node_in(self.schema, self.plugin, self.scheme, qn, is_ref)
    }

    fn entity_in(&self, within: &'a Schema, within_plugin: &'a str, within_scheme: i64, qn: &QualifiedName) -> Result<(&'a Schema, &'a str, i64, &'a EntityDecl)> {
        let (schema, plugin, scheme) = self.space(within, within_plugin, within_scheme, qn)?;
        let e = schema
            .entities
            .iter()
            .find(|e| e.name == qn.name)
            .ok_or_else(|| anyhow!("'{qn}' isn't an entity"))?;
        Ok((schema, plugin, scheme, e))
    }
}

fn cardinality(many: bool) -> PropertyValue {
    s(if many { "many" } else { "one" })
}

/// Lays out everything needed to install `schema` as `plugin`'s local
/// scheme `scheme`. `deps` holds the scheme each dependency is pinned to.
pub fn plan(
    plugin: &PluginId,
    scheme: i64,
    schema: &Schema,
    source: &str,
    deps: &BTreeMap<String, Arc<Published>>,
) -> Result<Plan> {
    let r = Resolver { plugin: plugin.as_str(), scheme, schema, deps };
    let own = |name: &str| row([("plugin", s(plugin.as_str())), ("scheme", PropertyValue::Integer(scheme)), ("name", s(name))]);
    let mut plan = Plan::default();

    plan.push(
        "scalars",
        "UNWIND $rows AS row MERGE (n:SchemeScalar {plugin: row.plugin, scheme: row.scheme, name: row.name}) \
         SET n.format = row.format, n.description = row.description, n.display = row.display",
        schema
            .scalars
            .iter()
            .map(|sc| {
                let mut x = own(&sc.name);
                x.insert("format".into(), s(&sc.format));
                x.insert("description".into(), opt_s(&sc.description));
                x.insert("display".into(), opt_s(&sc.display));
                x
            })
            .collect(),
    );

    plan.push(
        "entities",
        "UNWIND $rows AS row MERGE (n:SchemeEntity {plugin: row.plugin, scheme: row.scheme, name: row.name}) \
         SET n.description = row.description, n.display = row.display",
        schema
            .entities
            .iter()
            .map(|e| {
                let mut x = own(&e.name);
                x.insert("description".into(), opt_s(&e.description));
                x.insert("display".into(), opt_s(&e.display));
                x
            })
            .collect(),
    );

    plan.push(
        "types",
        "UNWIND $rows AS row MERGE (n:SchemeType {plugin: row.plugin, scheme: row.scheme, name: row.name}) \
         SET n.exhaustive = row.exhaustive, n.description = row.description, n.display = row.display",
        all_types(schema)
            .into_iter()
            .map(|t| {
                let mut x = own(&t.name);
                x.insert("exhaustive".into(), PropertyValue::Boolean(t.exhaustive));
                x.insert("description".into(), opt_s(&t.description));
                x.insert("display".into(), opt_s(&t.display));
                x
            })
            .collect(),
    );

    let mut fields: BTreeMap<&str, Vec<Row>> = BTreeMap::new();
    let mut via_targets: BTreeMap<&str, Vec<Row>> = BTreeMap::new();
    let mut hops: Vec<Row> = Vec::new();
    let mut hop_heads: Vec<Row> = Vec::new();
    let mut hop_next: Vec<Row> = Vec::new();
    let mut hop_from: BTreeMap<&str, Vec<Row>> = BTreeMap::new();
    let mut hop_to: BTreeMap<&str, Vec<Row>> = BTreeMap::new();

    for e in &schema.entities {
        for f in &e.fields {
            let target = r.node(&f.target, f.is_ref).with_context(|| format!("'{}.{}'", e.name, f.name))?;
            let points_at = match &f.via {
                Some(edge) => {
                    let edge_ref = r.node(edge, false)?;
                    let mut vt = row([]);
                    edge_ref.put(&mut vt, "e");
                    target.put(&mut vt, "t");
                    via_targets.entry(target.label).or_default().push(vt);
                    edge_ref
                }
                None => target.clone(),
            };
            let mut x = own(&e.name);
            x.insert("owner".into(), s(&e.name));
            x.insert("name".into(), s(&f.name));
            points_at.put(&mut x, "t");
            x.insert("cardinality".into(), cardinality(f.many));
            x.insert("optional".into(), PropertyValue::Boolean(f.optional));
            x.insert("via".into(), flag(f.via.is_some()));
            x.insert("identify".into(), flag(f.identify));
            x.insert("auto".into(), flag(f.auto));
            x.insert("kind".into(), flag(f.kind));
            x.insert("ref".into(), flag(f.is_ref));
            x.insert("within".into(), flag(f.within.is_some()));
            x.insert("withinScope".into(), opt_s(&f.within.as_ref().map(|w| w.scope.clone())));
            x.insert("withinList".into(), opt_s(&f.within.as_ref().map(|w| w.list.clone())));
            x.insert("generate".into(), opt_s(&f.generate));
            x.insert("derived".into(), flag(f.derive.is_some()));
            x.insert(
                "path".into(),
                match &f.derive {
                    Some(h) => PropertyValue::StringArray(h.iter().map(DeriveHop::path_step).collect()),
                    None => PropertyValue::Null,
                },
            );
            x.insert("description".into(), opt_s(&f.description));
            x.insert("display".into(), opt_s(&f.display));
            x.insert("byName".into(), flag(points_at.by_name));
            fields.entry(points_at.label).or_default().push(x);

            if let Some(path) = &f.derive {
                let steps = derive_steps(&r, e, path)?;
                for (order, step) in steps.iter().enumerate() {
                    let mut h = row([
                        ("plugin", s(plugin.as_str())),
                        ("scheme", PropertyValue::Integer(scheme)),
                        ("owner", s(&e.name)),
                        ("field", s(&f.name)),
                        ("order", PropertyValue::Integer(order as i64)),
                    ]);
                    let key = h.clone();
                    h.insert("direction".into(), s(step.direction));
                    h.insert("property".into(), s(&step.property));
                    h.insert("cardinality".into(), cardinality(step.many));
                    h.insert("optional".into(), PropertyValue::Boolean(step.optional));
                    hops.push(h);
                    if order == 0 {
                        hop_heads.push(key.clone());
                    } else {
                        let mut n = key.clone();
                        n.insert("order".into(), PropertyValue::Integer(order as i64 - 1));
                        n.insert("next".into(), PropertyValue::Integer(order as i64));
                        hop_next.push(n);
                    }
                    let mut fr = key.clone();
                    step.from.put(&mut fr, "x");
                    hop_from.entry(step.from.label).or_default().push(fr);
                    let mut to = key;
                    step.to.put(&mut to, "x");
                    hop_to.entry(step.to.label).or_default().push(to);
                }
            }
        }
    }

    let field_set = "SET r.cardinality = row.cardinality, r.optional = row.optional, r.via = row.via, \
                     r.identify = row.identify, r.auto = row.auto, r.kind = row.kind, r.ref = row.ref, \
                     r.within = row.within, r.withinScope = row.withinScope, r.withinList = row.withinList, \
                     r.generate = row.generate, r.derived = row.derived, r.path = row.path, \
                     r.description = row.description, r.display = row.display, r.byName = row.byName";
    for label in LABELS {
        plan.push(
            format!("fields:{label}"),
            format!(
                "UNWIND $rows AS row MATCH (o:SchemeEntity {{plugin: row.plugin, scheme: row.scheme, name: row.owner}}), \
                 (t:{label} {{plugin: row.tplugin, scheme: row.tscheme, name: row.tname}}) \
                 MERGE (o)-[r:HAS_FIELD {{name: row.name}}]->(t) {field_set}"
            ),
            fields.remove(label).unwrap_or_default(),
        );
        plan.push(
            format!("via targets:{label}"),
            format!(
                "UNWIND $rows AS row MATCH (e:SchemeEntity {{plugin: row.eplugin, scheme: row.escheme, name: row.ename}}), \
                 (t:{label} {{plugin: row.tplugin, scheme: row.tscheme, name: row.tname}}) MERGE (e)-[:HAS_TARGET]->(t)"
            ),
            via_targets.remove(label).unwrap_or_default(),
        );
    }

    let hop_key = "plugin: row.plugin, scheme: row.scheme, owner: row.owner, field: row.field";
    plan.push(
        "hops",
        format!(
            "UNWIND $rows AS row MERGE (p:SchemeHop {{{hop_key}, order: row.order}}) \
             SET p.direction = row.direction, p.property = row.property, p.cardinality = row.cardinality, p.optional = row.optional"
        ),
        hops,
    );
    plan.push(
        "hop heads",
        format!(
            "UNWIND $rows AS row MATCH (o:SchemeEntity {{plugin: row.plugin, scheme: row.scheme, name: row.owner}}), \
             (p:SchemeHop {{{hop_key}, order: row.order}}) MERGE (o)-[:HAS_DERIVED_PATH {{name: row.field}}]->(p)"
        ),
        hop_heads,
    );
    plan.push(
        "hop next",
        format!(
            "UNWIND $rows AS row MATCH (a:SchemeHop {{{hop_key}, order: row.order}}), \
             (b:SchemeHop {{{hop_key}, order: row.next}}) MERGE (a)-[:NEXT]->(b)"
        ),
        hop_next,
    );
    for label in LABELS {
        for (rel, rows) in [("FROM", hop_from.remove(label)), ("TO", hop_to.remove(label))] {
            plan.push(
                format!("hop {rel}:{label}"),
                format!(
                    "UNWIND $rows AS row MATCH (p:SchemeHop {{{hop_key}, order: row.order}}), \
                     (x:{label} {{plugin: row.xplugin, scheme: row.xscheme, name: row.xname}}) MERGE (p)-[:{rel}]->(x)"
                ),
                rows.unwrap_or_default(),
            );
        }
    }

    let mut variants = Vec::new();
    let mut groups = Vec::new();
    let mut variant_fields: BTreeMap<&str, Vec<Row>> = BTreeMap::new();
    for t in all_types(schema) {
        for v in &t.variants {
            match &v.payload {
                VariantPayload::Group { group } => {
                    let mut x = own(&group.name);
                    x.insert("parent".into(), s(&t.name));
                    x.insert("default".into(), flag(v.default));
                    groups.push(x);
                }
                payload => {
                    let mut x = own(&v.name);
                    x.insert("parent".into(), s(&t.name));
                    x.insert("default".into(), flag(v.default));
                    x.insert("description".into(), opt_s(&v.description));
                    x.insert("display".into(), opt_s(&v.display));
                    variants.push(x);
                    if let VariantPayload::Struct { fields } | VariantPayload::Tuple { fields } = payload {
                        for vf in fields {
                            let target = r.node(&vf.target, vf.is_ref)?;
                            let mut y = own(&v.name);
                            y.insert("parent".into(), s(&t.name));
                            y.insert("field".into(), s(&vf.name));
                            y.insert("ref".into(), flag(vf.is_ref));
                            y.insert("optional".into(), flag(vf.optional));
                            target.put(&mut y, "t");
                            variant_fields.entry(target.label).or_default().push(y);
                        }
                    }
                }
            }
        }
    }
    plan.push(
        "variants",
        "UNWIND $rows AS row MATCH (parent:SchemeType {plugin: row.plugin, scheme: row.scheme, name: row.parent}) \
         MERGE (parent)-[r:HAS_TYPE]->(v:SchemeType {plugin: row.plugin, scheme: row.scheme, name: row.name}) \
         SET r.default = row.default, v.description = row.description, v.display = row.display",
        variants,
    );
    plan.push(
        "groups",
        "UNWIND $rows AS row MATCH (parent:SchemeType {plugin: row.plugin, scheme: row.scheme, name: row.parent}), \
         (child:SchemeType {plugin: row.plugin, scheme: row.scheme, name: row.name}) \
         MERGE (parent)-[r:HAS_TYPE]->(child) SET r.default = row.default",
        groups,
    );
    for label in LABELS {
        plan.push(
            format!("variant fields:{label}"),
            format!(
                "UNWIND $rows AS row MATCH (parent:SchemeType {{plugin: row.plugin, scheme: row.scheme, name: row.parent}})\
                 -[:HAS_TYPE]->(v:SchemeType {{plugin: row.plugin, scheme: row.scheme, name: row.name}}), \
                 (t:{label} {{plugin: row.tplugin, scheme: row.tscheme, name: row.tname}}) \
                 MERGE (v)-[r:HAS_FIELD {{name: row.field}}]->(t) \
                 SET r.cardinality = 'one', r.optional = row.optional, r.ref = row.ref"
            ),
            variant_fields.remove(label).unwrap_or_default(),
        );
    }

    trigger_steps(&r, &mut plan, plugin, scheme)?;

    let pins: BTreeMap<String, i64> = deps.iter().map(|(id, p)| (id.clone(), p.scheme)).collect();
    plan.push(
        "scheme",
        "UNWIND $rows AS row MERGE (s:Scheme {plugin: row.plugin, scheme: row.scheme}) \
         SET s.source = row.source, s.hash = row.hash, s.pins = row.pins, s.ir = row.ir",
        vec![row([
            ("plugin", s(plugin.as_str())),
            ("scheme", PropertyValue::Integer(scheme)),
            ("source", s(source)),
            ("hash", s(stemma_scheme::structural_hash(schema))),
            ("pins", s(serde_json::to_string(&pins)?)),
            ("ir", s(serde_json::to_string(schema)?)),
        ])],
    );
    Ok(plan)
}

struct HopStep {
    direction: &'static str,
    property: String,
    many: bool,
    optional: bool,
    from: NodeRef,
    to: NodeRef,
}

fn derive_steps(r: &Resolver, owner: &EntityDecl, path: &[DeriveHop]) -> Result<Vec<HopStep>> {
    let mut out = Vec::new();
    let mut here = (r.schema, r.plugin, r.scheme, owner);
    let mut current = NodeRef { label: ENTITY, plugin: r.plugin.into(), scheme: r.scheme, name: owner.name.clone(), by_name: false };
    for hop in path {
        if hop.inverse {
            let qn = hop.entity.as_ref().ok_or_else(|| anyhow!("an inverse hop needs an entity"))?;
            let (schema, plugin, scheme, e) = r.entity_in(r.schema, r.plugin, r.scheme, qn)?;
            let to = NodeRef { label: ENTITY, plugin: plugin.into(), scheme, name: e.name.clone(), by_name: false };
            out.push(HopStep { direction: "inverse", property: hop.field.clone(), many: true, optional: true, from: current, to: to.clone() });
            current = to;
            here = (schema, plugin, scheme, e);
        } else {
            let (schema, plugin, scheme, e) = here;
            let f = e
                .fields
                .iter()
                .find(|f| f.name == hop.field)
                .ok_or_else(|| anyhow!("'{}' has no field '{}'", e.name, hop.field))?;
            let to = r.node_in(schema, plugin, scheme, &f.target, false)?;
            out.push(HopStep { direction: "forward", property: hop.field.clone(), many: f.many, optional: f.optional, from: current, to: to.clone() });
            if to.label == ENTITY {
                here = r.entity_in(schema, plugin, scheme, &f.target)?;
            }
            current = to;
        }
    }
    Ok(out)
}

fn trigger_steps(r: &Resolver, plan: &mut Plan, plugin: &PluginId, scheme: i64) -> Result<()> {
    let base = |label: &str| row([("plugin", s(plugin.as_str())), ("scheme", PropertyValue::Integer(scheme)), ("label", s(label))]);
    let mut nodes = Vec::new();
    let mut on_edge = Vec::new();
    let mut on_entity = Vec::new();
    let mut from: BTreeMap<&str, Vec<Row>> = BTreeMap::new();
    let mut to: BTreeMap<&str, Vec<Row>> = BTreeMap::new();
    let mut kinds = Vec::new();

    for t in &r.schema.triggers {
        match t {
            TriggerDecl::Via { label, edge } => {
                let mut n = base(label);
                n.insert("via".into(), PropertyValue::Boolean(true));
                n.insert("entity".into(), PropertyValue::Null);
                nodes.push(n);
                let edge_ref = r.node(edge, false)?;
                let mut x = base(label);
                edge_ref.put(&mut x, "x");
                on_edge.push(x);
                let (owner, field) = r
                    .schema
                    .entities
                    .iter()
                    .find_map(|e| e.fields.iter().find(|f| f.via.as_ref() == Some(edge)).map(|f| (e, f)))
                    .ok_or_else(|| anyhow!("no field goes via '{edge}'"))?;
                let mut fr = base(label);
                fr.insert("field".into(), s(&field.name));
                NodeRef { label: ENTITY, plugin: plugin.as_str().into(), scheme, name: owner.name.clone(), by_name: false }.put(&mut fr, "x");
                from.entry(ENTITY).or_default().push(fr);
                let target = r.node(&field.target, false)?;
                let mut tr = base(label);
                tr.insert("field".into(), s(&field.name));
                target.put(&mut tr, "x");
                to.entry(target.label).or_default().push(tr);
                let (es, ep, esch, ee) = r.entity_in(r.schema, r.plugin, r.scheme, edge)?;
                if let Some(kf) = ee.fields.iter().find(|f| f.kind) {
                    let kt = r.node_in(es, ep, esch, &kf.target, false)?;
                    let mut k = base(label);
                    k.insert("property".into(), s(&kf.name));
                    kt.put(&mut k, "x");
                    kinds.push(k);
                }
            }
            TriggerDecl::On { label, entity, from: ff, to: tf, kind } => {
                let mut n = base(label);
                n.insert("via".into(), PropertyValue::Boolean(false));
                n.insert("entity".into(), s(entity));
                nodes.push(n);
                let owner = r
                    .schema
                    .entities
                    .iter()
                    .find(|e| &e.name == entity)
                    .ok_or_else(|| anyhow!("'{entity}' isn't declared"))?;
                let mut x = base(label);
                NodeRef { label: ENTITY, plugin: plugin.as_str().into(), scheme, name: entity.clone(), by_name: false }.put(&mut x, "x");
                on_entity.push(x);
                for (fname, out) in [(ff, &mut from), (tf, &mut to)] {
                    let f = owner
                        .fields
                        .iter()
                        .find(|f| &f.name == fname)
                        .ok_or_else(|| anyhow!("'{entity}.{fname}' isn't declared"))?;
                    let target = r.node(&f.target, false)?;
                    let mut y = base(label);
                    y.insert("field".into(), s(fname));
                    target.put(&mut y, "x");
                    out.entry(target.label).or_default().push(y);
                }
                if let Some(k) = kind {
                    let kt = r.node(k, false)?;
                    let mut y = base(label);
                    y.insert("property".into(), opt_s(&owner.fields.iter().find(|f| &f.target == k).map(|f| f.name.clone())));
                    kt.put(&mut y, "x");
                    kinds.push(y);
                }
            }
        }
    }

    let tkey = "MATCH (t:SchemeTrigger {plugin: row.plugin, scheme: row.scheme, name: row.label})";
    plan.push(
        "triggers",
        "UNWIND $rows AS row MERGE (t:SchemeTrigger {plugin: row.plugin, scheme: row.scheme, name: row.label}) \
         SET t.via = row.via, t.entity = row.entity",
        nodes,
    );
    plan.push(
        "trigger edges",
        format!("UNWIND $rows AS row {tkey}, (x:SchemeEntity {{plugin: row.xplugin, scheme: row.xscheme, name: row.xname}}) MERGE (t)-[:ON_EDGE]->(x)"),
        on_edge,
    );
    plan.push(
        "trigger entities",
        format!("UNWIND $rows AS row {tkey}, (x:SchemeEntity {{plugin: row.xplugin, scheme: row.xscheme, name: row.xname}}) MERGE (t)-[:ON_ENTITY]->(x)"),
        on_entity,
    );
    for label in LABELS {
        for (rel, rows) in [("FROM", from.remove(label)), ("TO", to.remove(label))] {
            plan.push(
                format!("trigger {rel}:{label}"),
                format!(
                    "UNWIND $rows AS row {tkey}, (x:{label} {{plugin: row.xplugin, scheme: row.xscheme, name: row.xname}}) \
                     MERGE (t)-[:{rel} {{field: row.field}}]->(x)"
                ),
                rows.unwrap_or_default(),
            );
        }
    }
    plan.push(
        "trigger kinds",
        format!(
            "UNWIND $rows AS row {tkey}, (x:SchemeType {{plugin: row.xplugin, scheme: row.xscheme, name: row.xname}}) \
             MERGE (t)-[r:HAS_KIND]->(x) SET r.property = row.property"
        ),
        kinds,
    );
    Ok(())
}

/// Runs a plan inside `txn`.
pub async fn run(txn: &mut Txn, plan: &Plan) -> Result<()> {
    for step in &plan.steps {
        execute_in(txn, &step.query())
            .await
            .with_context(|| format!("install: the '{}' step failed", step.name))?;
    }
    Ok(())
}

/// Installs `schema` as `plugin`'s local scheme `scheme`, inside `txn`.
/// `pins` maps each dependency's plugin ID to the scheme to pin.
pub async fn install_schema(
    txn: &mut Txn,
    plugin: &PluginId,
    scheme: i64,
    schema: &Schema,
    source: &str,
    pins: &BTreeMap<String, i64>,
) -> Result<Published> {
    let mut deps = BTreeMap::new();
    for (id, s) in pins {
        deps.insert(id.clone(), schema::published(&PluginId::new(id.clone()), *s)?);
    }
    let plan = plan(plugin, scheme, schema, source, &deps)?;
    run(txn, &plan).await?;
    Ok(Published {
        plugin: plugin.clone(),
        scheme,
        source: source.to_string(),
        hash: stemma_scheme::structural_hash(schema),
        pins: pins.clone(),
        ir: schema.clone(),
    })
}

/// The statements that set every description and display label of
/// `schema` on `plugin`'s scheme `scheme`, which must already have the same
/// structure.
pub fn metadata_plan(plugin: &PluginId, scheme: i64, schema: &Schema) -> Result<Plan> {
    let own = |name: &str| row([("plugin", s(plugin.as_str())), ("scheme", PropertyValue::Integer(scheme)), ("name", s(name))]);
    let meta = |mut x: Row, d: &Option<String>, l: &Option<String>| {
        x.insert("description".into(), opt_s(d));
        x.insert("display".into(), opt_s(l));
        x
    };
    let mut plan = Plan::default();
    for (label, rows) in [
        (SCALAR, schema.scalars.iter().map(|x| meta(own(&x.name), &x.description, &x.display)).collect::<Vec<_>>()),
        (ENTITY, schema.entities.iter().map(|x| meta(own(&x.name), &x.description, &x.display)).collect()),
        (TYPE, all_types(schema).into_iter().map(|x| meta(own(&x.name), &x.description, &x.display)).collect()),
    ] {
        plan.push(
            format!("metadata:{label}"),
            format!(
                "UNWIND $rows AS row MATCH (n:{label} {{plugin: row.plugin, scheme: row.scheme, name: row.name}}) \
                 SET n.description = row.description, n.display = row.display"
            ),
            rows,
        );
    }
    let mut variants = Vec::new();
    for t in all_types(schema) {
        for v in &t.variants {
            if !matches!(v.payload, VariantPayload::Group { .. }) {
                let mut x = meta(own(&v.name), &v.description, &v.display);
                x.insert("parent".into(), s(&t.name));
                variants.push(x);
            }
        }
    }
    plan.push(
        "metadata:variants",
        "UNWIND $rows AS row MATCH (p:SchemeType {plugin: row.plugin, scheme: row.scheme, name: row.parent})\
         -[:HAS_TYPE]->(v:SchemeType {plugin: row.plugin, scheme: row.scheme, name: row.name}) \
         SET v.description = row.description, v.display = row.display",
        variants,
    );
    let mut fields = Vec::new();
    for e in &schema.entities {
        for f in &e.fields {
            let mut x = meta(own(&e.name), &f.description, &f.display);
            x.insert("field".into(), s(&f.name));
            fields.push(x);
        }
    }
    plan.push(
        "metadata:fields",
        "UNWIND $rows AS row MATCH (o:SchemeEntity {plugin: row.plugin, scheme: row.scheme, name: row.name})\
         -[r:HAS_FIELD {name: row.field}]->() SET r.description = row.description, r.display = row.display",
        fields,
    );
    plan.push(
        "metadata:scheme",
        "UNWIND $rows AS row MATCH (s:Scheme {plugin: row.plugin, scheme: row.scheme}) SET s.ir = row.ir",
        vec![row([
            ("plugin", s(plugin.as_str())),
            ("scheme", PropertyValue::Integer(scheme)),
            ("ir", s(serde_json::to_string(schema)?)),
        ])],
    );
    Ok(plan)
}

/// What [`publish`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Publication {
    /// A structural change (or a first install): a new local scheme.
    New { scheme: i64 },
    /// Only descriptions or display labels changed; updated in place.
    MetadataUpdated { scheme: i64 },
    /// Nothing changed.
    Unchanged { scheme: i64 },
}

impl Publication {
    pub fn scheme(self) -> i64 {
        match self {
            Publication::New { scheme } | Publication::MetadataUpdated { scheme } | Publication::Unchanged { scheme } => scheme,
        }
    }
}

/// Validates `schema` against everything installed and publishes it as
/// `plugin`'s current schema, creating a new local scheme only when its
/// structure changed (D41). `source` is the release version it came from.
pub async fn publish(graph: &Graph, plugin: &PluginId, schema: &Schema, source: &str) -> Result<Publication> {
    let installed = schema::installed_current();
    let deps = Deps::new(
        plugin.as_str(),
        installed
            .iter()
            .filter(|p| &p.plugin != plugin)
            .map(|p| (p.plugin.as_str().to_string(), p.ir.clone()))
            .collect(),
    );
    if let Err(errors) = stemma_scheme::validate(schema, &deps) {
        let lines: Vec<String> = errors.iter().map(|e| format!("  - {}", e.message)).collect();
        return Err(anyhow!("the schema for '{plugin}' has problems:\n{}", lines.join("\n")));
    }

    let current = schema::current_version(plugin).ok().map(|v| schema::published(plugin, v)).transpose()?;
    if let Some(cur) = &current {
        match stemma_scheme::diff(&cur.ir, schema) {
            SchemaDiff::Unchanged => return Ok(Publication::Unchanged { scheme: cur.scheme }),
            SchemaDiff::MetadataOnly(_) => {
                let plan = metadata_plan(plugin, cur.scheme, schema)?;
                let mut txn = graph.start_txn().await.context("publish: couldn't start a transaction")?;
                run(&mut txn, &plan).await?;
                txn.commit().await.context("publish: couldn't save the updated descriptions")?;
                let mut updated = (**cur).clone();
                updated.ir = schema.clone();
                schema::cache_insert(updated);
                return Ok(Publication::MetadataUpdated { scheme: cur.scheme });
            }
            SchemaDiff::Structural => {}
        }
    }

    let scheme = current.as_ref().map_or(1, |c| c.scheme + 1);
    let used: BTreeSet<&str> = schema.uses.iter().map(|u| u.plugin.as_str()).collect();
    let pins: BTreeMap<String, i64> = installed
        .iter()
        .filter(|p| used.contains(p.plugin.as_str()))
        .map(|p| (p.plugin.as_str().to_string(), p.scheme))
        .collect();
    let mut txn = graph.start_txn().await.context("publish: couldn't start a transaction")?;
    let published = install_schema(&mut txn, plugin, scheme, schema, source, &pins).await?;
    txn.commit().await.context("publish: couldn't save the new schema")?;
    schema::cache_insert(published);
    Ok(Publication::New { scheme })
}

/// Checks `schema` against everything installed, without publishing it.
pub fn check_schema(plugin: &PluginId, schema: &Schema) -> Result<()> {
    let installed = schema::installed_current();
    let deps = Deps::new(
        plugin.as_str(),
        installed
            .iter()
            .filter(|p| &p.plugin != plugin)
            .map(|p| (p.plugin.as_str().to_string(), p.ir.clone()))
            .collect(),
    );
    stemma_scheme::validate(schema, &deps).map_err(|errors| {
        let lines: Vec<String> = errors.iter().map(|e| format!("  - {}", e.message)).collect();
        anyhow!("the schema for '{plugin}' has problems:\n{}", lines.join("\n"))
    })
}

/// Checks that `dependent`'s current schema still holds if `changed` is
/// replaced by `new` (D16).
pub fn recheck_dependent(dependent: &Published, changed: &PluginId, new: &Schema) -> Result<()> {
    let installed = schema::installed_current();
    let deps = Deps::new(
        dependent.plugin.as_str(),
        installed
            .iter()
            .filter(|p| p.plugin != dependent.plugin)
            .map(|p| {
                let ir = if &p.plugin == changed { new.clone() } else { p.ir.clone() };
                (p.plugin.as_str().to_string(), ir)
            })
            .collect(),
    );
    stemma_scheme::validate(&dependent.ir, &deps).map_err(|errors| {
        let lines: Vec<String> = errors.iter().map(|e| e.message.clone()).collect();
        anyhow!("{}", lines.join("; "))
    })
}

/// Publishes `plugin`'s current schema again as a new local scheme, with
/// the same `source` but pinned to its dependencies' current schemes (D16).
pub async fn republish(graph: &Graph, plugin: &PluginId) -> Result<i64> {
    let cur = schema::published(plugin, schema::current_version(plugin)?)?;
    let scheme = cur.scheme + 1;
    let used: BTreeSet<&str> = cur.ir.uses.iter().map(|u| u.plugin.as_str()).collect();
    let pins: BTreeMap<String, i64> = schema::installed_current()
        .iter()
        .filter(|p| used.contains(p.plugin.as_str()))
        .map(|p| (p.plugin.as_str().to_string(), p.scheme))
        .collect();
    let mut txn = graph.start_txn().await.context("republish: couldn't start a transaction")?;
    let published = install_schema(&mut txn, plugin, scheme, &cur.ir, &cur.source, &pins).await?;
    txn.commit().await.context("republish: couldn't save the schema")?;
    schema::cache_insert(published);
    Ok(scheme)
}

/// Creates the host's scalars, `(:SchemeScalar {plugin:"host", scheme:0})`.
pub async fn ensure_host_scalars(graph: &Graph) -> Result<()> {
    let rows = HostScalar::ALL
        .iter()
        .map(|h| {
            row([
                ("plugin", s(HOST_PLUGIN)),
                ("scheme", PropertyValue::Integer(HOST_SCHEME)),
                ("name", s(h.name())),
                ("format", s(h.name())),
                ("display", s(h.display())),
                ("description", s(h.description())),
            ])
        })
        .collect();
    let q = query!(
        "UNWIND $rows AS row MERGE (n:SchemeScalar {plugin: row.plugin, scheme: row.scheme, name: row.name}) \
         SET n.format = row.format, n.display = row.display, n.description = row.description"
    )
    .param("rows", PropertyValue::MapArray(rows));
    execute(graph, &q).await.context("couldn't create the host's scalars")?;
    Ok(())
}

/// Rebuilds the in-memory schema cache from every `:Scheme` node.
pub async fn load_cache(graph: &Graph) -> Result<()> {
    let q = query!(
        "MATCH (s:Scheme) RETURN s.plugin AS plugin, s.scheme AS scheme, s.source AS source, s.hash AS hash, s.pins AS pins, s.ir AS ir"
    );
    let result = execute(graph, &q).await.context("couldn't read the installed schemas")?;
    let text = |r: &query_builder::values::Row, k: &str| match r.columns.get(k) {
        Some(RowValue::Scalar(PropertyValue::String(v))) => Ok(v.clone()),
        _ => Err(anyhow!("a :Scheme node is missing '{k}'")),
    };
    let mut all = Vec::new();
    for r in &result.rows {
        let scheme = match r.columns.get("scheme") {
            Some(RowValue::Scalar(PropertyValue::Integer(i))) => *i,
            _ => return Err(anyhow!("a :Scheme node is missing 'scheme'")),
        };
        let plugin = text(r, "plugin")?;
        let ir: Schema = serde_json::from_str(&text(r, "ir")?)
            .with_context(|| format!("the stored schema for '{plugin}' (v{scheme}) can't be read"))?;
        all.push(Published {
            plugin: PluginId::new(plugin),
            scheme,
            source: text(r, "source")?,
            hash: text(r, "hash")?,
            pins: serde_json::from_str(&text(r, "pins")?)?,
            ir,
        });
    }
    schema::cache_replace(all);
    Ok(())
}

#[cfg(test)]
mod tests;