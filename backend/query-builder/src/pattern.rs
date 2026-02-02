use std::collections::HashMap;

/* ============================
 * Property values
 * ============================
 */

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

/* ============================
 * Query (PUBLIC API)
 * ============================
 */

#[derive(Debug, Clone)]
pub struct Query {
    steps: Vec<QueryStep>,
    parameters: HashMap<String, PropertyValue>,
}

impl Query {
    pub fn new() -> Self {
        Self {
            steps: Vec::new(),
            parameters: HashMap::new(),
        }
    }

    pub fn expand(mut self, step: ExpandStep) -> Self {
        self.steps.push(QueryStep::Expand(step));
        self
    }

    pub fn filter(mut self, expr: Expression) -> Self {
        self.steps.push(QueryStep::Filter(expr));
        self
    }

    pub fn project(mut self, projection: Projection) -> Self {
        self.steps.push(QueryStep::Project(projection));
        self
    }

    pub fn set(mut self, clause: SetClause) -> Self {
        self.steps.push(QueryStep::Set(clause));
        self
    }

    pub fn param(mut self, name: &str, value: PropertyValue) -> Self {
        self.parameters.insert(name.to_string(), value);
        self
    }

    pub(crate) fn lower(&self) -> LogicalPlan {
        let mut plan = LogicalPlan::Start;

        for step in &self.steps {
            plan = match step {
                QueryStep::Expand(step) => LogicalPlan::Expand {
                    input: Box::new(plan),
                    pattern: step.pattern.clone(),
                    optional: step.optional,
                },

                QueryStep::Filter(expr) => LogicalPlan::Filter {
                    input: Box::new(plan),
                    predicate: expr.clone(),
                },

                QueryStep::Project(proj) => LogicalPlan::Project {
                    input: Box::new(plan),
                    projection: proj.clone(),
                },

                QueryStep::Set(set) => LogicalPlan::Set {
                    input: Box::new(plan),
                    operations: set.operations.clone(),
                },
            };
        }

        plan
    }

    pub(crate) fn parameters(&self) -> &HashMap<String, PropertyValue> {
        &self.parameters
    }
}

/* ============================
 * Query steps (semantic, not Cypher)
 * ============================
 */

#[derive(Debug, Clone)]
enum QueryStep {
    Expand(ExpandStep),
    Filter(Expression),
    Project(Projection),
    Set(SetClause),
}

/* ============================
 * Expansion (MATCH / OPTIONAL MATCH)
 * ============================
 */

#[derive(Debug, Clone)]
pub struct ExpandStep {
    pub pattern: Pattern,
    pub optional: bool,
}

#[derive(Debug, Clone)]
pub struct Pattern {
    pub nodes: Vec<NodePattern>,
    pub relations: Vec<RelationPattern>,
    pub paths: Vec<PathPattern>,
}

/* ============================
 * Patterns
 * ============================
 */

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

/* ============================
 * Projection (WITH / RETURN)
 * ============================
 */

#[derive(Debug, Clone)]
pub struct Projection {
    pub items: Vec<ProjectionItem>,
    pub distinct: bool,
    pub order_by: Vec<OrderBy>,
}

#[derive(Debug, Clone)]
pub struct ProjectionItem {
    pub expression: Expression,
    pub alias: Option<String>,
}

/* ============================
 * Expressions (semantic IR)
 * ============================
 */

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

    Count(Box<Expression>),
    Collect(Box<Expression>),

    Function {
        name: String,
        args: Vec<Expression>,
    },
}

/* ============================
 * Mutations
 * ============================
 */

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

/* ============================
 * Ordering
 * ============================
 */

#[derive(Debug, Clone)]
pub struct OrderBy {
    pub expression: Expression,
    pub ascending: bool,
}

/* ============================
 * INTERNAL: Logical Plan
 * ============================
 */

#[derive(Debug, Clone)]
pub(crate) enum LogicalPlan {
    Start,

    Expand {
        input: Box<LogicalPlan>,
        pattern: Pattern,
        optional: bool,
    },

    Filter {
        input: Box<LogicalPlan>,
        predicate: Expression,
    },

    Project {
        input: Box<LogicalPlan>,
        projection: Projection,
    },

    Set {
        input: Box<LogicalPlan>,
        operations: Vec<SetOperation>,
    },
}