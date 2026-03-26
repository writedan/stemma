/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

use neo4rs::{Graph, Node as NeoNode, Path as NeoPath, Relation as NeoRelation, Row as NeoRow};

use crate::cypher::compile;
use crate::pattern::{Expression, LogicalPlan, Projection, ProjectionItem, PropertyValue, Query};
use crate::runtime::{Node, NodeId, Path, PathSegment, QueryResult, Relation, Row, RowValue};

/* ============================
 * Errors
 * ============================
 */

#[derive(Debug)]
pub enum Neo4jError {
    /// The logical plan could not be compiled to Cypher.
    Compilation(String),
    /// A neo4rs driver error occurred during execution or result streaming.
    Driver(neo4rs::Error),
    /// A property on a node or relation could not be read as any supported
    /// [`PropertyValue`] variant.
    PropertyRead { context: String, key: String },
}

impl std::fmt::Display for Neo4jError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Neo4jError::Compilation(msg) => write!(f, "compilation error: {msg}"),
            Neo4jError::Driver(e) => write!(f, "driver error: {e}"),
            Neo4jError::PropertyRead { context, key } => {
                write!(f, "could not read property '{key}' on {context}")
            }
        }
    }
}

impl std::error::Error for Neo4jError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Neo4jError::Driver(e) => Some(e),
            _ => None,
        }
    }
}

impl From<neo4rs::Error> for Neo4jError {
    fn from(e: neo4rs::Error) -> Self {
        Neo4jError::Driver(e)
    }
}

/* ============================
 * Public API
 * ============================
 */

/// Execute a [`Query`] against a running Neo4j instance and return the
/// collected results.
pub async fn execute(graph: &Graph, query: &Query) -> Result<QueryResult, Neo4jError> {
    let plan = query.lower();
    execute_plan(graph, &plan, query).await
}

/// Execute a pre-built [`LogicalPlan`] against the provided [`Graph`].
pub(crate) async fn execute_plan(
    graph: &Graph,
    plan: &LogicalPlan,
    query: &Query,
) -> Result<QueryResult, Neo4jError> {
    let compiled = compile(plan).map_err(Neo4jError::Compilation)?;
    let columns = projected_columns(plan);

    let mut neo_query = neo4rs::query(&compiled.cypher);
    for (name, value) in query.parameters() {
        neo_query = bind_param(neo_query, name, value);
    }

    let mut stream = graph.execute(neo_query).await?;
    let mut rows: Vec<Row> = Vec::new();

    while let Ok(Some(neo_row)) = stream.next().await {
        rows.push(map_row(&neo_row, &columns)?);
    }

    Ok(QueryResult { rows })
}

/* ============================
 * Column extraction
 * ============================
 */

fn projected_columns(plan: &LogicalPlan) -> Vec<String> {
    match plan {
        LogicalPlan::Project { projection, .. } => projection_column_names(projection),
        LogicalPlan::Filter    { input, .. }
        | LogicalPlan::Paginate { input, .. }
        | LogicalPlan::Set      { input, .. }
        | LogicalPlan::Aggregate { input, .. } => projected_columns(input),
        LogicalPlan::Union { branches, .. } => {
            branches.first().map(projected_columns).unwrap_or_default()
        }
        _ => vec![],
    }
}

fn projection_column_names(proj: &Projection) -> Vec<String> {
    proj.items.iter().map(column_name_for_item).collect()
}

fn column_name_for_item(item: &ProjectionItem) -> String {
    if let Some(alias) = &item.alias {
        return alias.clone();
    }
    match &item.expression {
        Expression::Variable(name) => name.clone(),
        Expression::Property { variable, property } => format!("{variable}.{property}"),
        other => format!("{other:?}"),
    }
}

/* ============================
 * Row mapping
 * ============================
 */

