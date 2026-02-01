use std::collections::HashMap;

mod macros;
#[cfg(feature = "cypher")]
mod cypher;
#[cfg(test)]
mod tests;

// ============================================================================
// Runtime Graph Types
// ============================================================================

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

// ============================================================================
// Property Values & Parameters
// ============================================================================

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
}

/// Can be a literal or a parameter reference
#[derive(Debug, Clone, PartialEq)]
pub enum PropertyValueOrParam {
    Literal(PropertyValue),
    Parameter(String),
}

impl From<&str> for PropertyValueOrParam {
    fn from(v: &str) -> Self {
        Self::Literal(PropertyValue::String(v.to_string()))
    }
}

impl From<String> for PropertyValueOrParam {
    fn from(v: String) -> Self {
        Self::Literal(PropertyValue::String(v))
    }
}

impl From<i64> for PropertyValueOrParam {
    fn from(v: i64) -> Self {
        Self::Literal(PropertyValue::Integer(v))
    }
}

impl From<f64> for PropertyValueOrParam {
    fn from(v: f64) -> Self {
        Self::Literal(PropertyValue::Float(v))
    }
}

impl From<bool> for PropertyValueOrParam {
    fn from(v: bool) -> Self {
        Self::Literal(PropertyValue::Boolean(v))
    }
}

impl From<PropertyValue> for PropertyValueOrParam {
    fn from(v: PropertyValue) -> Self {
        Self::Literal(v)
    }
}

// ============================================================================
// MATCH PATTERNS
// ============================================================================

#[derive(Debug, Clone)]
pub struct NodePattern {
    pub variable: Option<String>,
    pub label: Option<String>,
    pub properties: HashMap<String, PropertyValueOrParam>,
}

#[derive(Debug, Clone)]
pub struct RelationPattern {
    pub variable: Option<String>,
    pub label: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub direction: Direction,
    pub properties: HashMap<String, PropertyValueOrParam>,
    pub length: Option<RelationLength>,
}

#[derive(Debug, Clone)]
pub struct PathPattern {
    pub variable: Option<String>,
    pub segments: Vec<PathSegmentPattern>,
}

#[derive(Debug, Clone)]
pub struct PathSegmentPattern {
    pub from: NodePattern,
    pub relation: RelationPattern,
    pub to: NodePattern,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Outgoing,
    Incoming,
    Either,
}

#[derive(Debug, Clone)]
pub struct RelationLength {
    pub min: Option<usize>,
    pub max: Option<usize>,
}

impl RelationLength {
    pub fn any() -> Self {
        Self { min: None, max: None }
    }
}

// ============================================================================
// WHERE CLAUSE
// ============================================================================

#[derive(Debug, Clone)]
pub struct WhereClause {
    pub expression: Expression,
}

// ============================================================================
// QUERY STRUCTURE
// ============================================================================

#[derive(Debug, Clone)]
pub struct Query {
    pub clauses: Vec<QueryClause>,
    pub parameters: HashMap<String, PropertyValue>,
}

#[derive(Debug, Clone)]
pub enum QueryClause {
    Match(MatchBlock),
    OptionalMatch(MatchBlock),
    With(WithClause),
    Set(SetClause),
    Return(ReturnClause),
}

// ============================================================================
// MATCH BLOCK
// ============================================================================

#[derive(Debug, Clone)]
pub struct MatchBlock {
    pub patterns: Vec<MatchPattern>,
    pub where_clause: Option<WhereClause>,
}

impl MatchBlock {
    pub fn new(patterns: Vec<MatchPattern>) -> Self {
        Self { patterns, where_clause: None }
    }

    /// Attach a WHERE clause
    pub fn where_clause(mut self, expr: Expression) -> Self {
        self.where_clause = Some(WhereClause { expression: expr });
        self
    }
}

#[derive(Debug, Clone)]
pub enum MatchPattern {
    Node(NodePattern),
    Relation(RelationPattern),
    Path(PathPattern),
}

// ============================================================================
// EXPRESSIONS
// ============================================================================

#[derive(Debug, Clone)]
pub enum Expression {
    Variable(String),
    Property { variable: String, property: String },
    Literal(PropertyValueOrParam),
    Parameter(String),

    Add(Box<Expression>, Box<Expression>),
    Sub(Box<Expression>, Box<Expression>),
    Mul(Box<Expression>, Box<Expression>),
    Div(Box<Expression>, Box<Expression>),

    Eq(Box<Expression>, Box<Expression>),
    Neq(Box<Expression>, Box<Expression>),
    Lt(Box<Expression>, Box<Expression>),
    Lte(Box<Expression>, Box<Expression>),
    Gt(Box<Expression>, Box<Expression>),
    Gte(Box<Expression>, Box<Expression>),

    And(Box<Expression>, Box<Expression>),
    Or(Box<Expression>, Box<Expression>),
    Not(Box<Expression>),

    Nodes(Box<Expression>),
    Length(Box<Expression>),

    All { variable: String, collection: Box<Expression>, predicate: Box<Expression> },
    Any { variable: String, collection: Box<Expression>, predicate: Box<Expression> },
    Single { variable: String, collection: Box<Expression>, predicate: Box<Expression> },
    None { variable: String, collection: Box<Expression>, predicate: Box<Expression> },

    Count(Box<Expression>),
    Collect(Box<Expression>),

    Function { name: String, args: Vec<Expression> },
}

// ============================================================================
// WITH / SET / RETURN
// ============================================================================

#[derive(Debug, Clone)]
pub struct WithClause {
    pub items: Vec<WithItem>,
    pub where_clause: Option<WhereClause>,
    pub distinct: bool,
}

#[derive(Debug, Clone)]
pub struct WithItem {
    pub expression: Expression,
    pub alias: String,
}

#[derive(Debug, Clone)]
pub struct SetClause {
    pub operations: Vec<SetOperation>,
}

#[derive(Debug, Clone)]
pub enum SetOperation {
    Property { variable: String, property: String, value: Expression },
    Label { variable: String, label: String },
}

#[derive(Debug, Clone)]
pub struct ReturnClause {
    pub items: Vec<ReturnItem>,
    pub distinct: bool,
    pub order_by: Vec<OrderBy>,
}

#[derive(Debug, Clone)]
pub struct ReturnItem {
    pub expression: Expression,
    pub alias: Option<String>,
}

#[derive(Debug, Clone)]
pub struct OrderBy {
    pub expression: Expression,
    pub ascending: bool,
}

// ============================================================================
// QUERY BUILDER
// ============================================================================

impl Query {
    pub fn new() -> Self {
        Self { clauses: Vec::new(), parameters: HashMap::new() }
    }

    pub fn r#match(mut self, block: MatchBlock) -> Self {
        self.clauses.push(QueryClause::Match(block));
        self
    }

    pub fn optional_match(mut self, block: MatchBlock) -> Self {
        self.clauses.push(QueryClause::OptionalMatch(block));
        self
    }

    pub fn with(mut self, clause: WithClause) -> Self {
        self.clauses.push(QueryClause::With(clause));
        self
    }

    pub fn set(mut self, clause: SetClause) -> Self {
        self.clauses.push(QueryClause::Set(clause));
        self
    }

    pub fn r#return(mut self, clause: ReturnClause) -> Self {
        self.clauses.push(QueryClause::Return(clause));
        self
    }

    /// Add a parameter to the query
    pub fn param(mut self, name: &str, value: PropertyValue) -> Self {
        self.parameters.insert(name.to_string(), value);
        self
    }

    #[cfg(feature = "cypher")]
    pub fn to_cypher_query(&self) -> String {
        crate::cypher::to_cypher(self)
    }
}
