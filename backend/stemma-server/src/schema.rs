/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Schema lookups against the live `SchemeEntity`/`SchemeType` graph.
//!
//! The schema itself is versioned: a schema edit publishes a fresh set of
//! `SchemeEntity`/`SchemeType` nodes stamped with a new `scheme` integer,
//! rather than mutating the previous version's nodes in place. This lets
//! instances (see `objects.rs`) stay pinned to whichever version they were
//! created under, even after later, possibly-breaking schema edits — every
//! lookup here is therefore keyed by `{name, scheme:$version}`, never by
//! name alone. Callers creating brand-new top-level instances should look
//! up `current_version` once and thread it through; callers reading or
//! editing an *existing* instance should read that instance's own `scheme`
//! property and look its fields up under that version instead.
//!
//! A `HAS_FIELD`/`INHERITS_FROM` edge points at one specific, versioned
//! `SchemeEntity`/`SchemeType` node, and that node already carries its own
//! `scheme` property — so "which version does this field pin its target
//! to" is just that target node's own `scheme`, not something that needs
//! its own edge property. `FieldTarget::Entity`/`Type` carry that version
//! alongside the name for exactly this reason: a field on an *old* owner
//! (e.g. `Person` v3's `name` field) can pin a target version older than
//! whatever the schema's current version now is, and callers creating or
//! resolving that field's value must create/resolve against the pinned
//! version, not the current one.

use anyhow::{anyhow, Context, Result};
use neo4rs::Graph;
use query_builder::neo4rs::execute;
use query_builder::{query, quote_name, values::{Node, PropertyValue, RowValue}};
use std::collections::HashMap;
use serde::Deserialize;
use stemma_date::DateRepr;
use serde_json::Value as Json;

#[derive(Debug, Clone)]
pub enum FieldTarget {
    Entity { name: String, version: i64 },
    Type { name: String, version: i64 },
    Scalar(String),
}

#[derive(Debug, Clone)]
pub struct FieldDef {
    pub name: String,
    pub target: FieldTarget,
    pub many: bool,
    pub optional: bool,
    pub inherit: bool,
    pub via: bool,
}

/// The name and pinned schema version of a `via` field's ultimate target
/// (what a `HAS_TARGET` edge, from the edge entity, points at). Returned
/// as a struct rather than a bare `String` because the target may be
/// pinned to a different version than the edge entity itself — callers
/// resolving or creating the target must use `version`, not the edge's.
#[derive(Debug, Clone)]
pub struct ViaTarget {
    pub name: String,
    pub version: i64,
}

/// The current (highest published) schema version. New top-level instances
/// are always created against this; existing instances, and any field
/// whose target is pinned to an older version, are read/created against
/// that pinned version instead — see the module doc.
///
/// Assumes a schema publish stamps every `SchemeEntity`/`SchemeType` node
/// it writes with the same `scheme` value, so the max over either label
/// agrees; we only need to check one.
pub async fn current_version(graph: &Graph) -> Result<i64> {
    let ctx = || "current_version: failed to determine the current schema version".to_string();
    let q = query!("MATCH (s:SchemeEntity) RETURN max(s.scheme) AS v");
    let result = execute(graph, &q).await.with_context(ctx)?;
    result
        .rows
        .into_iter()
        .next()
        .and_then(|r| match r.columns.get("v") {
            Some(RowValue::Scalar(PropertyValue::Integer(v))) => Some(*v),
            _ => None,
        })
        .ok_or_else(|| anyhow!("current_version: no schema has been published yet").context(ctx()))
}

pub async fn entity_exists(graph: &Graph, name: &str, version: i64) -> Result<bool> {
    let ctx = || format!("entity_exists: failed to check whether '{name}' is a known entity (v{version})");
    let q = query!("MATCH (e:SchemeEntity {name:$name, scheme:$scheme}) RETURN e")
        .param("name", PropertyValue::String(name.to_string()))
        .param("scheme", PropertyValue::Integer(version));
    let result = execute(graph, &q).await.with_context(ctx)?;
    Ok(!result.nodes_for("e").is_empty())
}

/// Whether `entity` carries its own `identifiers` field under `version`
/// (i.e. can be referenced by `{"identifier": "..."}` rather than only
/// inline `{"create": {...}}`). Note this only makes sense for entities —
/// variants (`SchemeType`) never carry `identifiers` and are never
/// identifiable.
pub async fn is_identifiable(graph: &Graph, entity: &str, version: i64) -> Result<bool> {
    let ctx = || format!("is_identifiable: failed to check whether '{entity}' is identifiable (v{version})");
    let fields = entity_fields(graph, entity, version).await.with_context(ctx)?;
    Ok(fields.iter().any(|f| f.name == "identifiers"))
}

