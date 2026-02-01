use std::collections::HashMap;

mod macros;
#[cfg(test)]
mod tests;

// ============================================================================
// Runtime Graph Types (ALL FIELDS REQUIRED)
// ============================================================================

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
    pub from: NodeId,
    pub to: NodeId,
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
    pub from: Node,
    pub relation: Relation,
    pub to: Node,
}

// ============================================================================
// Property Values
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

impl From<&str> for PropertyValue {
    fn from(v: &str) -> Self {
        Self::String(v.to_string())
    }
}

impl From<String> for PropertyValue {
    fn from(v: String) -> Self {
        Self::String(v)
    }
}

impl From<i64> for PropertyValue {
    fn from(v: i64) -> Self {
        Self::Integer(v)
    }
}

impl From<f64> for PropertyValue {
    fn from(v: f64) -> Self {
        Self::Float(v)
    }
}

impl From<bool> for PropertyValue {
    fn from(v: bool) -> Self {
        Self::Boolean(v)
    }
}

// ============================================================================
// MATCH-TIME PATTERNS (NOTHING REQUIRED)
// ============================================================================

#[derive(Debug, Clone)]
pub struct NodePattern {
    pub variable: Option<String>,
    pub label: Option<String>,
    pub properties: HashMap<String, PropertyValue>,
}

#[derive(Debug, Clone)]
pub struct RelationPattern {
    pub variable: Option<String>,
    pub label: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub direction: Direction,
    pub properties: HashMap<String, PropertyValue>,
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
// Query Structure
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

#[derive(Debug, Clone)]
pub struct MatchBlock {
    pub patterns: Vec<MatchPattern>,
    pub where_clause: Option<WhereClause>,
}

#[derive(Debug, Clone)]
pub enum MatchPattern {
    Node(NodePattern),
    Relation(RelationPattern),
    Path(PathPattern),
}

// ============================================================================
// EXPRESSIONS (FULL CYPHER CORE)
// ============================================================================

#[derive(Debug, Clone)]
pub enum Expression {
    // Values
    Variable(String),
    Property {
        variable: String,
        property: String,
    },
    Literal(PropertyValue),
    Parameter(String),

    // Arithmetic
    Add(Box<Expression>, Box<Expression>),
    Sub(Box<Expression>, Box<Expression>),
    Mul(Box<Expression>, Box<Expression>),
    Div(Box<Expression>, Box<Expression>),

    // Comparison
    Eq(Box<Expression>, Box<Expression>),
    Neq(Box<Expression>, Box<Expression>),
    Lt(Box<Expression>, Box<Expression>),
    Lte(Box<Expression>, Box<Expression>),
    Gt(Box<Expression>, Box<Expression>),
    Gte(Box<Expression>, Box<Expression>),

    // Boolean
    And(Box<Expression>, Box<Expression>),
    Or(Box<Expression>, Box<Expression>),
    Not(Box<Expression>),

    // Collections
    Nodes(Box<Expression>),          // nodes(p)
    Length(Box<Expression>),         // length(p)

    // Quantified predicates
    All {
        variable: String,
        collection: Box<Expression>,
        predicate: Box<Expression>,
    },
    Any {
        variable: String,
        collection: Box<Expression>,
        predicate: Box<Expression>,
    },
    Single {
        variable: String,
        collection: Box<Expression>,
        predicate: Box<Expression>,
    },
    None {
        variable: String,
        collection: Box<Expression>,
        predicate: Box<Expression>,
    },

    // Aggregates
    Count(Box<Expression>),
    Collect(Box<Expression>),

    // Function call (escape hatch)
    Function {
        name: String,
        args: Vec<Expression>,
    },
}

// ============================================================================
// WHERE / WITH / SET / RETURN
// ============================================================================

#[derive(Debug, Clone)]
pub struct WhereClause {
    pub expression: Expression,
}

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
    Property {
        variable: String,
        property: String,
        value: Expression,
    },
    Label {
        variable: String,
        label: String,
    },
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
        Self {
            clauses: Vec::new(),
            parameters: HashMap::new(),
        }
    }

    pub fn r#match(mut self, patterns: Vec<MatchPattern>) -> Self {
        self.clauses.push(QueryClause::Match(MatchBlock {
            patterns,
            where_clause: None,
        }));
        self
    }

    pub fn where_clause(mut self, expr: Expression) -> Self {
        match self.clauses.last_mut() {
            Some(QueryClause::Match(b)) | Some(QueryClause::OptionalMatch(b)) => {
                b.where_clause = Some(WhereClause { expression: expr });
            }
            _ => panic!("WHERE must follow MATCH"),
        }
        self
    }

    pub fn r#return(mut self, clause: ReturnClause) -> Self {
        self.clauses.push(QueryClause::Return(clause));
        self
    }
}