//! The values that cross the API boundary: property values (stored on nodes
//! and relationships, and bound as query parameters) and the result model
//! that backends fill in.

use std::collections::{BTreeMap, HashMap};

// ====================================================================== //
// Property values
// ====================================================================== //

#[derive(Debug, Clone, PartialEq)]
pub enum PropertyValue {
    String(String),
    Integer(i64),
    Float(f64),
    Boolean(bool),
    StringArray(Vec<String>),
    IntegerArray(Vec<i64>),
    FloatArray(Vec<f64>),
    BooleanArray(Vec<bool>),
    Null,
    /// A map of values. Only usable as a query parameter, never stored:
    /// `UNWIND $rows AS row ... row.key`.
    Map(BTreeMap<String, PropertyValue>),
    /// A list of maps. Only usable as a query parameter, never stored.
    MapArray(Vec<BTreeMap<String, PropertyValue>>),
}

impl PropertyValue {
    pub fn is_null(&self) -> bool {
        matches!(self, PropertyValue::Null)
    }

    /// A short name for the variant, for error messages.
    pub fn type_name(&self) -> &'static str {
        match self {
            PropertyValue::String(_) => "string",
            PropertyValue::Integer(_) => "integer",
            PropertyValue::Float(_) => "float",
            PropertyValue::Boolean(_) => "boolean",
            PropertyValue::StringArray(_) => "list of strings",
            PropertyValue::IntegerArray(_) => "list of integers",
            PropertyValue::FloatArray(_) => "list of floats",
            PropertyValue::BooleanArray(_) => "list of booleans",
            PropertyValue::Null => "null",
            PropertyValue::Map(_) => "map",
            PropertyValue::MapArray(_) => "list of maps",
        }
    }

    /// `true` for the parameter-only variants that can't be stored as a
    /// property value.
    pub fn is_parameter_only(&self) -> bool {
        matches!(self, PropertyValue::Map(_) | PropertyValue::MapArray(_))
    }
}

impl From<BTreeMap<String, PropertyValue>> for PropertyValue {
    fn from(v: BTreeMap<String, PropertyValue>) -> Self {
        PropertyValue::Map(v)
    }
}

impl From<Vec<BTreeMap<String, PropertyValue>>> for PropertyValue {
    fn from(v: Vec<BTreeMap<String, PropertyValue>>) -> Self {
        PropertyValue::MapArray(v)
    }
}

impl From<&str> for PropertyValue {
    fn from(v: &str) -> Self {
        PropertyValue::String(v.to_string())
    }
}

impl From<String> for PropertyValue {
    fn from(v: String) -> Self {
        PropertyValue::String(v)
    }
}

impl From<i64> for PropertyValue {
    fn from(v: i64) -> Self {
        PropertyValue::Integer(v)
    }
}

impl From<i32> for PropertyValue {
    fn from(v: i32) -> Self {
        PropertyValue::Integer(v.into())
    }
}

impl From<f64> for PropertyValue {
    fn from(v: f64) -> Self {
        PropertyValue::Float(v)
    }
}

impl From<bool> for PropertyValue {
    fn from(v: bool) -> Self {
        PropertyValue::Boolean(v)
    }
}

impl From<Vec<String>> for PropertyValue {
    fn from(v: Vec<String>) -> Self {
        PropertyValue::StringArray(v)
    }
}

impl From<Vec<i64>> for PropertyValue {
    fn from(v: Vec<i64>) -> Self {
        PropertyValue::IntegerArray(v)
    }
}

impl From<Vec<f64>> for PropertyValue {
    fn from(v: Vec<f64>) -> Self {
        PropertyValue::FloatArray(v)
    }
}

impl From<Vec<bool>> for PropertyValue {
    fn from(v: Vec<bool>) -> Self {
        PropertyValue::BooleanArray(v)
    }
}

// ====================================================================== //
// Result model
// ====================================================================== //

/// A backend's handle for a node. Opaque, unique among live nodes, and
/// possibly reused after a delete: never persist it (see the dialect notes
/// on `id()`).
pub type NodeId = i64;
pub type RelationId = i64;

/// A node in the graph. `label` is the first of `labels`, kept for callers
/// that only ever give a node one label; the order of `labels` is whatever
/// the database reports, so don't rely on it when there are several.
#[derive(Debug, Clone)]
pub struct Node {
    pub id: NodeId,
    pub label: String,
    pub labels: Vec<String>,
    pub properties: HashMap<String, PropertyValue>,
}

/// A relation between two [`Node`]s.
#[derive(Debug, Clone)]
pub struct Relation {
    pub id: RelationId,
    pub label: String,
    pub from: NodeId,
    pub to: NodeId,
    pub properties: HashMap<String, PropertyValue>,
}

/// A path: `nodes.len() == relations.len() + 1`, and `relations[i]` joins
/// `nodes[i]` and `nodes[i + 1]`. A zero-length path (e.g. from `*0..`) is a
/// single node and no relations.
///
/// For a relation inside a path, `from`/`to` are its endpoints in path
/// order, which is not necessarily the direction it is stored in (the driver
/// reports path relationships without their stored direction).
#[derive(Debug, Clone)]
pub struct Path {
    pub nodes: Vec<Node>,
    pub relations: Vec<Relation>,
}

impl Path {
    /// The number of relationships, like Cypher's `length(p)`.
    pub fn len(&self) -> usize {
        self.relations.len()
    }

    /// `true` for a zero-length path (a single node).
    pub fn is_empty(&self) -> bool {
        self.relations.is_empty()
    }

    pub fn start(&self) -> Option<&Node> {
        self.nodes.first()
    }

    pub fn end(&self) -> Option<&Node> {
        self.nodes.last()
    }
}

#[derive(Debug, Clone)]
pub struct Row {
    pub columns: HashMap<String, RowValue>,
}

