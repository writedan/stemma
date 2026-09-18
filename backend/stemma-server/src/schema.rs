/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

use anyhow::{anyhow, Result, Context};
use neo4rs::Graph;
use query_builder::neo4j::execute;
use query_builder::runtime::{RowValue, Node};
use query_builder::pattern::PropertyValue;
use query_builder::query;
use std::collections::HashMap;
use serde::Deserialize;
use stemma_date::DateRepr;
use serde_json::Value as Json;

#[derive(Debug, Clone, PartialEq)]
pub enum FieldTarget {
    Entity(String),
    Type(String),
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

pub async fn entity_exists(graph: &Graph, name: &str) -> Result<bool> {
    let ctx = || format!("entity_exists: failed to check whether '{name}' is a known entity");
    let q = query!("MATCH (e:SchemeEntity {name:$name, scheme:1}) RETURN e")
        .param("name", PropertyValue::String(name.to_string()));
    let result = execute(graph, &q).await.map_err(|e| anyhow!(e)).with_context(ctx)?;
    Ok(!result.nodes_for("e").is_empty())
}

pub async fn entity_fields(graph: &Graph, name: &str) -> Result<Vec<FieldDef>> {
    load_fields(graph, "SchemeEntity", name)
        .await
        .with_context(|| format!("entity_fields: failed to read the fields of '{name}'"))
}

pub async fn variant_fields(graph: &Graph, name: &str) -> Result<Option<Vec<FieldDef>>> {
    let ctx = || format!("variant_fields: failed to read the fields of '{name}'");
    let exists_q = query!("MATCH (t:SchemeType {name:$name, scheme:1}) RETURN t")
        .param("name", PropertyValue::String(name.to_string()));
    let exists = execute(graph, &exists_q).await.map_err(|e| anyhow!(e)).with_context(ctx)?;
    if exists.nodes_for("t").is_empty() {
        return Err(anyhow!("'{name}' is not a known type or variant").context(ctx()));
    }
    let fields = load_fields(graph, "SchemeType", name).await.with_context(ctx)?;
    Ok(if fields.is_empty() { None } else { Some(fields) })
}

pub async fn via_target(graph: &Graph, edge_entity: &str) -> Result<String> {
    let ctx = || format!("via_target: failed to find the target of '{edge_entity}'");
    let q = query!("MATCH (e:SchemeEntity {name:$name, scheme:1})-[:HAS_TARGET]->(t) RETURN t.name AS name")
        .param("name", PropertyValue::String(edge_entity.to_string()));
    let result = execute(graph, &q).await.map_err(|e| anyhow!(e)).with_context(ctx)?;
    let row = result.rows.into_iter().next().ok_or_else(|| {
        anyhow!("'{edge_entity}' is not set up correctly in the schema").context(ctx())
    })?;
    column_string(&row.columns, "name").with_context(ctx)
}

async fn load_fields(graph: &Graph, owner_label: &str, name: &str) -> Result<Vec<FieldDef>> {
    let ctx = || format!("load_fields: failed to read the fields of '{name}'");
    let cy = format!(
        "MATCH (owner:{owner_label} {{name:$name, scheme:1}})-[r:HAS_FIELD]->(target) \
         RETURN r.name AS fieldName, r.cardinality AS cardinality, r.optional AS optional, \
                r.via AS via, labels(target) AS targetLabels, target.name AS targetName, \
                target.format AS targetFormat"
    );
    let q = query!(cy).param("name", PropertyValue::String(name.to_string()));
    let result = execute(graph, &q).await.map_err(|e| anyhow!(e)).with_context(ctx)?;

    let mut fields = Vec::new();
    for row in result.rows {
        fields.push(field_from_row(&row.columns).with_context(ctx)?);
    }

    let cy2 = format!(
        "MATCH (owner:{owner_label} {{name:$name, scheme:1}})-[r:INHERITS_FROM]->(target) \
         RETURN r.name AS fieldName, target.name AS targetName"
    );
    let q2 = query!(cy2).param("name", PropertyValue::String(name.to_string()));
    let result2 = execute(graph, &q2).await.map_err(|e| anyhow!(e)).with_context(ctx)?;
    for row in result2.rows {
        let cols = &row.columns;
        fields.push(FieldDef {
            name: column_string(cols, "fieldName").with_context(ctx)?,
            target: FieldTarget::Entity(column_string(cols, "targetName").with_context(ctx)?),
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
        FieldTarget::Entity(
            target_name.ok_or_else(|| anyhow!("field_from_row: an entity target is missing its name"))?,
        )
    } else if target_labels.iter().any(|l| l == "SchemeType") {
        FieldTarget::Type(
            target_name.ok_or_else(|| anyhow!("field_from_row: a type target is missing its name"))?,
        )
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

pub async fn resolve(graph: &Graph, entity: &str, identifier: &str) -> Result<Node> {
    let ctx = || format!("resolve: failed to find '{entity}' '{identifier}'");
    let q = query!("MATCH (i:Identifier {value:$identifier})<-[:HAS_VALUE {name:'identifiers'}]-(carrier) \
              MATCH (owner)-[:IS_A*0..1]->(carrier) \
              WHERE ANY(l IN labels(owner) WHERE l = $entity) \
              RETURN owner")
        .param("identifier", PropertyValue::String(identifier.to_string()))
        .param("entity", PropertyValue::String(entity.to_string()));

    let result = execute(graph, &q).await.map_err(|e| anyhow!(e)).with_context(ctx)?;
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

/// Whether `entity` carries its own `identifiers` field (i.e. can be
/// referenced by `{"identifier": "..."}` rather than only inline
/// `{"create": {...}}`). Note this only makes sense for entities — variants
/// (`SchemeType`) never carry `identifiers` and are never identifiable.
pub async fn is_identifiable(graph: &Graph, entity: &str) -> Result<bool> {
    let ctx = || format!("is_identifiable: failed to check whether '{entity}' is identifiable");
    let fields = entity_fields(graph, entity).await.with_context(ctx)?;
    Ok(fields.iter().any(|f| f.name == "identifiers"))
}