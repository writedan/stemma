/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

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
 * Patterns
 * ============================
 */

#[derive(Debug, Clone)]
pub struct Pattern {
    pub nodes: Vec<NodePattern>,
    pub relations: Vec<RelationPattern>,
    pub paths: Vec<PathPattern>,
}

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
 * Expressions
 * ============================
 */

#[derive(Debug, Clone)]
pub enum Expression {
    Variable(String),
    Property { variable: String, property: String },
    Literal(PropertyValueOrParam),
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

    // Logical
    And(Box<Expression>, Box<Expression>),
    Or(Box<Expression>, Box<Expression>),
    Not(Box<Expression>),

    // Graph-native accessors
    Nodes(Box<Expression>),
    Length(Box<Expression>),

    // List predicates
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

    // Subquery predicates
    Subquery(Subquery),

    // Arbitrary function call (for backend-specific or user-defined functions)
    Function {
        name: String,
        args: Vec<Expression>,
    },
}

/* ============================
 * Subqueries
 * ============================
 */

#[derive(Debug, Clone)]
pub enum Subquery {
    /// EXISTS { ... } — evaluates to a boolean; used inside filter predicates.
    Exists(Box<LogicalPlan>),

    /// CALL { ... } — executes a full sub-plan and projects its results into
    /// the outer scope. `imports` lists the variables the outer scope passes in
    /// (correlated variables in SQL terms).
    Call {
        plan: Box<LogicalPlan>,
        imports: Vec<String>,
    },
}

/* ============================
 * Aggregation
 * ============================
 */

#[derive(Debug, Clone)]
pub struct Aggregation {
    pub group_by: Vec<Expression>,
    pub aggregates: Vec<AggregateItem>,
    pub having: Option<Expression>,
}

#[derive(Debug, Clone)]
pub struct AggregateItem {
    pub function: AggregateFunction,
    /// The expression being aggregated (e.g. the `n` in `COUNT(n)`).
    pub expression: Expression,
    pub alias: String,
    pub distinct: bool,
}

