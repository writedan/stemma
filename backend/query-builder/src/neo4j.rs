/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

use neo4rs::{Graph, Node as NeoNode, Path as NeoPath, Relation as NeoRelation, Row};

use crate::cypher::compile;
use crate::pattern::{Expression, LogicalPlan, Projection, ProjectionItem, PropertyValue, Query};
use crate::runtime::{
    Node, NodeId, Path, PathSegment, QueryResult, Relation, RelationId, Variable,
};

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
///
/// The query is lowered to a [`LogicalPlan`], compiled to Cypher, executed via
/// the provided [`Graph`], and each returned row is mapped into the runtime
/// types defined in [`crate::runtime`].
pub async fn execute(graph: &Graph, query: &Query) -> Result<QueryResult, Neo4jError> {
    let plan = query.lower();
    execute_plan(graph, &plan, query).await
}

/// Execute a pre-built [`LogicalPlan`] against the provided [`Graph`].
///
/// Parameters are taken from `query.parameters()` and bound before execution.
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

    let mut nodes: Vec<Node>         = Vec::new();
    let mut relations: Vec<Relation> = Vec::new();
    let mut paths: Vec<Path>         = Vec::new();
    let mut variables: Vec<Variable> = Vec::new();

    while let Ok(Some(row)) = stream.next().await {
        map_row(&row, &columns, &mut nodes, &mut relations, &mut paths, &mut variables)?;
    }

    Ok(QueryResult { nodes, relations, paths, variables })
}

/* ============================
 * Column extraction
 * ============================
 */

/// Walk the logical plan to find the final `Project` node and collect the
/// effective column name for each projected item (alias if present, otherwise
/// the variable or property reference name).
fn projected_columns(plan: &LogicalPlan) -> Vec<String> {
    match plan {
        LogicalPlan::Project { projection, .. } => projection_column_names(projection),
        LogicalPlan::Filter   { input, .. }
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

/// Map a single result row into the four runtime collections.
///
/// For each projected column we probe the value by attempting to deserialise
/// it as a `Node`, `Relation`, or `Path` in order (each `get` call returns a
/// `Result` — `Ok` means the type matched, `Err` means it didn't). Anything
/// that doesn't match a structural type falls through to scalar reading.
fn map_row(
    row: &Row,
    columns: &[String],
    nodes: &mut Vec<Node>,
    relations: &mut Vec<Relation>,
    paths: &mut Vec<Path>,
    variables: &mut Vec<Variable>,
) -> Result<(), Neo4jError> {
    for col in columns {
        if let Ok(n) = row.get::<NeoNode>(col) {
            nodes.push(map_node(&n)?);
        } else if let Ok(r) = row.get::<NeoRelation>(col) {
            relations.push(map_relation(&r)?);
        } else if let Ok(p) = row.get::<NeoPath>(col) {
            paths.push(map_path(&p)?);
        } else {
            let value = read_scalar(row, col)?;
            variables.push(Variable { name: col.clone(), value });
        }
    }
    Ok(())
}

/* ============================
 * Structural type mapping
 * ============================
 */

fn map_node(n: &NeoNode) -> Result<Node, Neo4jError> {
    let id    = NodeId(n.id().to_string());
    // labels() returns Vec<&str> in 0.8.x
    let label = n.labels().into_iter().next().unwrap_or("").to_string();
    let properties = read_node_properties(n)?;
    Ok(Node { id, label, properties })
}

fn map_relation(r: &NeoRelation) -> Result<Relation, Neo4jError> {
    let id    = RelationId(r.id().to_string());
    let label = r.typ().to_string();
    let from  = NodeId(r.start_node_id().to_string());
    let to    = NodeId(r.end_node_id().to_string());
    let properties = read_relation_properties(r)?;
    Ok(Relation { id, label, from, to, properties })
}

fn map_path(p: &NeoPath) -> Result<Path, Neo4jError> {
    let neo_nodes = p.nodes();
    let neo_rels  = p.rels(); // Vec<UnboundedRelation>

    let mut segments = Vec::new();

    for (i, rel) in neo_rels.iter().enumerate() {
        // A valid path always has one more node than relationships.
        // If Neo4j returns a malformed path this would panic; we guard
        // defensively with an error instead.
        let from_neo = neo_nodes.get(i).ok_or_else(|| {
            Neo4jError::Driver(neo4rs::Error::ConversionError)
        })?;
        let to_neo = neo_nodes.get(i + 1).ok_or_else(|| {
            Neo4jError::Driver(neo4rs::Error::ConversionError)
        })?;

        let from = map_node(from_neo)?;
        let to   = map_node(to_neo)?;

        // UnboundedRelation has no start/end node ids — reconstruct from the
        // adjacent path nodes.
        let relation = Relation {
            id:         RelationId(rel.id().to_string()),
            label:      rel.typ().to_string(),
            from:       from.id.clone(),
            to:         to.id.clone(),
            properties: read_unbounded_relation_properties(rel)?,
        };

        segments.push(PathSegment { from, relation, to });
    }

    Ok(Path { segments })
}

/* ============================
 * Property reading
 * ============================
 */

/// Read all properties from a `Node` using `Node::keys()` to enumerate them,
/// then `Node::get::<T>` to deserialise each value.
fn read_node_properties(
    n: &NeoNode,
) -> Result<std::collections::HashMap<String, PropertyValue>, Neo4jError> {
    let mut map = std::collections::HashMap::new();
    for key in n.keys() {
        let value = read_node_property(n, key)?;
        map.insert(key.to_string(), value);
    }
    Ok(map)
}

fn read_node_property(n: &NeoNode, key: &str) -> Result<PropertyValue, Neo4jError> {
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
        "node",
    )
}

/// `Relation::keys()` follows the same pattern as `Node::keys()`.
fn read_relation_properties(
    r: &NeoRelation,
) -> Result<std::collections::HashMap<String, PropertyValue>, Neo4jError> {
    let mut map = std::collections::HashMap::new();
    for key in r.keys() {
        let value = read_relation_property(r, key)?;
        map.insert(key.to_string(), value);
    }
    Ok(map)
}

fn read_relation_property(r: &NeoRelation, key: &str) -> Result<PropertyValue, Neo4jError> {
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
        "relation",
    )
}

