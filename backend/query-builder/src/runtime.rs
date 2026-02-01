use crate::pattern::PropertyValue;
use std::collections::HashMap;
use crate::pattern::Query;

/// A node in the graph.
#[derive(Debug, Clone)]
pub struct Node {
    pub id: NodeId,
    pub label: String,
    pub properties: HashMap<String, PropertyValue>,
}

/// The unique identifier associated with a [`Node`] as maintained by the database.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeId(pub String);

/// A relation between two [`Node`]s.
#[derive(Debug, Clone)]
pub struct Relation {
    pub id: RelationId,
    pub label: String,
    pub from: NodeId,
    pub to: NodeId,
    pub properties: HashMap<String, PropertyValue>,
}

/// The unique identifier associated with a [`Relation`] as maintained by the database.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RelationId(pub String);

/// A path between two [`Node`]s.
#[derive(Debug, Clone)]
pub struct Path {
    pub segments: Vec<PathSegment>,
}

/// A particular segment which all together compose a [`Path`].
#[derive(Debug, Clone)]
pub struct PathSegment {
    pub from: Node,
    pub relation: Relation,
    pub to: Node,
}

/// A single value which can be returned from a query which is none of a [`Node`], [`Relation`], or [`Path`].
#[derive(Debug, Clone)]
pub struct Variable {
    pub name: String,
    pub value: PropertyValue
}

#[derive(Debug, Clone)]
pub struct QueryResult {
    nodes: Vec<Node>,
    relations: Vec<Relation>,
    paths: Vec<Path>,
    variables: Vec<Variable>
}

impl QueryResult {
    fn new() -> Self {
        Self {
            nodes: Vec::new(),
            relations: Vec::new(),
            paths: Vec::new(),
            variables: Vec::new()
        }
    }
}

#[cfg(feature = "neo4rs")]
mod neo4rs {
    use super::*;
    use ::neo4rs;
    use neo4rs::{BoltType, Graph, Error};

    fn convert_bolt_value(value: BoltType) -> Result<PropertyValue, neo4rs::Error> {
        match value {
            BoltType::String(s) => Ok(PropertyValue::String(s.value)),
            BoltType::Integer(i) => Ok(PropertyValue::Integer(i.value)),
            BoltType::Float(f) => Ok(PropertyValue::Float(f.value)),
            BoltType::Boolean(b) => Ok(PropertyValue::Boolean(b.value)),
            BoltType::Null(_) => Ok(PropertyValue::Null),
            BoltType::List(l) => {
                // Try to determine the type of list by examining first element
                if l.value.is_empty() {
                    // Empty list - default to string array
                    Ok(PropertyValue::StringArray(Vec::new()))
                } else {
                    match &l.value[0] {
                        BoltType::String(_) => {
                            let strings: Result<Vec<String>, _> = l
                                .value
                                .into_iter()
                                .map(|v| match v {
                                    BoltType::String(s) => Ok(s.value),
                                    _ => Err(neo4rs::Error::UnexpectedMessage(
                                        "Mixed types in list".to_string(),
                                    )),
                                })
                                .collect();
                            Ok(PropertyValue::StringArray(strings?))
                        }
                        BoltType::Integer(_) => {
                            let integers: Result<Vec<i64>, _> = l
                                .value
                                .into_iter()
                                .map(|v| match v {
                                    BoltType::Integer(i) => Ok(i.value),
                                    _ => Err(neo4rs::Error::UnexpectedMessage(
                                        "Mixed types in list".to_string(),
                                    )),
                                })
                                .collect();
                            Ok(PropertyValue::IntegerArray(integers?))
                        }
                        BoltType::Float(_) => {
                            let floats: Result<Vec<f64>, _> = l
                                .value
                                .into_iter()
                                .map(|v| match v {
                                    BoltType::Float(f) => Ok(f.value),
                                    _ => Err(neo4rs::Error::UnexpectedMessage(
                                        "Mixed types in list".to_string(),
                                    )),
                                })
                                .collect();
                            Ok(PropertyValue::FloatArray(floats?))
                        }
                        BoltType::Boolean(_) => {
                            let booleans: Result<Vec<bool>, _> = l
                                .value
                                .into_iter()
                                .map(|v| match v {
                                    BoltType::Boolean(b) => Ok(b.value),
                                    _ => Err(neo4rs::Error::UnexpectedMessage(
                                        "Mixed types in list".to_string(),
                                    )),
                                })
                                .collect();
                            Ok(PropertyValue::BooleanArray(booleans?))
                        }
                        _ => Err(neo4rs::Error::UnexpectedMessage(
                            "Unsupported list element type".to_string(),
                        )),
                    }
                }
            }
            _ => Err(neo4rs::Error::UnexpectedMessage(format!(
                "Unsupported BoltType for PropertyValue: {:?}",
                value
            ))),
        }
    }

    impl Query {
        pub async fn execute(&self, db: &Graph) -> Result<QueryResult, Error> {
            let query = self.as_cypher();
            let mut query = neo4rs::query(&query);
            for (name, value) in &self.parameters {
                match value {
                    PropertyValue::String(s) => {
                        query = query.param(name, s.clone());
                    }
                    PropertyValue::Integer(i) => {
                        query = query.param(name, *i);
                    }
                    PropertyValue::Float(f) => {
                        query = query.param(name, *f);
                    }
                    PropertyValue::Boolean(b) => {
                        query = query.param(name, *b);
                    }
                    PropertyValue::StringArray(arr) => {
                        query = query.param(name, arr.clone());
                    }
                    PropertyValue::IntegerArray(arr) => {
                        query = query.param(name, arr.clone());
                    }
                    PropertyValue::FloatArray(arr) => {
                        query = query.param(name, arr.clone());
                    }
                    PropertyValue::BooleanArray(arr) => {
                        query = query.param(name, arr.clone());
                    }
                    PropertyValue::Null => {}
                }
            }

            let mut results = db.execute(query).await?;
            while let Some(row) = results.next().await? {
                // TODO extract what is expected
            }

            todo!()
        }
    }
}