/// Map a single Neo4j result row into a [`Row`], preserving the column name
/// each value was returned under.
fn map_row(neo_row: &NeoRow, columns: &[String]) -> Result<Row, Neo4jError> {
    let mut col_map = std::collections::HashMap::new();

    for col in columns {
        let value = if let Ok(n) = neo_row.get::<NeoNode>(col.as_str()) {
            RowValue::Node(map_node(&n)?)
        } else if let Ok(r) = neo_row.get::<NeoRelation>(col.as_str()) {
            RowValue::Relation(map_relation(&r)?)
        } else if let Ok(p) = neo_row.get::<NeoPath>(col.as_str()) {
            RowValue::Path(map_path(&p)?)
        } else {
            RowValue::Scalar(read_scalar(neo_row, col)?)
        };

        col_map.insert(col.clone(), value);
    }

    Ok(Row { columns: col_map })
}

/* ============================
 * Structural type mapping
 * ============================
 */

fn map_node(n: &NeoNode) -> Result<Node, Neo4jError> {
    Ok(Node {
        id: n.id(),
        label: n.labels().into_iter().next().unwrap_or("").to_string(),
        properties: read_node_properties(n)?,
    })
}

fn map_relation(r: &NeoRelation) -> Result<Relation, Neo4jError> {
    Ok(Relation {
        id: r.id(),
        label: r.typ().to_string(),
        from: r.start_node_id(),
        to: r.end_node_id(),
        properties: read_relation_properties(r)?,
    })
}

fn map_path(p: &NeoPath) -> Result<Path, Neo4jError> {
    let neo_nodes = p.nodes();
    let neo_rels = p.rels();

    let mut segments = Vec::new();

    for (i, rel) in neo_rels.iter().enumerate() {
        let from_neo = neo_nodes.get(i).ok_or(Neo4jError::Driver(
            neo4rs::Error::ConversionError,
        ))?;
        let to_neo = neo_nodes.get(i + 1).ok_or(Neo4jError::Driver(
            neo4rs::Error::ConversionError,
        ))?;

        let from = map_node(from_neo)?;
        let to = map_node(to_neo)?;

        segments.push(PathSegment {
            relation: Relation {
                id: rel.id(),
                label: rel.typ().to_string(),
                from: from.id,
                to: to.id,
                properties: read_unbounded_relation_properties(rel)?,
            },
            from,
            to,
        });
    }

    Ok(Path { segments })
}

/* ============================
 * Property reading
 * ============================
 */

fn read_node_properties(
    n: &NeoNode,
) -> Result<std::collections::HashMap<String, PropertyValue>, Neo4jError> {
    n.keys().into_iter().map(|key| {
        read_typed_property(
            key,
            |k| n.get::<String>(k).ok(),
            |k| n.get::<i64>(k).ok(),
            |k| n.get::<f64>(k).ok(),
            |k| n.get::<bool>(k).ok(),
            |k| n.get::<Vec<String>>(k).ok(),
            |k| n.get::<Vec<i64>>(k).ok(),
            |k| n.get::<Vec<f64>>(k).ok(),
            |k| n.get::<Vec<bool>>(k).ok(),
        )
        .map(|v| (key.to_string(), v))
    })
    .collect()
}

fn read_relation_properties(
    r: &NeoRelation,
) -> Result<std::collections::HashMap<String, PropertyValue>, Neo4jError> {
    r.keys().into_iter().map(|key| {
        read_typed_property(
            key,
            |k| r.get::<String>(k).ok(),
            |k| r.get::<i64>(k).ok(),
            |k| r.get::<f64>(k).ok(),
            |k| r.get::<bool>(k).ok(),
            |k| r.get::<Vec<String>>(k).ok(),
            |k| r.get::<Vec<i64>>(k).ok(),
            |k| r.get::<Vec<f64>>(k).ok(),
            |k| r.get::<Vec<bool>>(k).ok(),
        )
        .map(|v| (key.to_string(), v))
    })
    .collect()
}

