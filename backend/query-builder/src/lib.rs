use std::collections::HashMap;

#[cfg(test)]
mod tests;

// ============================================================================
// Core Graph Types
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
    Null,
}

// ============================================================================
// From Implementations for PropertyValue
// ============================================================================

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

// ============================================================================
// Query Structure - Pipeline of clauses
// ============================================================================

#[derive(Debug, Clone)]
pub struct Query {
    pub(crate) clauses: Vec<QueryClause>,
    pub(crate) parameters: HashMap<String, PropertyValue>,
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
    Node {
        variable: String,
        label: Option<String>,
        properties: HashMap<String, PropertyValue>,
    },
    Relation {
        variable: String,
        label: Option<Vec<String>>,
        properties: HashMap<String, PropertyValue>,
        from: String,
        to: String,
        direction: Direction,
        length: Option<RelationLength>,
    },
    Path {
        variable: String,
        pattern: PathPattern,
    },
}

#[derive(Debug, Clone)]
pub struct RelationLength {
    pub min: Option<usize>,
    pub max: Option<usize>,
}

impl RelationLength {
    pub fn fixed(n: usize) -> Self {
        Self {
            min: Some(n),
            max: Some(n),
        }
    }

    pub fn range(min: usize, max: usize) -> Self {
        Self {
            min: Some(min),
            max: Some(max),
        }
    }

    pub fn min(n: usize) -> Self {
        Self {
            min: Some(n),
            max: None,
        }
    }

    pub fn max(n: usize) -> Self {
        Self {
            min: None,
            max: Some(n),
        }
    }

    pub fn any() -> Self {
        Self {
            min: None,
            max: None,
        }
    }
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

// ============================================================================
// Expression System
// ============================================================================

#[derive(Debug, Clone)]
pub enum Expression {
    // Literals and references
    Variable(String),
    Property {
        variable: String,
        property: String,
    },
    Literal(PropertyValue),
    Parameter(String),

    // Comparison operators
    Equals(Box<Expression>, Box<Expression>),
    NotEquals(Box<Expression>, Box<Expression>),
    GreaterThan(Box<Expression>, Box<Expression>),
    LessThan(Box<Expression>, Box<Expression>),
    GreaterThanOrEqual(Box<Expression>, Box<Expression>),
    LessThanOrEqual(Box<Expression>, Box<Expression>),
    In(Box<Expression>, Vec<Expression>),

    // Logical operators
    And(Box<Expression>, Box<Expression>),
    Or(Box<Expression>, Box<Expression>),
    Not(Box<Expression>),

    // Functions
    Function {
        name: String,
        args: Vec<Expression>,
    },

    // Special constructs
    Case {
        conditions: Vec<(Expression, Expression)>,
        default: Option<Box<Expression>>,
    },
    Reduce {
        accumulator: String,
        initial: Box<Expression>,
        variable: String,
        collection: Box<Expression>,
        expression: Box<Expression>,
    },

    // Aggregations
    Count(Box<Expression>),
    Sum(Box<Expression>),
    Avg(Box<Expression>),
    Min(Box<Expression>),
    Max(Box<Expression>),
    Collect(Box<Expression>),

    // Arithmetic
    Add(Box<Expression>, Box<Expression>),
    Subtract(Box<Expression>, Box<Expression>),
    Multiply(Box<Expression>, Box<Expression>),
    Divide(Box<Expression>, Box<Expression>),
    Modulo(Box<Expression>, Box<Expression>),

    // Map/Object construction
    Map(Vec<(String, Expression)>),
}

// ============================================================================
// WHERE Clause
// ============================================================================

#[derive(Debug, Clone)]
pub struct WhereClause {
    pub expression: Expression,
}

// ============================================================================
// WITH Clause
// ============================================================================

#[derive(Debug, Clone)]
pub struct WithClause {
    pub items: Vec<WithItem>,
    pub where_clause: Option<WhereClause>,
    pub order_by: Vec<OrderByClause>,
    pub skip: Option<usize>,
    pub limit: Option<usize>,
    pub distinct: bool,
}

#[derive(Debug, Clone)]
pub struct WithItem {
    pub expression: Expression,
    pub alias: String,
}

// ============================================================================
// SET Clause
// ============================================================================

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
    Properties {
        variable: String,
        properties: HashMap<String, Expression>,
    },
    Label {
        variable: String,
        label: String,
    },
}