pub async fn entity_fields(graph: &Graph, name: &str, version: i64) -> Result<Vec<FieldDef>> {
    load_fields(graph, "SchemeEntity", name, version)
        .await
        .with_context(|| format!("entity_fields: failed to read the fields of '{name}' (v{version})"))
}

pub async fn variant_fields(graph: &Graph, name: &str, version: i64) -> Result<Option<Vec<FieldDef>>> {
    let ctx = || format!("variant_fields: failed to read the fields of '{name}' (v{version})");
    let exists_q = query!("MATCH (t:SchemeType {name:$name, scheme:$scheme}) RETURN t")
        .param("name", PropertyValue::String(name.to_string()))
        .param("scheme", PropertyValue::Integer(version));
    let exists = execute(graph, &exists_q).await.with_context(ctx)?;
    if exists.nodes_for("t").is_empty() {
        return Err(anyhow!("'{name}' is not a known type or variant").context(ctx()));
    }
    let fields = load_fields(graph, "SchemeType", name, version).await.with_context(ctx)?;
    Ok(if fields.is_empty() { None } else { Some(fields) })
}

/// The name and pinned version of a `via` edge entity's `HAS_TARGET`, at
/// the edge entity's own `version`. The returned `ViaTarget::version` is
/// the *target's* own scheme version (read off the target node itself),
/// which may differ from `version` — callers must resolve/create the
/// target against `ViaTarget::version`, not the edge's version.
pub async fn via_target(graph: &Graph, edge_entity: &str, version: i64) -> Result<ViaTarget> {
    let ctx = || format!("via_target: failed to find the target of '{edge_entity}' (v{version})");
    let q = query!(
        "MATCH (e:SchemeEntity {name:$name, scheme:$scheme})-[:HAS_TARGET]->(t) RETURN t.name AS name, t.scheme AS scheme"
    )
    .param("name", PropertyValue::String(edge_entity.to_string()))
    .param("scheme", PropertyValue::Integer(version));
    let result = execute(graph, &q).await.with_context(ctx)?;
    let row = result.rows.into_iter().next().ok_or_else(|| {
        anyhow!("'{edge_entity}' is not set up correctly in the schema").context(ctx())
    })?;
    let name = column_string(&row.columns, "name").with_context(ctx)?;
    let version = column_int(&row.columns, "scheme").with_context(ctx)?;
    Ok(ViaTarget { name, version })
}

/// `owner_label` is always one of the two literals passed by
/// `entity_fields`/`variant_fields` below, never client input — spliced via
/// `quote_name` anyway, since a label position accepts any name and this
/// keeps every splice point in the module following the same rule.
async fn load_fields(graph: &Graph, owner_label: &str, name: &str, version: i64) -> Result<Vec<FieldDef>> {
    let ctx = || format!("load_fields: failed to read the fields of '{name}' (v{version})");
    let cy = format!(
        "MATCH (owner:{} {{name:$name, scheme:$scheme}})-[r:HAS_FIELD]->(target) \
         RETURN r.name AS fieldName, r.cardinality AS cardinality, r.optional AS optional, \
                r.via AS via, labels(target) AS targetLabels, target.name AS targetName, \
                target.format AS targetFormat, target.scheme AS targetScheme",
        quote_name(owner_label)
    );
    let q = query!(cy)
        .param("name", PropertyValue::String(name.to_string()))
        .param("scheme", PropertyValue::Integer(version));
    let result = execute(graph, &q).await.with_context(ctx)?;

    let mut fields = Vec::new();
    for row in result.rows {
        fields.push(field_from_row(&row.columns).with_context(ctx)?);
    }

    let cy2 = format!(
        "MATCH (owner:{} {{name:$name, scheme:$scheme}})-[r:INHERITS_FROM]->(target) \
         RETURN r.name AS fieldName, target.name AS targetName, target.scheme AS targetScheme",
        quote_name(owner_label)
    );
    let q2 = query!(cy2)
        .param("name", PropertyValue::String(name.to_string()))
        .param("scheme", PropertyValue::Integer(version));
    let result2 = execute(graph, &q2).await.with_context(ctx)?;
    for row in result2.rows {
        let cols = &row.columns;
        fields.push(FieldDef {
            name: column_string(cols, "fieldName").with_context(ctx)?,
            target: FieldTarget::Entity {
                name: column_string(cols, "targetName").with_context(ctx)?,
                version: column_int(cols, "targetScheme").with_context(ctx)?,
            },
            many: false,
            optional: false,
            inherit: true,
            via: false,
        });
    }

    Ok(fields)
}