/// One value in a result row. What a column holds is known statically from
/// the query (`resolve::Analysis::result`), so a `Node` column only ever
/// yields `Node` (or `Scalar(Null)` for an `OPTIONAL MATCH` that found
/// nothing), and so on.
#[derive(Debug, Clone)]
pub enum RowValue {
    Node(Node),
    Relation(Relation),
    /// A path (`MATCH p = ...`).
    Path(Path),
    /// A list: the relationships bound by a variable-length pattern
    /// (`[r*1..3]`), or the result of `collect(...)` over nodes.
    List(Vec<RowValue>),
    /// Any scalar, or a homogeneous list of scalars, or null.
    Scalar(PropertyValue),
}

#[derive(Debug, Clone)]
pub struct QueryResult {
    pub rows: Vec<Row>,
}

impl QueryResult {
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// All nodes across all rows that were returned under a given column name.
    pub fn nodes_for(self, col: &str) -> Vec<Node> {
        self.rows
            .into_iter()
            .filter_map(|mut row| match row.columns.remove(col) {
                Some(RowValue::Node(n)) => Some(n),
                _ => None,
            })
            .collect()
    }

    /// All relations across all rows under a given column name.
    pub fn relations_for(self, col: &str) -> Vec<Relation> {
        self.rows
            .into_iter()
            .filter_map(|mut row| match row.columns.remove(col) {
                Some(RowValue::Relation(r)) => Some(r),
                _ => None,
            })
            .collect()
    }

    /// All paths across all rows under a given column name.
    pub fn paths_for(self, col: &str) -> Vec<Path> {
        self.rows
            .into_iter()
            .filter_map(|mut row| match row.columns.remove(col) {
                Some(RowValue::Path(p)) => Some(p),
                _ => None,
            })
            .collect()
    }

    /// All scalar values across all rows under a given column name (nulls
    /// included, so the result lines up with the rows).
    pub fn scalars_for(self, col: &str) -> Vec<PropertyValue> {
        self.rows
            .into_iter()
            .filter_map(|mut row| match row.columns.remove(col) {
                Some(RowValue::Scalar(v)) => Some(v),
                _ => None,
            })
            .collect()
    }

    /// Paired (relation, node) tuples — the core primitive for traversal.
    pub fn edges(self, rel_col: &str, node_col: &str) -> Vec<(Relation, Node)> {
        self.rows
            .into_iter()
            .filter_map(|mut row| {
                let rel = match row.columns.remove(rel_col)? {
                    RowValue::Relation(r) => r,
                    _ => return None,
                };
                let node = match row.columns.remove(node_col)? {
                    RowValue::Node(n) => n,
                    _ => return None,
                };
                Some((rel, node))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: i64) -> Node {
        Node {
            id,
            label: "L".into(),
            labels: vec!["L".into()],
            properties: HashMap::new(),
        }
    }

    fn rel(id: i64) -> Relation {
        Relation {
            id,
            label: "R".into(),
            from: 1,
            to: 2,
            properties: HashMap::new(),
        }
    }

    fn row(cols: Vec<(&str, RowValue)>) -> Row {
        Row {
            columns: cols.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        }
    }

    #[test]
    fn conversions() {
        assert_eq!(PropertyValue::from("a"), PropertyValue::String("a".into()));
        assert_eq!(PropertyValue::from(3i64), PropertyValue::Integer(3));
        assert_eq!(PropertyValue::from(3), PropertyValue::Integer(3));
        assert_eq!(PropertyValue::from(true), PropertyValue::Boolean(true));
        assert_eq!(
            PropertyValue::from(vec![1i64, 2]),
            PropertyValue::IntegerArray(vec![1, 2])
        );
        // Reflexive: existing `.param("x", PropertyValue::...)` calls still work.
        let v = PropertyValue::Float(1.5);
        assert_eq!(PropertyValue::from(v.clone()), v);
        assert!(PropertyValue::Null.is_null());
        assert_eq!(PropertyValue::Integer(1).type_name(), "integer");
    }

    #[test]
    fn column_accessors() {
        let res = QueryResult {
            rows: vec![
                row(vec![
                    ("n", RowValue::Node(node(1))),
                    ("r", RowValue::Relation(rel(10))),
                    ("v", RowValue::Scalar(PropertyValue::Integer(7))),
                ]),
                row(vec![
                    ("n", RowValue::Scalar(PropertyValue::Null)),
                    ("r", RowValue::Relation(rel(11))),
                    ("v", RowValue::Scalar(PropertyValue::Null)),
                ]),
            ],
        };
        assert_eq!(res.len(), 2);
        assert_eq!(res.clone().nodes_for("n").len(), 1);
        assert_eq!(res.clone().relations_for("r").len(), 2);
        assert_eq!(
            res.clone().scalars_for("v"),
            [PropertyValue::Integer(7), PropertyValue::Null]
        );
        assert_eq!(res.clone().edges("r", "n").len(), 1);
        assert!(res.nodes_for("missing").is_empty());
    }

    #[test]
    fn paths() {
        let p = Path {
            nodes: vec![node(1), node(2), node(3)],
            relations: vec![rel(10), rel(11)],
        };
        assert_eq!(p.len(), 2);
        assert!(!p.is_empty());
        assert_eq!(p.start().unwrap().id, 1);
        assert_eq!(p.end().unwrap().id, 3);

        let zero = Path {
            nodes: vec![node(1)],
            relations: vec![],
        };
        assert!(zero.is_empty());
        assert_eq!(zero.start().unwrap().id, zero.end().unwrap().id);

        let res = QueryResult {
            rows: vec![row(vec![("p", RowValue::Path(p))])],
        };
        assert_eq!(res.paths_for("p").len(), 1);
    }
}