// ============================================================================
// RETURN Clause
// ============================================================================

#[derive(Debug, Clone)]
pub struct ReturnClause {
    pub items: Vec<ReturnItem>,
    pub distinct: bool,
    pub order_by: Vec<OrderByClause>,
    pub skip: Option<usize>,
    pub limit: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct ReturnItem {
    pub expression: Expression,
    pub alias: Option<String>,
}

#[derive(Debug, Clone)]
pub struct OrderByClause {
    pub expression: Expression,
    pub direction: OrderDirection,
}

#[derive(Debug, Clone, Copy)]
pub enum OrderDirection {
    Ascending,
    Descending,
}

// ============================================================================
// Composable Builders
// ============================================================================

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

    pub fn with_property(mut self, key: impl Into<String>, value: impl Into<PropertyValue>) -> Self {
        self.properties.insert(key.into(), value.into());
        self
    }
}

#[derive(Debug, Clone)]
pub struct RelationMatch {
    pub variable: String,
    pub from: String,
    pub to: String,
    pub label: Option<Vec<String>>,
    pub direction: Direction,
    pub properties: HashMap<String, PropertyValue>,
    pub length: Option<RelationLength>,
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
            length: None,
        }
    }

    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(vec![label.into()]);
        self
    }

    pub fn with_labels(mut self, labels: Vec<String>) -> Self {
        self.label = Some(labels);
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

    pub fn with_property(mut self, key: impl Into<String>, value: impl Into<PropertyValue>) -> Self {
        self.properties.insert(key.into(), value.into());
        self
    }

    pub fn with_length(mut self, length: RelationLength) -> Self {
        self.length = Some(length);
        self
    }
}

// ============================================================================
// Composable WITH Builder
// ============================================================================

#[derive(Debug, Clone)]
pub struct WithBuilder {
    items: Vec<WithItem>,
    where_clause: Option<WhereClause>,
    order_by: Vec<OrderByClause>,
    skip: Option<usize>,
    limit: Option<usize>,
    distinct: bool,
}

impl WithBuilder {
    pub fn new(items: Vec<WithItem>) -> Self {
        Self {
            items,
            where_clause: None,
            order_by: Vec::new(),
            skip: None,
            limit: None,
            distinct: false,
        }
    }

    pub fn where_clause(mut self, expression: Expression) -> Self {
        self.where_clause = Some(WhereClause { expression });
        self
    }

    pub fn order_by(mut self, expression: Expression, direction: OrderDirection) -> Self {
        self.order_by.push(OrderByClause { expression, direction });
        self
    }

    pub fn order_by_asc(self, expression: Expression) -> Self {
        self.order_by(expression, OrderDirection::Ascending)
    }

    pub fn order_by_desc(self, expression: Expression) -> Self {
        self.order_by(expression, OrderDirection::Descending)
    }

    pub fn skip(mut self, skip: usize) -> Self {
        self.skip = Some(skip);
        self
    }

    pub fn limit(mut self, limit: usize) -> Self {
        self.limit = Some(limit);
        self
    }

    pub fn distinct(mut self) -> Self {
        self.distinct = true;
        self
    }

    pub(crate) fn build(self) -> WithClause {
        WithClause {
            items: self.items,
            where_clause: self.where_clause,
            order_by: self.order_by,
            skip: self.skip,
            limit: self.limit,
            distinct: self.distinct,
        }
    }
}

// ============================================================================
// Composable RETURN Builder
// ============================================================================

#[derive(Debug, Clone)]
pub struct ReturnBuilder {
    items: Vec<ReturnItem>,
    distinct: bool,
    order_by: Vec<OrderByClause>,
    skip: Option<usize>,
    limit: Option<usize>,
}

impl ReturnBuilder {
    pub fn new(items: Vec<ReturnItem>) -> Self {
        Self {
            items,
            distinct: false,
            order_by: Vec::new(),
            skip: None,
            limit: None,
        }
    }

    pub fn distinct(mut self) -> Self {
        self.distinct = true;
        self
    }

    pub fn order_by(mut self, expression: Expression, direction: OrderDirection) -> Self {
        self.order_by.push(OrderByClause { expression, direction });
        self
    }

    pub fn order_by_asc(self, expression: Expression) -> Self {
        self.order_by(expression, OrderDirection::Ascending)
    }

