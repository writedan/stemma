/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

use crate::pattern::PropertyValue;
use std::collections::HashMap;

pub type NodeId = i64;
pub type RelationId = i64;

/// A node in the graph.
#[derive(Debug, Clone)]
pub struct Node {
    pub id: NodeId,
    pub label: String,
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
pub struct Row {
    pub columns: HashMap<String, RowValue>,
}

#[derive(Debug, Clone)]
pub enum RowValue {
    Node(Node),
    Relation(Relation),
    Path(Path),
    Scalar(PropertyValue),
}

#[derive(Debug, Clone)]
pub struct QueryResult {
    pub rows: Vec<Row>,
}

impl QueryResult {
    /// Get all nodes across all rows that were returned under a given column name
    pub fn nodes_for(self, col: &str) -> Vec<Node> {
        self.rows
            .into_iter()
            .filter_map(|mut row| match row.columns.remove(col) {
                Some(RowValue::Node(n)) => Some(n),
                _ => None,
            })
            .collect()
    }

    /// Get all relations across all rows under a given column name
    pub fn relations_for(self, col: &str) -> Vec<Relation> {
        self.rows
            .into_iter()
            .filter_map(|mut row| match row.columns.remove(col) {
                Some(RowValue::Relation(r)) => Some(r),
                _ => None,
            })
            .collect()
    }

    /// Get paired (relation, node) tuples — the core primitive for traversal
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