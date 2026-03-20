/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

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
    pub nodes: Vec<Node>,
    pub relations: Vec<Relation>,
    pub paths: Vec<Path>,
    pub variables: Vec<Variable>
}