    pub fn order_by_desc(self, expression: Expression) -> Self {
        self.order_by(expression, OrderDirection::Descending)
    }

    pub fn skip(mut self, skip: usize) -> Self {
        self.skip = Some(skip);
        self
    }

    pub fn limit(mut self, limit: usize) -> Self {
        self.limit = Some(limit);
        self
    }

    pub(crate) fn build(self) -> ReturnClause {
        ReturnClause {
            items: self.items,
            distinct: self.distinct,
            order_by: self.order_by,
            skip: self.skip,
            limit: self.limit,
        }
    }
}

// ============================================================================
// Query Builder - Now fully composable
// ============================================================================

impl Query {
    pub fn new() -> Self {
        Query {
            clauses: Vec::new(),
            parameters: HashMap::new(),
        }
    }

    pub fn with_parameter(mut self, key: impl Into<String>, value: impl Into<PropertyValue>) -> Self {
        self.parameters.insert(key.into(), value.into());
        self
    }

    pub fn match_node(mut self, node: NodeMatch) -> Self {
        if let Some(QueryClause::Match(block)) = self.clauses.last_mut() {
            block.patterns.push(MatchPattern::Node {
                variable: node.variable,
                label: node.label,
                properties: node.properties,
            });
        } else {
            self.clauses.push(QueryClause::Match(MatchBlock {
                patterns: vec![MatchPattern::Node {
                    variable: node.variable,
                    label: node.label,
                    properties: node.properties,
                }],
                where_clause: None,
            }));
        }
        self
    }

    pub fn match_relation(mut self, relation: RelationMatch) -> Self {
        if let Some(QueryClause::Match(block)) = self.clauses.last_mut() {
            block.patterns.push(MatchPattern::Relation {
                variable: relation.variable,
                label: relation.label,
                properties: relation.properties,
                from: relation.from,
                to: relation.to,
                direction: relation.direction,
                length: relation.length,
            });
        } else {
            self.clauses.push(QueryClause::Match(MatchBlock {
                patterns: vec![MatchPattern::Relation {
                    variable: relation.variable,
                    label: relation.label,
                    properties: relation.properties,
                    from: relation.from,
                    to: relation.to,
                    direction: relation.direction,
                    length: relation.length,
                }],
                where_clause: None,
            }));
        }
        self
    }

    pub fn optional_match_node(mut self, node: NodeMatch) -> Self {
        if let Some(QueryClause::OptionalMatch(block)) = self.clauses.last_mut() {
            block.patterns.push(MatchPattern::Node {
                variable: node.variable,
                label: node.label,
                properties: node.properties,
            });
        } else {
            self.clauses.push(QueryClause::OptionalMatch(MatchBlock {
                patterns: vec![MatchPattern::Node {
                    variable: node.variable,
                    label: node.label,
                    properties: node.properties,
                }],
                where_clause: None,
            }));
        }
        self
    }

    pub fn optional_match_relation(mut self, relation: RelationMatch) -> Self {
        if let Some(QueryClause::OptionalMatch(block)) = self.clauses.last_mut() {
            block.patterns.push(MatchPattern::Relation {
                variable: relation.variable,
                label: relation.label,
                properties: relation.properties,
                from: relation.from,
                to: relation.to,
                direction: relation.direction,
                length: relation.length,
            });
        } else {
            self.clauses.push(QueryClause::OptionalMatch(MatchBlock {
                patterns: vec![MatchPattern::Relation {
                    variable: relation.variable,
                    label: relation.label,
                    properties: relation.properties,
                    from: relation.from,
                    to: relation.to,
                    direction: relation.direction,
                    length: relation.length,
                }],
                where_clause: None,
            }));
        }
        self
    }

    pub fn where_clause(mut self, expression: Expression) -> Self {
        if let Some(clause) = self.clauses.last_mut() {
            match clause {
                QueryClause::Match(block) | QueryClause::OptionalMatch(block) => {
                    block.where_clause = Some(WhereClause { expression });
                }
                _ => {
                    panic!("WHERE clause can only follow MATCH or OPTIONAL MATCH");
                }
            }
        }
        self
    }

    pub fn with_items(mut self, builder: WithBuilder) -> Self {
        self.clauses.push(QueryClause::With(builder.build()));
        self
    }

