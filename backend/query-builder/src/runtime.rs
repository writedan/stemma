use crate::pattern::PropertyValueOrParam;
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct Node {
    pub id: NodeId,
    pub label: String,
    pub properties: HashMap<String, PropertyValueOrParam>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeId(pub String);

#[derive(Debug, Clone)]
pub struct Relation {
    pub id: RelationId,
    pub label: String,
    pub from: NodeId,
    pub to: NodeId,
    pub properties: HashMap<String, PropertyValueOrParam>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RelationId(pub String);

#[derive(Debug, Clone)]
pub struct Path {
    pub segments: Vec<PathSegment>,
}

#[derive(Debug, Clone)]
pub struct PathSegment {
    pub from: Node,
    pub relation: Relation,
    pub to: Node,
}