fn read_unbounded_relation_properties(
    r: &neo4rs::UnboundedRelation,
) -> Result<std::collections::HashMap<String, PropertyValue>, Neo4jError> {
    r.keys().into_iter().map(|key| {
        read_typed_property(
            key,
            |k| r.get::<String>(k).ok(),
            |k| r.get::<i64>(k).ok(),
            |k| r.get::<f64>(k).ok(),
            |k| r.get::<bool>(k).ok(),
            |k| r.get::<Vec<String>>(k).ok(),
            |k| r.get::<Vec<i64>>(k).ok(),
            |k| r.get::<Vec<f64>>(k).ok(),
            |k| r.get::<Vec<bool>>(k).ok(),
        )
        .map(|v| (key.to_string(), v))
    })
    .collect()
}

/// Try each scalar type in specificity order. Integer before float to avoid
/// widening a whole number to f64.
#[allow(clippy::too_many_arguments)]
fn read_typed_property(
    key: &str,
    get_string:       impl Fn(&str) -> Option<String>,
    get_i64:          impl Fn(&str) -> Option<i64>,
    get_f64:          impl Fn(&str) -> Option<f64>,
    get_bool:         impl Fn(&str) -> Option<bool>,
    get_string_array: impl Fn(&str) -> Option<Vec<String>>,
    get_i64_array:    impl Fn(&str) -> Option<Vec<i64>>,
    get_f64_array:    impl Fn(&str) -> Option<Vec<f64>>,
    get_bool_array:   impl Fn(&str) -> Option<Vec<bool>>,
) -> Result<PropertyValue, Neo4jError> {
    if let Some(v) = get_i64(key)          { return Ok(PropertyValue::Integer(v)); }
    if let Some(v) = get_f64(key)          { return Ok(PropertyValue::Float(v)); }
    if let Some(v) = get_bool(key)         { return Ok(PropertyValue::Boolean(v)); }
    if let Some(v) = get_string(key)       { return Ok(PropertyValue::String(v)); }
    if let Some(v) = get_i64_array(key)    { return Ok(PropertyValue::IntegerArray(v)); }
    if let Some(v) = get_f64_array(key)    { return Ok(PropertyValue::FloatArray(v)); }
    if let Some(v) = get_bool_array(key)   { return Ok(PropertyValue::BooleanArray(v)); }
    if let Some(v) = get_string_array(key) { return Ok(PropertyValue::StringArray(v)); }
    Ok(PropertyValue::Null)
}

/* ============================
 * Scalar column reading
 * ============================
 */

fn read_scalar(row: &NeoRow, col: &str) -> Result<PropertyValue, Neo4jError> {
    if let Ok(v) = row.get::<i64>(col)         { return Ok(PropertyValue::Integer(v)); }
    if let Ok(v) = row.get::<f64>(col)         { return Ok(PropertyValue::Float(v)); }
    if let Ok(v) = row.get::<bool>(col)        { return Ok(PropertyValue::Boolean(v)); }
    if let Ok(v) = row.get::<String>(col)      { return Ok(PropertyValue::String(v)); }
    if let Ok(v) = row.get::<Vec<i64>>(col)    { return Ok(PropertyValue::IntegerArray(v)); }
    if let Ok(v) = row.get::<Vec<f64>>(col)    { return Ok(PropertyValue::FloatArray(v)); }
    if let Ok(v) = row.get::<Vec<bool>>(col)   { return Ok(PropertyValue::BooleanArray(v)); }
    if let Ok(v) = row.get::<Vec<String>>(col) { return Ok(PropertyValue::StringArray(v)); }
    Ok(PropertyValue::Null)
}

/* ============================
 * Parameter binding
 * ============================
 */

fn bind_param(q: neo4rs::Query, name: &str, value: &PropertyValue) -> neo4rs::Query {
    match value {
        PropertyValue::String(s)       => q.param(name, s.clone()),
        PropertyValue::Integer(i)      => q.param(name, *i),
        PropertyValue::Float(f)        => q.param(name, *f),
        PropertyValue::Boolean(b)      => q.param(name, *b),
        PropertyValue::StringArray(v)  => q.param(name, v.clone()),
        PropertyValue::IntegerArray(v) => q.param(name, v.clone()),
        PropertyValue::FloatArray(v)   => q.param(name, v.clone()),
        PropertyValue::BooleanArray(v) => q.param(name, v.clone()),
        PropertyValue::Null            => q,
    }
}