    pub fn set(mut self, operations: Vec<SetOperation>) -> Self {
        self.clauses.push(QueryClause::Set(SetClause { operations }));
        self
    }

    pub fn return_items(mut self, builder: ReturnBuilder) -> Self {
        self.clauses.push(QueryClause::Return(builder.build()));
        self
    }
}

impl Default for Query {
    fn default() -> Self {
        Self::new()
    }
}

// ============================================================================
// Expression Helper Constructors
// ============================================================================

pub struct Expr;

impl Expr {
    pub fn var(name: impl Into<String>) -> Expression {
        Expression::Variable(name.into())
    }

    pub fn prop(variable: impl Into<String>, property: impl Into<String>) -> Expression {
        Expression::Property {
            variable: variable.into(),
            property: property.into(),
        }
    }

    pub fn param(name: impl Into<String>) -> Expression {
        Expression::Parameter(name.into())
    }

    pub fn literal(value: impl Into<PropertyValue>) -> Expression {
        Expression::Literal(value.into())
    }

    pub fn eq(left: Expression, right: Expression) -> Expression {
        Expression::Equals(Box::new(left), Box::new(right))
    }

    pub fn neq(left: Expression, right: Expression) -> Expression {
        Expression::NotEquals(Box::new(left), Box::new(right))
    }

    pub fn gt(left: Expression, right: Expression) -> Expression {
        Expression::GreaterThan(Box::new(left), Box::new(right))
    }

    pub fn lt(left: Expression, right: Expression) -> Expression {
        Expression::LessThan(Box::new(left), Box::new(right))
    }

    pub fn gte(left: Expression, right: Expression) -> Expression {
        Expression::GreaterThanOrEqual(Box::new(left), Box::new(right))
    }

    pub fn lte(left: Expression, right: Expression) -> Expression {
        Expression::LessThanOrEqual(Box::new(left), Box::new(right))
    }

    pub fn and(left: Expression, right: Expression) -> Expression {
        Expression::And(Box::new(left), Box::new(right))
    }

    pub fn or(left: Expression, right: Expression) -> Expression {
        Expression::Or(Box::new(left), Box::new(right))
    }

    pub fn not(expr: Expression) -> Expression {
        Expression::Not(Box::new(expr))
    }

    pub fn func(name: impl Into<String>, args: Vec<Expression>) -> Expression {
        Expression::Function {
            name: name.into(),
            args,
        }
    }

    pub fn case(
        conditions: Vec<(Expression, Expression)>,
        default: Option<Expression>,
    ) -> Expression {
        Expression::Case {
            conditions,
            default: default.map(Box::new),
        }
    }

    pub fn reduce(
        accumulator: impl Into<String>,
        initial: Expression,
        variable: impl Into<String>,
        collection: Expression,
        expression: Expression,
    ) -> Expression {
        Expression::Reduce {
            accumulator: accumulator.into(),
            initial: Box::new(initial),
            variable: variable.into(),
            collection: Box::new(collection),
            expression: Box::new(expression),
        }
    }

    pub fn count(expr: Expression) -> Expression {
        Expression::Count(Box::new(expr))
    }

    pub fn sum(expr: Expression) -> Expression {
        Expression::Sum(Box::new(expr))
    }

    pub fn avg(expr: Expression) -> Expression {
        Expression::Avg(Box::new(expr))
    }

    pub fn min(expr: Expression) -> Expression {
        Expression::Min(Box::new(expr))
    }

    pub fn max(expr: Expression) -> Expression {
        Expression::Max(Box::new(expr))
    }

    pub fn collect(expr: Expression) -> Expression {
        Expression::Collect(Box::new(expr))
    }

    pub fn add(left: Expression, right: Expression) -> Expression {
        Expression::Add(Box::new(left), Box::new(right))
    }

    pub fn sub(left: Expression, right: Expression) -> Expression {
        Expression::Subtract(Box::new(left), Box::new(right))
    }

    pub fn mul(left: Expression, right: Expression) -> Expression {
        Expression::Multiply(Box::new(left), Box::new(right))
    }

    pub fn div(left: Expression, right: Expression) -> Expression {
        Expression::Divide(Box::new(left), Box::new(right))
    }

    pub fn map(fields: Vec<(impl Into<String>, Expression)>) -> Expression {
        Expression::Map(
            fields
                .into_iter()
                .map(|(k, v)| (k.into(), v))
                .collect(),
        )
    }
}