fn read_unbounded_relation_properties(
    r: &neo4rs::UnboundedRelation,
) -> Result<std::collections::HashMap<String, PropertyValue>, Neo4jError> {
    let mut map = std::collections::HashMap::new();
    for key in r.keys() {
        let value = read_typed_property(
            key,
            |k| r.get::<String>(k).ok(),
            |k| r.get::<i64>(k).ok(),
            |k| r.get::<f64>(k).ok(),
            |k| r.get::<bool>(k).ok(),
            |k| r.get::<Vec<String>>(k).ok(),
            |k| r.get::<Vec<i64>>(k).ok(),
            |k| r.get::<Vec<f64>>(k).ok(),
            |k| r.get::<Vec<bool>>(k).ok(),
            "relation",
        )?;
        map.insert(key.to_string(), value);
    }
    Ok(map)
}

/// Generic property reader: tries each scalar type in specificity order,
/// falling back to `Null` if none match.
///
/// The eight closures allow this function to work uniformly across `Node`,
/// `Relation`, and `UnboundedRelation` without trait objects or boxing.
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
    _context: &str,
) -> Result<PropertyValue, Neo4jError> {
    // Integer before float to avoid widening a whole number to f64.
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

/// Try to read a projected row column as a scalar [`PropertyValue`].
///
/// Row::get returns `Result<T, DeError>` in neo4rs 0.8.x — `Ok` means the
/// type matched, `Err` means it didn't. We use `.ok()` to convert to `Option`
/// and try each type in turn.
fn read_scalar(row: &Row, col: &str) -> Result<PropertyValue, Neo4jError> {
    // Integer before float to prevent a whole-number integer being read as f64.
    if let Ok(v) = row.get::<i64>(col)          { return Ok(PropertyValue::Integer(v)); }
    if let Ok(v) = row.get::<f64>(col)          { return Ok(PropertyValue::Float(v)); }
    if let Ok(v) = row.get::<bool>(col)         { return Ok(PropertyValue::Boolean(v)); }
    if let Ok(v) = row.get::<String>(col)       { return Ok(PropertyValue::String(v)); }
    if let Ok(v) = row.get::<Vec<i64>>(col)     { return Ok(PropertyValue::IntegerArray(v)); }
    if let Ok(v) = row.get::<Vec<f64>>(col)     { return Ok(PropertyValue::FloatArray(v)); }
    if let Ok(v) = row.get::<Vec<bool>>(col)    { return Ok(PropertyValue::BooleanArray(v)); }
    if let Ok(v) = row.get::<Vec<String>>(col)  { return Ok(PropertyValue::StringArray(v)); }
    Ok(PropertyValue::Null)
}

/* ============================
 * Parameter binding
 * ============================
 */

/// Bind a single [`PropertyValue`] parameter onto a neo4rs query.
///
/// All scalar types (`String`, `i64`, `f64`, `bool`, `Vec<T>`) implement
/// `Into<BoltType>` in neo4rs 0.8.x. `Null` is represented by binding an
/// empty string wrapped as a typed null via the `neo4rs::BoltType::Null`
/// path — since `BoltNull` does not implement `Into<BoltType>` directly, we
/// skip binding null parameters entirely and rely on Cypher's implicit null
/// semantics for missing parameters.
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
        // BoltNull does not implement Into<BoltType> in neo4rs 0.8.x.
        // Skipping the binding causes Cypher to treat the parameter as null,
        // which is the correct semantic.
        PropertyValue::Null => q,
    }
}