fn field_from_row(cols: &HashMap<String, RowValue>) -> Result<FieldDef> {
    let name = column_string(cols, "fieldName")?;
    let cardinality = column_string(cols, "cardinality").unwrap_or_else(|_| "one".into());
    let optional = matches!(
        cols.get("optional"),
        Some(RowValue::Scalar(PropertyValue::Boolean(true)))
    );
    let via = matches!(
        cols.get("via"),
        Some(RowValue::Scalar(PropertyValue::Boolean(true)))
    );
    let target_labels: Vec<String> = match cols.get("targetLabels") {
        Some(RowValue::Scalar(PropertyValue::StringArray(a))) => a.clone(),
        _ => vec![],
    };
    let target_name = column_string(cols, "targetName").ok();
    let target_format = column_string(cols, "targetFormat").ok();

    let target = if target_labels.iter().any(|l| l == "SchemeEntity") {
        FieldTarget::Entity {
            name: target_name.ok_or_else(|| anyhow!("field_from_row: an entity target is missing its name"))?,
            version: column_int(cols, "targetScheme")
                .with_context(|| "field_from_row: an entity target is missing its schema version".to_string())?,
        }
    } else if target_labels.iter().any(|l| l == "SchemeType") {
        FieldTarget::Type {
            name: target_name.ok_or_else(|| anyhow!("field_from_row: a type target is missing its name"))?,
            version: column_int(cols, "targetScheme")
                .with_context(|| "field_from_row: a type target is missing its schema version".to_string())?,
        }
    } else {
        FieldTarget::Scalar(target_format.or(target_name).unwrap_or_default())
    };

    Ok(FieldDef {
        name,
        target,
        many: cardinality == "many",
        optional,
        inherit: false,
        via,
    })
}

fn column_string(cols: &HashMap<String, RowValue>, key: &str) -> Result<String> {
    match cols.get(key) {
        Some(RowValue::Scalar(PropertyValue::String(s))) => Ok(s.clone()),
        _ => Err(anyhow!("column_string: expected '{key}' to be text")),
    }
}

fn column_int(cols: &HashMap<String, RowValue>, key: &str) -> Result<i64> {
    match cols.get(key) {
        Some(RowValue::Scalar(PropertyValue::Integer(i))) => Ok(*i),
        _ => Err(anyhow!("column_int: expected '{key}' to be an integer")),
    }
}

/// Finds an identifiable instance of `entity` by one of its `identifiers`.
/// Matching is by label + identifier value only — an instance's schema
/// version isn't relevant until you go on to read or edit its fields.
pub async fn resolve(graph: &Graph, entity: &str, identifier: &str) -> Result<Node> {
    let ctx = || format!("resolve: failed to find '{entity}' '{identifier}'");
    let q = query!("MATCH (i:Identifier {value:$identifier})<-[:HAS_VALUE {name:'identifiers'}]-(carrier) \
              MATCH (owner)-[:IS_A*0..1]->(carrier) \
              WHERE ANY(l IN labels(owner) WHERE l = $entity) \
              RETURN owner")
        .param("identifier", PropertyValue::String(identifier.to_string()))
        .param("entity", PropertyValue::String(entity.to_string()));

    let result = execute(graph, &q).await.with_context(ctx)?;
    result
        .nodes_for("owner")
        .into_iter()
        .next()
        .ok_or_else(|| anyhow!("no '{entity}' found for identifier '{identifier}'").context(ctx()))
}

pub type Selection = Vec<SelectionItem>;

#[derive(Debug, Clone, Deserialize)]
pub struct RefSelection {
    pub field: String,
    pub select: Selection,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ViaSelection {
    pub field: String,
    pub select: Selection,
    pub edge: Selection,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum SelectionItem {
    Leaf(String),
    Via(ViaSelection),
    Ref(RefSelection),
}

impl SelectionItem {
    pub fn field_name(&self) -> &str {
        match self {
            SelectionItem::Leaf(f) => f,
            SelectionItem::Ref(r) => &r.field,
            SelectionItem::Via(v) => &v.field,
        }
    }
}

pub fn validate_date(value: &Json) -> Result<String> {
    let s = value
        .as_str()
        .ok_or_else(|| anyhow!("validate_date: a date field must be given as a string"))?;
    let parsed: DateRepr = serde_json::from_value(Json::String(s.to_string()))
        .map_err(|e| anyhow!(e))
        .with_context(|| format!("validate_date: '{s}' is not a valid date"))?;
    let canonical = serde_json::to_value(&parsed)
        .with_context(|| "validate_date: failed to normalize the date".to_string())?;
    match canonical {
        Json::String(canonical) => Ok(canonical),
        _ => unreachable!("DateRepr always serializes to a string"),
    }
}