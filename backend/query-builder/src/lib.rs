use std::collections::HashMap;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone)]
pub struct Node {
    pub id: NodeId,
    pub label: String,
    pub properties: HashMap<String, PropertyValue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeId(pub String);

#[derive(Debug, Clone)]
pub struct Relation {
    pub id: RelationId,
    pub label: String,
    pub from_node: NodeId,
    pub to_node: NodeId,
    pub properties: HashMap<String, PropertyValue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RelationId(pub String);

#[derive(Debug, Clone)]
pub struct Path {
    pub segments: Vec<PathSegment>,
}

#[derive(Debug, Clone)]
pub struct PathSegment {
    pub from_node: Node,
    pub relation: Relation,
    pub to_node: Node,
}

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
}

impl From<String> for PropertyValue {
    fn from(s: String) -> Self {
        PropertyValue::String(s)
    }
}

impl From<&str> for PropertyValue {
    fn from(s: &str) -> Self {
        PropertyValue::String(s.to_string())
    }
}

impl From<i64> for PropertyValue {
    fn from(i: i64) -> Self {
        PropertyValue::Integer(i)
    }
}

impl From<i32> for PropertyValue {
    fn from(i: i32) -> Self {
        PropertyValue::Integer(i as i64)
    }
}

impl From<f64> for PropertyValue {
    fn from(f: f64) -> Self {
        PropertyValue::Float(f)
    }
}

impl From<bool> for PropertyValue {
    fn from(b: bool) -> Self {
        PropertyValue::Boolean(b)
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

#[derive(Debug, Clone)]
pub struct Query {
    pub(crate) matches: Vec<MatchClause>,
    pub(crate) where_clauses: Vec<WhereClause>,
    pub(crate) return_clause: Option<ReturnClause>,
    pub(crate) order_by: Vec<OrderByClause>,
    pub(crate) limit: Option<usize>,
    pub(crate) skip: Option<usize>,
}

#[derive(Debug, Clone)]
pub enum MatchClause {
    Node {
        variable: String,
        label: Option<String>,
        properties: HashMap<String, PropertyValue>,
    },
    Relation {
        variable: String,
        label: Option<String>,
        properties: HashMap<String, PropertyValue>,
        from: String,
        to: String,
        direction: Direction,
    },
    Path {
        variable: String,
        pattern: PathPattern,
    },
}

#[derive(Debug, Clone)]
pub struct PathPattern {
    pub segments: Vec<PathSegmentPattern>,
}

#[derive(Debug, Clone)]
pub struct PathSegmentPattern {
    pub from_node: NodeConstraint,
    pub relation: RelationConstraint,
    pub to_node: NodeConstraint,
}

#[derive(Debug, Clone)]
pub struct NodeConstraint {
    pub variable: String,
    pub label: Option<String>,
    pub properties: HashMap<String, PropertyValue>,
}

#[derive(Debug, Clone)]
pub struct RelationConstraint {
    pub variable: String,
    pub label: Option<String>,
    pub properties: HashMap<String, PropertyValue>,
    pub direction: Direction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Outgoing,
    Incoming,
    Either,
}

#[derive(Debug, Clone)]
pub enum WhereClause {
    PropertyEquals {
        variable: String,
        property: String,
        value: PropertyValue,
    },
    PropertyNotEquals {
        variable: String,
        property: String,
        value: PropertyValue,
    },
    PropertyGreaterThan {
        variable: String,
        property: String,
        value: PropertyValue,
    },
    PropertyLessThan {
        variable: String,
        property: String,
        value: PropertyValue,
    },
    PropertyGreaterThanOrEqual {
        variable: String,
        property: String,
        value: PropertyValue,
    },
    PropertyLessThanOrEqual {
        variable: String,
        property: String,
        value: PropertyValue,
    },
    PropertyIn {
        variable: String,
        property: String,
        values: Vec<PropertyValue>,
    },
    PropertyExists {
        variable: String,
        property: String,
    },
    And(Box<WhereClause>, Box<WhereClause>),
    Or(Box<WhereClause>, Box<WhereClause>),
    Not(Box<WhereClause>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReturnClause {
    pub items: Vec<ReturnItem>,
    pub distinct: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ReturnItem {
    Variable(String),
    Property {
        variable: String,
        property: String,
    },
    Count {
        variable: String,
    },
    Avg {
        variable: String,
        property: String,
    },
    Sum {
        variable: String,
        property: String,
    },
    Min {
        variable: String,
        property: String,
    },
    Max {
        variable: String,
        property: String,
    },
    Collect {
        variable: String,
    },
}

#[derive(Debug, Clone)]
pub struct OrderByClause {
    pub variable: String,
    pub property: Option<String>,
    pub direction: OrderDirection,
}

#[derive(Debug, Clone, Copy)]
pub enum OrderDirection {
    Ascending,
    Descending,
}

#[derive(Debug, Clone)]
pub struct NodeMatch {
    pub variable: String,
    pub label: Option<String>,
    pub properties: HashMap<String, PropertyValue>,
}

impl NodeMatch {
    pub fn new(variable: impl Into<String>) -> Self {
        Self {
            variable: variable.into(),
            label: None,
            properties: HashMap::new(),
        }
    }

    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn with_property(mut self, key: impl Into<String>, value: PropertyValue) -> Self {
        self.properties.insert(key.into(), value);
        self
    }
}

#[derive(Debug, Clone)]
pub struct RelationMatch {
    pub variable: String,
    pub from: String,
    pub to: String,
    pub label: Option<String>,
    pub direction: Direction,
    pub properties: HashMap<String, PropertyValue>,
}

impl RelationMatch {
    pub fn new(
        variable: impl Into<String>,
        from: impl Into<String>,
        to: impl Into<String>,
    ) -> Self {
        Self {
            variable: variable.into(),
            from: from.into(),
            to: to.into(),
            label: None,
            direction: Direction::Either,
            properties: HashMap::new(),
        }
    }

    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn with_direction(mut self, direction: Direction) -> Self {
        self.direction = direction;
        self
    }

    pub fn outgoing(mut self) -> Self {
        self.direction = Direction::Outgoing;
        self
    }

    pub fn incoming(mut self) -> Self {
        self.direction = Direction::Incoming;
        self
    }

    pub fn with_property(mut self, key: impl Into<String>, value: PropertyValue) -> Self {
        self.properties.insert(key.into(), value);
        self
    }
}

impl Query {
    pub fn new() -> Self {
        Query {
            matches: Vec::new(),
            where_clauses: Vec::new(),
            return_clause: None,
            order_by: Vec::new(),
            limit: None,
            skip: None,
        }
    }

    pub fn match_node(mut self, node: NodeMatch) -> Self {
        self.matches.push(MatchClause::Node {
            variable: node.variable,
            label: node.label,
            properties: node.properties,
        });
        self
    }

    pub fn match_relation(mut self, relation: RelationMatch) -> Self {
        self.matches.push(MatchClause::Relation {
            variable: relation.variable,
            label: relation.label,
            properties: relation.properties,
            from: relation.from,
            to: relation.to,
            direction: relation.direction,
        });
        self
    }

    pub fn where_clause(mut self, clause: WhereClause) -> Self {
        self.where_clauses.push(clause);
        self
    }

    pub fn return_vars(mut self, variables: &[impl AsRef<str>]) -> Self {
        self.return_clause = Some(ReturnClause {
            items: variables
                .iter()
                .map(|v| ReturnItem::Variable(v.as_ref().to_string()))
                .collect(),
            distinct: false,
        });
        self
    }

    pub fn return_items(mut self, items: Vec<ReturnItem>) -> Self {
        self.return_clause = Some(ReturnClause {
            items,
            distinct: false,
        });
        self
    }

    pub fn return_distinct(mut self, items: Vec<ReturnItem>) -> Self {
        self.return_clause = Some(ReturnClause {
            items,
            distinct: true,
        });
        self
    }

    pub fn order_by(
        mut self,
        variable: impl Into<String>,
        property: Option<impl Into<String>>,
        direction: OrderDirection,
    ) -> Self {
        self.order_by.push(OrderByClause {
            variable: variable.into(),
            property: property.map(|p| p.into()),
            direction,
        });
        self
    }

    pub fn limit(mut self, limit: usize) -> Self {
        self.limit = Some(limit);
        self
    }

    pub fn skip(mut self, skip: usize) -> Self {
        self.skip = Some(skip);
        self
    }
}

impl Default for Query {
    fn default() -> Self {
        Self::new()
    }
}

pub struct Where;

impl Where {
    pub fn property_equals(
        variable: impl Into<String>,
        property: impl Into<String>,
        value: PropertyValue,
    ) -> WhereClause {
        WhereClause::PropertyEquals {
            variable: variable.into(),
            property: property.into(),
            value,
        }
    }

    pub fn property_not_equals(
        variable: impl Into<String>,
        property: impl Into<String>,
        value: PropertyValue,
    ) -> WhereClause {
        WhereClause::PropertyNotEquals {
            variable: variable.into(),
            property: property.into(),
            value,
        }
    }

    pub fn property_gt(
        variable: impl Into<String>,
        property: impl Into<String>,
        value: PropertyValue,
    ) -> WhereClause {
        WhereClause::PropertyGreaterThan {
            variable: variable.into(),
            property: property.into(),
            value,
        }
    }

    pub fn property_lt(
        variable: impl Into<String>,
        property: impl Into<String>,
        value: PropertyValue,
    ) -> WhereClause {
        WhereClause::PropertyLessThan {
            variable: variable.into(),
            property: property.into(),
            value,
        }
    }

    pub fn property_gte(
        variable: impl Into<String>,
        property: impl Into<String>,
        value: PropertyValue,
    ) -> WhereClause {
        WhereClause::PropertyGreaterThanOrEqual {
            variable: variable.into(),
            property: property.into(),
            value,
        }
    }

    pub fn property_lte(
        variable: impl Into<String>,
        property: impl Into<String>,
        value: PropertyValue,
    ) -> WhereClause {
        WhereClause::PropertyLessThanOrEqual {
            variable: variable.into(),
            property: property.into(),
            value,
        }
    }

    pub fn property_in(
        variable: impl Into<String>,
        property: impl Into<String>,
        values: Vec<PropertyValue>,
    ) -> WhereClause {
        WhereClause::PropertyIn {
            variable: variable.into(),
            property: property.into(),
            values,
        }
    }

    pub fn property_exists(variable: impl Into<String>, property: impl Into<String>) -> WhereClause {
        WhereClause::PropertyExists {
            variable: variable.into(),
            property: property.into(),
        }
    }

    pub fn and(left: WhereClause, right: WhereClause) -> WhereClause {
        WhereClause::And(Box::new(left), Box::new(right))
    }

    pub fn or(left: WhereClause, right: WhereClause) -> WhereClause {
        WhereClause::Or(Box::new(left), Box::new(right))
    }

    pub fn not(clause: WhereClause) -> WhereClause {
        WhereClause::Not(Box::new(clause))
    }
}

/// Create a [`NodeMatch`] with optional label and properties
/// 
/// # Examples
/// ```
/// use query_builder::{NodeMatch, PropertyValue, node, prop};
/// 
/// let n1 = node!("u");
/// let n2 = node!("u", "User");
/// let n3 = node!("u", "User", { "age" => prop!(25) });
/// let n4 = node!("u", { "age" => prop!(25) });
/// ```
#[macro_export]
macro_rules! node {
    // variable, label, properties
    ($var:expr, $label:literal, { $($key:expr => $value:expr),* $(,)? }) => {
        {
            let mut node = NodeMatch::new($var).with_label($label);
            $(
                node = node.with_property($key, $value);
            )*
            node
        }
    };

    // variable and properties, no label
    ($var:expr, { $($key:expr => $value:expr),* $(,)? }) => {
        {
            let mut node = NodeMatch::new($var);
            $(
                node = node.with_property($key, $value);
            )*
            node
        }
    };

    // variable and label, no properties
    ($var:expr, $label:literal) => {
        NodeMatch::new($var).with_label($label)
    };

    // variable, no properties or label
    ($var:expr) => {
        NodeMatch::new($var)
    };
}

/// Create a [`RelationMatch`] with direction arrows
/// 
/// # Examples
/// ```
/// use query_builder::{RelationMatch, Direction, relation};
/// 
/// let r1 = relation!(r: a => b);
/// let r2 = relation!(r: a <= b);
/// let r3 = relation!(r: a <=> b);
/// let r4 = relation!(follows: u1 => u2, "FOLLOWS");
/// ```
#[macro_export]
macro_rules! relation {
    // Outgoing - base
    ($var:tt : $from:tt => $to:tt) => {
        RelationMatch::new(stringify!($var), stringify!($from), stringify!($to)).outgoing()
    };
    
    // Incoming - base
    ($var:tt : $from:tt <= $to:tt) => {
        RelationMatch::new(stringify!($var), stringify!($from), stringify!($to)).incoming()
    };
    
    // Either - base
    ($var:tt : $from:tt <=> $to:tt) => {
        RelationMatch::new(stringify!($var), stringify!($from), stringify!($to))
    };
    
    // Outgoing with label
    ($var:tt : $from:tt => $to:tt, $label:expr) => {
        RelationMatch::new(stringify!($var), stringify!($from), stringify!($to))
            .with_label($label)
            .outgoing()
    };
    
    // Incoming with label
    ($var:tt : $from:tt <= $to:tt, $label:expr) => {
        RelationMatch::new(stringify!($var), stringify!($from), stringify!($to))
            .with_label($label)
            .incoming()
    };
    
    // Either with label
    ($var:tt : $from:tt <=> $to:tt, $label:expr) => {
        RelationMatch::new(stringify!($var), stringify!($from), stringify!($to))
            .with_label($label)
    };
    
    // Outgoing with label and properties
    ($var:tt : $from:tt => $to:tt, $label:expr, { $($key:expr => $value:expr),* $(,)? }) => {
        {
            let mut rel = RelationMatch::new(stringify!($var), stringify!($from), stringify!($to))
                .with_label($label)
                .outgoing();
            $(
                rel = rel.with_property($key, $value);
            )*
            rel
        }
    };
    
    // Incoming with label and properties
    ($var:tt : $from:tt <= $to:tt, $label:expr, { $($key:expr => $value:expr),* $(,)? }) => {
        {
            let mut rel = RelationMatch::new(stringify!($var), stringify!($from), stringify!($to))
                .with_label($label)
                .incoming();
            $(
                rel = rel.with_property($key, $value);
            )*
            rel
        }
    };
    
    // Either with label and properties
    ($var:tt : $from:tt <=> $to:tt, $label:expr, { $($key:expr => $value:expr),* $(,)? }) => {
        {
            let mut rel = RelationMatch::new(stringify!($var), stringify!($from), stringify!($to))
                .with_label($label);
            $(
                rel = rel.with_property($key, $value);
            )*
            rel
        }
    };
}

/// Convert a value to [`PropertyValue`]
/// 
/// # Examples
/// ```
/// use query_builder::{PropertyValue, prop};
/// 
/// let s = prop!("hello");
/// let i = prop!(42);
/// let f = prop!(3.14);
/// let b = prop!(true);
/// ```
#[macro_export]
macro_rules! prop {
    ($val:expr) => {
        PropertyValue::from($val)
    };
}

/// Create where clauses with natural syntax
/// 
/// # Examples
/// ```
/// use query_builder::{Where, WhereClause, PropertyValue, where_clause, prop};
/// 
/// let w1 = where_clause!(u.age > 18);
/// let w2 = where_clause!(u.name == "Alice");
/// let w3 = where_clause!(u.country in ["USA", "Canada"]);
/// let w4 = where_clause!(exists u.email);
/// let w5 = where_clause!((where_clause!(u.age > 18)) && (where_clause!(u.active == true)));
/// ```
#[macro_export]
macro_rules! where_clause {
    // Property equals
    ($var:tt . $prop:tt == $value:expr) => {
        Where::property_equals(stringify!($var), stringify!($prop), prop!($value))
    };
    
    // Property not equals
    ($var:tt . $prop:tt != $value:expr) => {
        Where::property_not_equals(stringify!($var), stringify!($prop), prop!($value))
    };
    
    // Greater than
    ($var:tt . $prop:tt > $value:expr) => {
        Where::property_gt(stringify!($var), stringify!($prop), prop!($value))
    };
    
    // Less than
    ($var:tt . $prop:tt < $value:expr) => {
        Where::property_lt(stringify!($var), stringify!($prop), prop!($value))
    };
    
    // Greater than or equal
    ($var:tt . $prop:tt >= $value:expr) => {
        Where::property_gte(stringify!($var), stringify!($prop), prop!($value))
    };
    
    // Less than or equal
    ($var:tt . $prop:tt <= $value:expr) => {
        Where::property_lte(stringify!($var), stringify!($prop), prop!($value))
    };
    
    // Property exists
    (exists $var:tt . $prop:tt) => {
        Where::property_exists(stringify!($var), stringify!($prop))
    };
    
    // Property in list
    ($var:tt . $prop:tt in [$($value:expr),* $(,)?]) => {
        Where::property_in(stringify!($var), stringify!($prop), vec![$(prop!($value)),*])
    };
    
    // Logical AND
    (($left:expr) && ($right:expr)) => {
        Where::and($left, $right)
    };
    
    // Logical OR
    (($left:expr) || ($right:expr)) => {
        Where::or($left, $right)
    };
    
    // Logical NOT
    (!($clause:expr)) => {
        Where::not($clause)
    };
}