#[derive(Debug, Clone)]
pub enum AggregateFunction {
    Count,
    Sum,
    Avg,
    Min,
    Max,
    /// Graph-native: folds values into a list.
    Collect,
    StdDev,
    Percentile,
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

#[derive(Debug, Clone)]
pub struct OrderBy {
    pub expression: Expression,
    pub ascending: bool,
}

/* ============================
 * Pagination (SKIP / LIMIT)
 * ============================
 */

/// Both fields accept `Expression` so callers can pass query parameters
/// (e.g. `$pageSize`) rather than only integer literals.
#[derive(Debug, Clone)]
pub struct Pagination {
    pub skip: Option<Expression>,
    pub limit: Option<Expression>,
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
 * Query steps (public API building blocks)
 * ============================
 */

#[derive(Debug, Clone)]
pub struct ExpandStep {
    pub pattern: Pattern,
    pub optional: bool,
}

#[derive(Debug, Clone)]
pub struct CreateStep {
    pub pattern: Pattern,
}

#[derive(Debug, Clone)]
pub struct DeleteStep {
    pub variables: Vec<String>,
    /// `true` maps to DETACH DELETE / cascading delete: edges are removed
    /// automatically before the node is deleted.
    pub detach: bool,
}

#[derive(Debug, Clone)]
pub struct MergeStep {
    pub pattern: Pattern,
    /// Applied when the pattern is newly created.
    pub on_create: Vec<SetOperation>,
    /// Applied when the pattern already exists.
    pub on_match: Vec<SetOperation>,
}

#[derive(Debug, Clone)]
pub struct UnionStep {
    pub branches: Vec<Query>,
    /// `false` = deduplicate rows (UNION); `true` = keep duplicates (UNION ALL).
    pub all: bool,
}

/* ============================
 * Query (public API)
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

    pub fn paginate(mut self, pagination: Pagination) -> Self {
        self.steps.push(QueryStep::Paginate(pagination));
        self
    }

    pub fn set(mut self, clause: SetClause) -> Self {
        self.steps.push(QueryStep::Set(clause));
        self
    }

    pub fn create(mut self, step: CreateStep) -> Self {
        self.steps.push(QueryStep::Create(step));
        self
    }

    pub fn delete(mut self, step: DeleteStep) -> Self {
        self.steps.push(QueryStep::Delete(step));
        self
    }

    pub fn merge(mut self, step: MergeStep) -> Self {
        self.steps.push(QueryStep::Merge(step));
        self
    }

    pub fn aggregate(mut self, aggregation: Aggregation) -> Self {
        self.steps.push(QueryStep::Aggregate(aggregation));
        self
    }

    pub fn union(mut self, step: UnionStep) -> Self {
        self.steps.push(QueryStep::Union(step));
        self
    }

    pub fn param(mut self, name: &str, value: PropertyValue) -> Self {
        self.parameters.insert(name.to_string(), value);
        self
    }

    pub(crate) fn parameters(&self) -> &HashMap<String, PropertyValue> {
        &self.parameters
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

                QueryStep::Paginate(pagination) => LogicalPlan::Paginate {
                    input: Box::new(plan),
                    pagination: pagination.clone(),
                },

                QueryStep::Set(set) => LogicalPlan::Set {
                    input: Box::new(plan),
                    operations: set.operations.clone(),
                },

                QueryStep::Create(step) => LogicalPlan::Create {
                    input: Box::new(plan),
                    pattern: step.pattern.clone(),
                },

                QueryStep::Delete(step) => LogicalPlan::Delete {
                    input: Box::new(plan),
                    variables: step.variables.clone(),
                    detach: step.detach,
                },

                QueryStep::Merge(step) => LogicalPlan::Merge {
                    input: Box::new(plan),
                    pattern: step.pattern.clone(),
                    on_create: step.on_create.clone(),
                    on_match: step.on_match.clone(),
                },

                QueryStep::Aggregate(agg) => LogicalPlan::Aggregate {
                    input: Box::new(plan),
                    aggregation: agg.clone(),
                },

                // Union forks the pipeline: the current `plan` becomes the
                // first branch, and the remaining branches are lowered
                // independently from their own Query values.
                QueryStep::Union(step) => {
                    let mut branches: Vec<LogicalPlan> = vec![plan];
                    branches.extend(step.branches.iter().map(|q| q.lower()));
                    plan = LogicalPlan::Union {
                        branches,
                        all: step.all,
                    };
                    continue;
                }
            };
        }

        plan
    }
}

/* ============================
 * Query steps (internal)
 * ============================
 */

#[derive(Debug, Clone)]
enum QueryStep {
    Expand(ExpandStep),
    Filter(Expression),
    Project(Projection),
    Paginate(Pagination),
    Set(SetClause),
    Create(CreateStep),
    Delete(DeleteStep),
    Merge(MergeStep),
    Aggregate(Aggregation),
    Union(UnionStep),
}

/* ============================
 * Logical plan (internal)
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

    Paginate {
        input: Box<LogicalPlan>,
        pagination: Pagination,
    },

    Set {
        input: Box<LogicalPlan>,
        operations: Vec<SetOperation>,
    },

    Create {
        input: Box<LogicalPlan>,
        pattern: Pattern,
    },

    Delete {
        input: Box<LogicalPlan>,
        variables: Vec<String>,
        detach: bool,
    },

    Merge {
        input: Box<LogicalPlan>,
        pattern: Pattern,
        on_create: Vec<SetOperation>,
        on_match: Vec<SetOperation>,
    },

    Aggregate {
        input: Box<LogicalPlan>,
        aggregation: Aggregation,
    },

    /// Unlike every other node, `Union` does not thread a single upstream
    /// plan — it forks. `branches` holds two or more already-lowered plans.
    Union {
        branches: Vec<LogicalPlan>,
        all: bool,
    },
}