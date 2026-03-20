/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

use crate::pattern::{
    AggregateFunction, AggregateItem, Aggregation, Direction, Expression, LogicalPlan, OrderBy,
    Pagination, Projection, ProjectionItem, PropertyValue, PropertyValueOrParam, RelationLength,
    SetOperation, Subquery,
};

/* ============================
 * Public API
 * ============================
 */

/// The output of a successful compilation: a Cypher query string alongside the
/// bound parameters that should be passed to the driver.
#[derive(Debug, Clone)]
pub struct CompiledQuery {
    pub cypher: String,
    pub params: Vec<(String, PropertyValue)>,
}

/// Lower a [`LogicalPlan`] into a [`CompiledQuery`].
pub fn compile(plan: &LogicalPlan) -> Result<CompiledQuery, String> {
    let mut ctx = Compiler::new();
    ctx.compile_plan(plan)?;
    Ok(CompiledQuery {
        cypher: ctx.output.trim().to_string(),
        params: ctx.params,
    })
}

/* ============================
 * Compiler context
 * ============================
 */

struct Compiler {
    output: String,
    params: Vec<(String, PropertyValue)>,
}

impl Compiler {
    fn new() -> Self {
        Self {
            output: String::new(),
            params: Vec::new(),
        }
    }

    fn emit(&mut self, s: &str) {
        self.output.push_str(s);
        self.output.push('\n');
    }

    // ------------------------------------------------------------------ //
    // Plan nodes
    // ------------------------------------------------------------------ //

    fn compile_plan(&mut self, plan: &LogicalPlan) -> Result<(), String> {
        match plan {
            LogicalPlan::Start => {}

            LogicalPlan::Expand { input, pattern, optional } => {
                self.compile_plan(input)?;
                let keyword = if *optional { "OPTIONAL MATCH" } else { "MATCH" };

                // Standalone node patterns
                for node in &pattern.nodes {
                    let pat = self.compile_node_pattern(node)?;
                    self.emit(&format!("{keyword} {pat}"));
                }

                // Standalone relation patterns
                for rel in &pattern.relations {
                    let pat = self.compile_relation_pattern(rel)?;
                    self.emit(&format!("{keyword} {pat}"));
                }

                // Path patterns
                for path in &pattern.paths {
                    let var = path
                        .variable
                        .as_deref()
                        .map(|v| format!("{v} = "))
                        .unwrap_or_default();

                    let segments: Vec<String> = path
                        .segments
                        .iter()
                        .map(|seg| {
                            let from = self.compile_node_pattern(&seg.from)?;
                            let rel = self.compile_inline_relation(&seg.relation)?;
                            let to = self.compile_node_pattern(&seg.to)?;
                            Ok(format!("{from}{rel}{to}"))
                        })
                        .collect::<Result<_, String>>()?;

                    self.emit(&format!("{keyword} {var}{}", segments.join("")));
                }
            }

            LogicalPlan::Filter { input, predicate } => {
                self.compile_plan(input)?;
                let expr = self.compile_expr(predicate)?;
                self.emit(&format!("WHERE {expr}"));
            }

            LogicalPlan::Project { input, projection } => {
                self.compile_plan(input)?;
                let clause = self.compile_projection("RETURN", projection)?;
                self.emit(&clause);
            }

            LogicalPlan::Paginate { input, pagination } => {
                self.compile_plan(input)?;
                self.compile_pagination(pagination)?;
            }

            LogicalPlan::Set { input, operations } => {
                self.compile_plan(input)?;
                let ops = self.compile_set_operations(operations)?;
                self.emit(&format!("SET {ops}"));
            }

            LogicalPlan::Create { input, pattern } => {
                self.compile_plan(input)?;

                for node in &pattern.nodes {
                    let pat = self.compile_node_pattern(node)?;
                    self.emit(&format!("CREATE {pat}"));
                }
                for rel in &pattern.relations {
                    let pat = self.compile_relation_pattern(rel)?;
                    self.emit(&format!("CREATE {pat}"));
                }
                for path in &pattern.paths {
                    let var = path
                        .variable
                        .as_deref()
                        .map(|v| format!("{v} = "))
                        .unwrap_or_default();
                    let segments: Vec<String> = path
                        .segments
                        .iter()
                        .map(|seg| {
                            let from = self.compile_node_pattern(&seg.from)?;
                            let rel = self.compile_inline_relation(&seg.relation)?;
                            let to = self.compile_node_pattern(&seg.to)?;
                            Ok(format!("{from}{rel}{to}"))
                        })
                        .collect::<Result<_, String>>()?;
                    self.emit(&format!("CREATE {var}{}", segments.join("")));
                }
            }

            LogicalPlan::Delete { input, variables, detach } => {
                self.compile_plan(input)?;
                let keyword = if *detach { "DETACH DELETE" } else { "DELETE" };
                self.emit(&format!("{keyword} {}", variables.join(", ")));
            }

            LogicalPlan::Merge { input, pattern, on_create, on_match } => {
                self.compile_plan(input)?;

                // MERGE only supports a single path/node per clause in Cypher.
                // We emit one MERGE per pattern element, which is valid when
                // they are independent; callers should structure patterns
                // accordingly.
                for node in &pattern.nodes {
                    let pat = self.compile_node_pattern(node)?;
                    self.emit(&format!("MERGE {pat}"));
                }
                for path in &pattern.paths {
                    let var = path
                        .variable
                        .as_deref()
                        .map(|v| format!("{v} = "))
                        .unwrap_or_default();
                    let segments: Vec<String> = path
                        .segments
                        .iter()
                        .map(|seg| {
                            let from = self.compile_node_pattern(&seg.from)?;
                            let rel = self.compile_inline_relation(&seg.relation)?;
                            let to = self.compile_node_pattern(&seg.to)?;
                            Ok(format!("{from}{rel}{to}"))
                        })
                        .collect::<Result<_, String>>()?;
                    self.emit(&format!("MERGE {var}{}", segments.join("")));
                }

                if !on_create.is_empty() {
                    let ops = self.compile_set_operations(on_create)?;
                    self.emit(&format!("ON CREATE SET {ops}"));
                }
                if !on_match.is_empty() {
                    let ops = self.compile_set_operations(on_match)?;
                    self.emit(&format!("ON MATCH SET {ops}"));
                }
            }

            LogicalPlan::Aggregate { input, aggregation } => {
                self.compile_plan(input)?;
                let clause = self.compile_aggregation(aggregation)?;
                self.emit(&clause);
            }

            LogicalPlan::Union { branches, all } => {
                let keyword = if *all { "UNION ALL" } else { "UNION" };
                let mut branch_strs = Vec::new();

                for branch in branches {
                    let mut sub = Compiler::new();
                    sub.compile_plan(branch)?;
                    // Hoist collected params up to the parent.
                    self.params.extend(sub.params);
                    branch_strs.push(sub.output.trim().to_string());
                }

                self.output.push_str(&branch_strs.join(&format!("\n{keyword}\n")));
                self.output.push('\n');
            }
        }

        Ok(())
    }

    // ------------------------------------------------------------------ //
    // Patterns
    // ------------------------------------------------------------------ //

    fn compile_node_pattern(
        &mut self,
        node: &crate::pattern::NodePattern,
    ) -> Result<String, String> {
        let var = node.variable.as_deref().unwrap_or("");
        let label = node
            .label
            .as_deref()
            .map(|l| format!(":{l}"))
            .unwrap_or_default();
        let props = self.compile_property_map(&node.properties)?;
        Ok(format!("({var}{label}{props})"))
    }

    /// Compile a `RelationPattern` as a standalone MATCH/CREATE clause target,
    /// i.e. `(from)-[r:LABEL]->(to)`.
    fn compile_relation_pattern(
        &mut self,
        rel: &crate::pattern::RelationPattern,
    ) -> Result<String, String> {
        let from = rel.from.as_deref().unwrap_or("");
        let to = rel.to.as_deref().unwrap_or("");
        let inner = self.compile_inline_relation(rel)?;
        Ok(format!("({from}){inner}({to})"))
    }

    /// Compile just the `[r:LABEL *min..max]->` portion of a relationship,
    /// used when the surrounding nodes are already rendered (e.g. path segments).
    fn compile_inline_relation(
        &mut self,
        rel: &crate::pattern::RelationPattern,
    ) -> Result<String, String> {
        let var = rel.variable.as_deref().unwrap_or("");
        let label = rel
            .label
            .as_deref()
            .map(|l| format!(":{l}"))
            .unwrap_or_default();
        let length = rel
            .length
            .as_ref()
            .map(|l| compile_relation_length(l))
            .unwrap_or_default();
        let props = self.compile_property_map(&rel.properties)?;

        let inner = format!("[{var}{label}{length}{props}]");

        Ok(match rel.direction {
            Direction::Outgoing => format!("-{inner}->"),
            Direction::Incoming => format!("<-{inner}-"),
            Direction::Either => format!("-{inner}-"),
        })
    }

    fn compile_property_map(
        &mut self,
        props: &std::collections::HashMap<String, PropertyValueOrParam>,
    ) -> Result<String, String> {
        if props.is_empty() {
            return Ok(String::new());
        }

        let pairs: Vec<String> = props
            .iter()
            .map(|(k, v)| {
                let val = match v {
                    PropertyValueOrParam::Literal(lit) => compile_literal(lit),
                    PropertyValueOrParam::Parameter(name) => format!("${name}"),
                };
                format!("{k}: {val}")
            })
            .collect();

        Ok(format!(" {{{}}}", pairs.join(", ")))
    }

    // ------------------------------------------------------------------ //
    // Projection
    // ------------------------------------------------------------------ //

    fn compile_projection(&mut self, keyword: &str, proj: &Projection) -> Result<String, String> {
        let distinct = if proj.distinct { "DISTINCT " } else { "" };

        let items: Vec<String> = proj
            .items
            .iter()
            .map(|item| self.compile_projection_item(item))
            .collect::<Result<_, _>>()?;

        let mut clause = format!("{keyword} {distinct}{}", items.join(", "));

        if !proj.order_by.is_empty() {
            let ordering = self.compile_order_by(&proj.order_by)?;
            clause.push_str(&format!("\nORDER BY {ordering}"));
        }

        Ok(clause)
    }

    fn compile_projection_item(&mut self, item: &ProjectionItem) -> Result<String, String> {
        let expr = self.compile_expr(&item.expression)?;
        match &item.alias {
            Some(alias) => Ok(format!("{expr} AS {alias}")),
            None => Ok(expr),
        }
    }

    fn compile_order_by(&mut self, ordering: &[OrderBy]) -> Result<String, String> {
        ordering
            .iter()
            .map(|o| {
                let expr = self.compile_expr(&o.expression)?;
                let dir = if o.ascending { "" } else { " DESC" };
                Ok(format!("{expr}{dir}"))
            })
            .collect::<Result<Vec<_>, String>>()
            .map(|v| v.join(", "))
    }

    // ------------------------------------------------------------------ //
    // Aggregation
    // ------------------------------------------------------------------ //

    fn compile_aggregation(&mut self, agg: &Aggregation) -> Result<String, String> {
        // Aggregation emits a WITH clause that groups and folds.
        let mut items: Vec<String> = agg
            .group_by
            .iter()
            .map(|e| self.compile_expr(e))
            .collect::<Result<_, _>>()?;

        for item in &agg.aggregates {
            items.push(self.compile_aggregate_item(item)?);
        }

        let mut clause = format!("WITH {}", items.join(", "));

        if let Some(having) = &agg.having {
            let expr = self.compile_expr(having)?;
            clause.push_str(&format!("\nWHERE {expr}"));
        }

        Ok(clause)
    }

    fn compile_aggregate_item(&mut self, item: &AggregateItem) -> Result<String, String> {
        let distinct = if item.distinct { "DISTINCT " } else { "" };
        let inner = self.compile_expr(&item.expression)?;
        let func = match item.function {
            AggregateFunction::Count => "count",
            AggregateFunction::Sum => "sum",
            AggregateFunction::Avg => "avg",
            AggregateFunction::Min => "min",
            AggregateFunction::Max => "max",
            AggregateFunction::Collect => "collect",
            AggregateFunction::StdDev => "stDev",
            AggregateFunction::Percentile => {
                return Err(
                    "Percentile requires a second argument; use Expression::Function instead"
                        .to_string(),
                )
            }
        };
        Ok(format!("{func}({distinct}{inner}) AS {}", item.alias))
    }

    // ------------------------------------------------------------------ //
    // Pagination
    // ------------------------------------------------------------------ //

    fn compile_pagination(&mut self, pagination: &Pagination) -> Result<(), String> {
        if let Some(skip) = &pagination.skip {
            let expr = self.compile_expr(skip)?;
            self.emit(&format!("SKIP {expr}"));
        }
        if let Some(limit) = &pagination.limit {
            let expr = self.compile_expr(limit)?;
            self.emit(&format!("LIMIT {expr}"));
        }
        Ok(())
    }

    // ------------------------------------------------------------------ //
    // SET operations
    // ------------------------------------------------------------------ //

    fn compile_set_operations(&mut self, ops: &[SetOperation]) -> Result<String, String> {
        ops.iter()
            .map(|op| match op {
                SetOperation::Property { variable, property, value } => {
                    let val = self.compile_expr(value)?;
                    Ok(format!("{variable}.{property} = {val}"))
                }
                SetOperation::Label { variable, label } => {
                    Ok(format!("{variable}:{label}"))
                }
            })
            .collect::<Result<Vec<_>, String>>()
            .map(|v| v.join(", "))
    }

    // ------------------------------------------------------------------ //
    // Expressions
    // ------------------------------------------------------------------ //

    fn compile_expr(&mut self, expr: &Expression) -> Result<String, String> {
        match expr {
            Expression::Variable(name) => Ok(name.clone()),

            Expression::Property { variable, property } => {
                Ok(format!("{variable}.{property}"))
            }

            Expression::Literal(v) => Ok(match v {
                PropertyValueOrParam::Literal(lit) => compile_literal(lit),
                PropertyValueOrParam::Parameter(name) => format!("${name}"),
            }),

            Expression::Parameter(name) => Ok(format!("${name}")),

            Expression::Add(l, r) => self.compile_binary(l, "+", r),
            Expression::Sub(l, r) => self.compile_binary(l, "-", r),
            Expression::Mul(l, r) => self.compile_binary(l, "*", r),
            Expression::Div(l, r) => self.compile_binary(l, "/", r),

            Expression::Eq(l, r) => self.compile_binary(l, "=", r),
            Expression::Neq(l, r) => self.compile_binary(l, "<>", r),
            Expression::Lt(l, r) => self.compile_binary(l, "<", r),
            Expression::Lte(l, r) => self.compile_binary(l, "<=", r),
            Expression::Gt(l, r) => self.compile_binary(l, ">", r),
            Expression::Gte(l, r) => self.compile_binary(l, ">=", r),

            Expression::And(l, r) => self.compile_binary(l, "AND", r),
            Expression::Or(l, r) => self.compile_binary(l, "OR", r),
            Expression::Not(inner) => {
                let e = self.compile_expr(inner)?;
                Ok(format!("NOT ({e})"))
            }

            Expression::Nodes(path) => {
                let e = self.compile_expr(path)?;
                Ok(format!("nodes({e})"))
            }
            Expression::Length(path) => {
                let e = self.compile_expr(path)?;
                Ok(format!("length({e})"))
            }

            Expression::All { variable, collection, predicate } => {
                self.compile_list_predicate("all", variable, collection, predicate)
            }
            Expression::Any { variable, collection, predicate } => {
                self.compile_list_predicate("any", variable, collection, predicate)
            }
            Expression::Single { variable, collection, predicate } => {
                self.compile_list_predicate("single", variable, collection, predicate)
            }
            Expression::None { variable, collection, predicate } => {
                self.compile_list_predicate("none", variable, collection, predicate)
            }

            Expression::Subquery(subquery) => self.compile_subquery(subquery),

            Expression::Function { name, args } => {
                let compiled_args: Vec<String> = args
                    .iter()
                    .map(|a| self.compile_expr(a))
                    .collect::<Result<_, _>>()?;
                Ok(format!("{name}({})", compiled_args.join(", ")))
            }
        }
    }

    fn compile_binary(
        &mut self,
        left: &Expression,
        op: &str,
        right: &Expression,
    ) -> Result<String, String> {
        let l = self.compile_expr(left)?;
        let r = self.compile_expr(right)?;
        Ok(format!("({l} {op} {r})"))
    }

    fn compile_list_predicate(
        &mut self,
        func: &str,
        variable: &str,
        collection: &Expression,
        predicate: &Expression,
    ) -> Result<String, String> {
        let col = self.compile_expr(collection)?;
        let pred = self.compile_expr(predicate)?;
        Ok(format!("{func}({variable} IN {col} WHERE {pred})"))
    }

    fn compile_subquery(&mut self, subquery: &Subquery) -> Result<String, String> {
        match subquery {
            Subquery::Exists(plan) => {
                let mut sub = Compiler::new();
                sub.compile_plan(plan)?;
                self.params.extend(sub.params);
                let inner = sub.output.trim().to_string();
                Ok(format!("EXISTS {{\n{inner}\n}}"))
            }
            Subquery::Call { plan, imports } => {
                let mut sub = Compiler::new();
                sub.compile_plan(plan)?;
                self.params.extend(sub.params);
                let inner = sub.output.trim().to_string();
                let import_clause = if imports.is_empty() {
                    String::new()
                } else {
                    format!(" WITH {}", imports.join(", "))
                };
                Ok(format!("CALL{{{import_clause}\n{inner}\n}}"))
            }
        }
    }
}

// ------------------------------------------------------------------ //
// Pure functions (no compiler state needed)
// ------------------------------------------------------------------ //

fn compile_literal(lit: &PropertyValue) -> String {
    match lit {
        PropertyValue::String(s) => format!("\"{}\"", s.replace('"', "\\\"")),
        PropertyValue::Integer(i) => i.to_string(),
        PropertyValue::Float(f) => {
            // Always emit a decimal point so Cypher doesn't interpret it as an integer.
            if f.fract() == 0.0 {
                format!("{f}.0")
            } else {
                f.to_string()
            }
        }
        PropertyValue::Boolean(b) => b.to_string(),
        PropertyValue::StringArray(arr) => {
            let items: Vec<String> = arr.iter().map(|s| format!("\"{}\"", s.replace('"', "\\\""))).collect();
            format!("[{}]", items.join(", "))
        }
        PropertyValue::IntegerArray(arr) => {
            let items: Vec<String> = arr.iter().map(|i| i.to_string()).collect();
            format!("[{}]", items.join(", "))
        }
        PropertyValue::FloatArray(arr) => {
            let items: Vec<String> = arr.iter().map(|f| {
                if f.fract() == 0.0 { format!("{f}.0") } else { f.to_string() }
            }).collect();
            format!("[{}]", items.join(", "))
        }
        PropertyValue::BooleanArray(arr) => {
            let items: Vec<String> = arr.iter().map(|b| b.to_string()).collect();
            format!("[{}]", items.join(", "))
        }
        PropertyValue::Null => "null".to_string(),
    }
}

fn compile_relation_length(length: &RelationLength) -> String {
    match (length.min, length.max) {
        (None, None) => "*".to_string(),
        (Some(min), None) => format!("*{min}.."),
        (None, Some(max)) => format!("*..{max}"),
        (Some(min), Some(max)) => format!("*{min}..{max}"),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use super::*;
    use crate::pattern::{
        AggregateFunction, AggregateItem, Aggregation, Direction, Expression, LogicalPlan,
        NodePattern, OrderBy, Pagination, PathPattern, PathSegmentPattern, Pattern, Projection,
        ProjectionItem, PropertyValue, PropertyValueOrParam, RelationLength, RelationPattern,
        SetOperation, Subquery,
    };

    // ------------------------------------------------------------------ //
    // Helpers
    // ------------------------------------------------------------------ //

    fn normalise(s: &str) -> String {
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn assert_cypher(plan: &LogicalPlan, expected: &str) {
        let compiled = compile(plan).expect("compilation should succeed");
        assert_eq!(normalise(&compiled.cypher), normalise(expected));
    }

    fn empty_pattern() -> Pattern {
        Pattern { nodes: vec![], relations: vec![], paths: vec![] }
    }

    fn node(variable: &str, label: &str) -> NodePattern {
        NodePattern {
            variable: Some(variable.into()),
            label: Some(label.into()),
            properties: HashMap::new(),
        }
    }

    fn anon_node() -> NodePattern {
        NodePattern { variable: None, label: None, properties: HashMap::new() }
    }

    fn bare_rel(direction: Direction) -> RelationPattern {
        RelationPattern {
            variable: None,
            label: None,
            from: None,
            to: None,
            direction,
            properties: HashMap::new(),
            length: None,
        }
    }

    fn var(name: &str) -> Expression {
        Expression::Variable(name.into())
    }

    fn int_lit(n: i64) -> Expression {
        Expression::Literal(PropertyValueOrParam::Literal(PropertyValue::Integer(n)))
    }

    fn expand(node: NodePattern, optional: bool) -> LogicalPlan {
        LogicalPlan::Expand {
            input: Box::new(LogicalPlan::Start),
            pattern: Pattern { nodes: vec![node], relations: vec![], paths: vec![] },
            optional,
        }
    }

    // ------------------------------------------------------------------ //
    // compile_plan — LogicalPlan::Start
    // ------------------------------------------------------------------ //

    #[test]
    fn start_compiles_to_empty_string() {
        let compiled = compile(&LogicalPlan::Start).unwrap();
        assert_eq!(compiled.cypher, "");
    }

    // ------------------------------------------------------------------ //
    // compile_plan — Expand: optional flag
    // ------------------------------------------------------------------ //

    #[test]
    fn expand_non_optional_emits_match() {
        assert_cypher(&expand(node("n", "Person"), false), "MATCH (n:Person)");
    }

    #[test]
    fn expand_optional_emits_optional_match() {
        assert_cypher(&expand(node("n", "Person"), true), "OPTIONAL MATCH (n:Person)");
    }

    // ------------------------------------------------------------------ //
    // compile_plan — Expand: node / relation / path loop iterations
    // ------------------------------------------------------------------ //

    #[test]
    fn expand_empty_pattern_emits_nothing_beyond_input() {
        // Zero nodes, zero relations, zero paths — all three loops are skipped.
        let plan = LogicalPlan::Expand {
            input: Box::new(LogicalPlan::Start),
            pattern: empty_pattern(),
            optional: false,
        };
        let compiled = compile(&plan).unwrap();
        assert_eq!(compiled.cypher, "");
    }

    #[test]
    fn expand_standalone_relation_pattern() {
        // Exercises the relation loop inside Expand (distinct from path segments).
        let plan = LogicalPlan::Expand {
            input: Box::new(LogicalPlan::Start),
            pattern: Pattern {
                nodes: vec![],
                relations: vec![RelationPattern {
                    variable: Some("r".into()),
                    label: Some("KNOWS".into()),
                    from: Some("a".into()),
                    to: Some("b".into()),
                    direction: Direction::Outgoing,
                    properties: HashMap::new(),
                    length: None,
                }],
                paths: vec![],
            },
            optional: false,
        };
        assert_cypher(&plan, "MATCH (a)-[r:KNOWS]->(b)");
    }

    #[test]
    fn expand_path_pattern_with_variable() {
        // Path variable Some — exercises the `map(|v| format!("{v} = "))` branch.
        let plan = LogicalPlan::Expand {
            input: Box::new(LogicalPlan::Start),
            pattern: Pattern {
                nodes: vec![],
                relations: vec![],
                paths: vec![PathPattern {
                    variable: Some("p".into()),
                    segments: vec![PathSegmentPattern {
                        from: node("a", "A"),
                        relation: bare_rel(Direction::Either),
                        to: node("b", "B"),
                    }],
                }],
            },
            optional: false,
        };
        assert_cypher(&plan, "MATCH p = (a:A)-[]-(b:B)");
    }

    #[test]
    fn expand_path_pattern_without_variable() {
        // Path variable None — exercises `unwrap_or_default()` producing "".
        let plan = LogicalPlan::Expand {
            input: Box::new(LogicalPlan::Start),
            pattern: Pattern {
                nodes: vec![],
                relations: vec![],
                paths: vec![PathPattern {
                    variable: None,
                    segments: vec![PathSegmentPattern {
                        from: anon_node(),
                        relation: bare_rel(Direction::Either),
                        to: anon_node(),
                    }],
                }],
            },
            optional: false,
        };
        assert_cypher(&plan, "MATCH ()-[]-()");
    }

    // ------------------------------------------------------------------ //
    // compile_plan — Filter
    // ------------------------------------------------------------------ //

    #[test]
    fn filter_emits_where() {
        let plan = LogicalPlan::Filter {
            input: Box::new(LogicalPlan::Start),
            predicate: var("n"),
        };
        assert_cypher(&plan, "WHERE n");
    }

    // ------------------------------------------------------------------ //
    // compile_plan — Project
    // ------------------------------------------------------------------ //

    #[test]
    fn project_emits_return() {
        let plan = LogicalPlan::Project {
            input: Box::new(LogicalPlan::Start),
            projection: Projection {
                items: vec![ProjectionItem { expression: var("n"), alias: None }],
                distinct: false,
                order_by: vec![],
            },
        };
        assert_cypher(&plan, "RETURN n");
    }

    // ------------------------------------------------------------------ //
    // compile_plan — Paginate (all four skip/limit combinations)
    // ------------------------------------------------------------------ //

    #[test]
    fn paginate_skip_and_limit() {
        let plan = LogicalPlan::Paginate {
            input: Box::new(LogicalPlan::Start),
            pagination: Pagination { skip: Some(int_lit(5)), limit: Some(int_lit(10)) },
        };
        assert_cypher(&plan, "SKIP 5 LIMIT 10");
    }

    #[test]
    fn paginate_skip_only() {
        let plan = LogicalPlan::Paginate {
            input: Box::new(LogicalPlan::Start),
            pagination: Pagination { skip: Some(int_lit(5)), limit: None },
        };
        assert_cypher(&plan, "SKIP 5");
    }

    #[test]
    fn paginate_limit_only() {
        // skip None branch — the first `if let` is skipped entirely.
        let plan = LogicalPlan::Paginate {
            input: Box::new(LogicalPlan::Start),
            pagination: Pagination { skip: None, limit: Some(int_lit(10)) },
        };
        assert_cypher(&plan, "LIMIT 10");
    }

    #[test]
    fn paginate_neither_emits_nothing() {
        // Both None — both `if let` branches skipped.
        let plan = LogicalPlan::Paginate {
            input: Box::new(LogicalPlan::Start),
            pagination: Pagination { skip: None, limit: None },
        };
        let compiled = compile(&plan).unwrap();
        assert_eq!(compiled.cypher, "");
    }

    // ------------------------------------------------------------------ //
    // compile_plan — Set
    // ------------------------------------------------------------------ //

    #[test]
    fn set_emits_set_clause() {
        let plan = LogicalPlan::Set {
            input: Box::new(LogicalPlan::Start),
            operations: vec![SetOperation::Label {
                variable: "n".into(),
                label: "Verified".into(),
            }],
        };
        assert_cypher(&plan, "SET n:Verified");
    }

    // ------------------------------------------------------------------ //
    // compile_plan — Create (node, relation, and path loops)
    // ------------------------------------------------------------------ //

    #[test]
    fn create_node() {
        let plan = LogicalPlan::Create {
            input: Box::new(LogicalPlan::Start),
            pattern: Pattern {
                nodes: vec![node("n", "Person")],
                relations: vec![],
                paths: vec![],
            },
        };
        assert_cypher(&plan, "CREATE (n:Person)");
    }

    #[test]
    fn create_standalone_relation() {
        // Exercises the relation loop inside Create.
        let plan = LogicalPlan::Create {
            input: Box::new(LogicalPlan::Start),
            pattern: Pattern {
                nodes: vec![],
                relations: vec![RelationPattern {
                    variable: None,
                    label: Some("KNOWS".into()),
                    from: Some("a".into()),
                    to: Some("b".into()),
                    direction: Direction::Outgoing,
                    properties: HashMap::new(),
                    length: None,
                }],
                paths: vec![],
            },
        };
        assert_cypher(&plan, "CREATE (a)-[:KNOWS]->(b)");
    }

    #[test]
    fn create_path_with_variable() {
        let plan = LogicalPlan::Create {
            input: Box::new(LogicalPlan::Start),
            pattern: Pattern {
                nodes: vec![],
                relations: vec![],
                paths: vec![PathPattern {
                    variable: Some("p".into()),
                    segments: vec![PathSegmentPattern {
                        from: node("a", "A"),
                        relation: bare_rel(Direction::Outgoing),
                        to: node("b", "B"),
                    }],
                }],
            },
        };
        assert_cypher(&plan, "CREATE p = (a:A)-[]->(b:B)");
    }

    #[test]
    fn create_path_without_variable() {
        let plan = LogicalPlan::Create {
            input: Box::new(LogicalPlan::Start),
            pattern: Pattern {
                nodes: vec![],
                relations: vec![],
                paths: vec![PathPattern {
                    variable: None,
                    segments: vec![PathSegmentPattern {
                        from: anon_node(),
                        relation: bare_rel(Direction::Outgoing),
                        to: anon_node(),
                    }],
                }],
            },
        };
        assert_cypher(&plan, "CREATE ()-[]->()");
    }

    // ------------------------------------------------------------------ //
    // compile_plan — Delete: detach flag
    // ------------------------------------------------------------------ //

    #[test]
    fn delete_plain() {
        let plan = LogicalPlan::Delete {
            input: Box::new(LogicalPlan::Start),
            variables: vec!["n".into()],
            detach: false,
        };
        assert_cypher(&plan, "DELETE n");
    }

    #[test]
    fn delete_detach() {
        let plan = LogicalPlan::Delete {
            input: Box::new(LogicalPlan::Start),
            variables: vec!["n".into()],
            detach: true,
        };
        assert_cypher(&plan, "DETACH DELETE n");
    }

    // ------------------------------------------------------------------ //
    // compile_plan — Merge: on_create / on_match empty/non-empty
    // ------------------------------------------------------------------ //

    #[test]
    fn merge_both_empty() {
        // Both `if !is_empty()` guards evaluate to false — neither ON clause emitted.
        let plan = LogicalPlan::Merge {
            input: Box::new(LogicalPlan::Start),
            pattern: Pattern {
                nodes: vec![node("n", "Person")],
                relations: vec![],
                paths: vec![],
            },
            on_create: vec![],
            on_match: vec![],
        };
        assert_cypher(&plan, "MERGE (n:Person)");
    }

    #[test]
    fn merge_on_create_only() {
        let plan = LogicalPlan::Merge {
            input: Box::new(LogicalPlan::Start),
            pattern: Pattern {
                nodes: vec![node("n", "Person")],
                relations: vec![],
                paths: vec![],
            },
            on_create: vec![SetOperation::Property {
                variable: "n".into(),
                property: "created".into(),
                value: Expression::Literal(PropertyValueOrParam::Literal(PropertyValue::Boolean(true))),
            }],
            on_match: vec![],
        };
        assert_cypher(&plan, "MERGE (n:Person) ON CREATE SET n.created = true");
    }

    #[test]
    fn merge_on_match_only() {
        let plan = LogicalPlan::Merge {
            input: Box::new(LogicalPlan::Start),
            pattern: Pattern {
                nodes: vec![node("n", "Person")],
                relations: vec![],
                paths: vec![],
            },
            on_create: vec![],
            on_match: vec![SetOperation::Property {
                variable: "n".into(),
                property: "updated".into(),
                value: Expression::Literal(PropertyValueOrParam::Literal(PropertyValue::Boolean(true))),
            }],
        };
        assert_cypher(&plan, "MERGE (n:Person) ON MATCH SET n.updated = true");
    }

    #[test]
    fn merge_both_non_empty() {
        let set_op = |prop: &str| SetOperation::Property {
            variable: "n".into(),
            property: prop.into(),
            value: Expression::Literal(PropertyValueOrParam::Literal(PropertyValue::Boolean(true))),
        };
        let plan = LogicalPlan::Merge {
            input: Box::new(LogicalPlan::Start),
            pattern: Pattern {
                nodes: vec![node("n", "Person")],
                relations: vec![],
                paths: vec![],
            },
            on_create: vec![set_op("created")],
            on_match: vec![set_op("updated")],
        };
        assert_cypher(
            &plan,
            "MERGE (n:Person) ON CREATE SET n.created = true ON MATCH SET n.updated = true",
        );
    }

    #[test]
    fn merge_path_pattern() {
        // Exercises the path loop inside Merge (distinct from node loop).
        let plan = LogicalPlan::Merge {
            input: Box::new(LogicalPlan::Start),
            pattern: Pattern {
                nodes: vec![],
                relations: vec![],
                paths: vec![PathPattern {
                    variable: Some("p".into()),
                    segments: vec![PathSegmentPattern {
                        from: node("a", "A"),
                        relation: bare_rel(Direction::Outgoing),
                        to: node("b", "B"),
                    }],
                }],
            },
            on_create: vec![],
            on_match: vec![],
        };
        assert_cypher(&plan, "MERGE p = (a:A)-[]->(b:B)");
    }

    // ------------------------------------------------------------------ //
    // compile_plan — Aggregate: having Some/None
    // ------------------------------------------------------------------ //

    #[test]
    fn aggregate_without_having() {
        let plan = LogicalPlan::Aggregate {
            input: Box::new(LogicalPlan::Start),
            aggregation: Aggregation {
                group_by: vec![var("n")],
                aggregates: vec![AggregateItem {
                    function: AggregateFunction::Count,
                    expression: var("n"),
                    alias: "total".into(),
                    distinct: false,
                }],
                having: None,
            },
        };
        assert_cypher(&plan, "WITH n, count(n) AS total");
    }

    #[test]
    fn aggregate_with_having() {
        let plan = LogicalPlan::Aggregate {
            input: Box::new(LogicalPlan::Start),
            aggregation: Aggregation {
                group_by: vec![var("n")],
                aggregates: vec![AggregateItem {
                    function: AggregateFunction::Count,
                    expression: var("n"),
                    alias: "total".into(),
                    distinct: false,
                }],
                having: Some(Expression::Gt(
                    Box::new(var("total")),
                    Box::new(int_lit(5)),
                )),
            },
        };
        assert_cypher(&plan, "WITH n, count(n) AS total WHERE (total > 5)");
    }

    // ------------------------------------------------------------------ //
    // compile_plan — Union: all flag, empty/non-empty branch loop
    // ------------------------------------------------------------------ //

    #[test]
    fn union_deduped_keyword() {
        let plan = LogicalPlan::Union {
            branches: vec![
                expand(node("n", "Person"), false),
                expand(node("n", "Robot"), false),
            ],
            all: false,
        };
        assert_cypher(&plan, "MATCH (n:Person) UNION MATCH (n:Robot)");
    }

    #[test]
    fn union_all_keyword() {
        let plan = LogicalPlan::Union {
            branches: vec![
                expand(node("n", "Person"), false),
                expand(node("n", "Robot"), false),
            ],
            all: true,
        };
        assert_cypher(&plan, "MATCH (n:Person) UNION ALL MATCH (n:Robot)");
    }

    #[test]
    fn union_empty_branches_emits_empty() {
        // Zero iterations — branch loop body never executes.
        let plan = LogicalPlan::Union { branches: vec![], all: false };
        let compiled = compile(&plan).unwrap();
        assert_eq!(compiled.cypher, "");
    }

    // ------------------------------------------------------------------ //
    // compile_node_pattern: variable Some/None, label Some/None
    // ------------------------------------------------------------------ //

    #[test]
    fn node_pattern_all_some() {
        assert_cypher(&expand(node("n", "Person"), false), "MATCH (n:Person)");
    }

    #[test]
    fn node_pattern_no_variable() {
        assert_cypher(
            &expand(NodePattern { variable: None, label: Some("Person".into()), properties: HashMap::new() }, false),
            "MATCH (:Person)",
        );
    }

    #[test]
    fn node_pattern_no_label() {
        assert_cypher(
            &expand(NodePattern { variable: Some("n".into()), label: None, properties: HashMap::new() }, false),
            "MATCH (n)",
        );
    }

    #[test]
    fn node_pattern_neither_variable_nor_label() {
        assert_cypher(&expand(anon_node(), false), "MATCH ()");
    }

    // ------------------------------------------------------------------ //
    // compile_relation_pattern: from/to Some/None
    // ------------------------------------------------------------------ //

    fn expand_rel(rel: RelationPattern) -> LogicalPlan {
        LogicalPlan::Expand {
            input: Box::new(LogicalPlan::Start),
            pattern: Pattern { nodes: vec![], relations: vec![rel], paths: vec![] },
            optional: false,
        }
    }

    #[test]
    fn relation_pattern_from_and_to_some() {
        assert_cypher(
            &expand_rel(RelationPattern {
                variable: None, label: None,
                from: Some("a".into()), to: Some("b".into()),
                direction: Direction::Outgoing, properties: HashMap::new(), length: None,
            }),
            "MATCH (a)-[]->(b)",
        );
    }

    #[test]
    fn relation_pattern_from_none() {
        // from None → unwrap_or("") → empty string in rendered node
        assert_cypher(
            &expand_rel(RelationPattern {
                variable: None, label: None,
                from: None, to: Some("b".into()),
                direction: Direction::Outgoing, properties: HashMap::new(), length: None,
            }),
            "MATCH ()-[]->(b)",
        );
    }

    #[test]
    fn relation_pattern_to_none() {
        assert_cypher(
            &expand_rel(RelationPattern {
                variable: None, label: None,
                from: Some("a".into()), to: None,
                direction: Direction::Outgoing, properties: HashMap::new(), length: None,
            }),
            "MATCH (a)-[]->() ",
        );
    }

    // ------------------------------------------------------------------ //
    // compile_inline_relation: variable/label Some/None, length Some/None,
    //                          all three Direction variants
    // ------------------------------------------------------------------ //

    fn expand_path(rel: RelationPattern) -> LogicalPlan {
        LogicalPlan::Expand {
            input: Box::new(LogicalPlan::Start),
            pattern: Pattern {
                nodes: vec![],
                relations: vec![],
                paths: vec![PathPattern {
                    variable: None,
                    segments: vec![PathSegmentPattern {
                        from: anon_node(),
                        relation: rel,
                        to: anon_node(),
                    }],
                }],
            },
            optional: false,
        }
    }

    #[test]
    fn inline_relation_direction_outgoing() {
        assert_cypher(
            &expand_path(bare_rel(Direction::Outgoing)),
            "MATCH ()-[]->() ",
        );
    }

    #[test]
    fn inline_relation_direction_incoming() {
        assert_cypher(
            &expand_path(bare_rel(Direction::Incoming)),
            "MATCH ()<-[]-() ",
        );
    }

    #[test]
    fn inline_relation_direction_either() {
        assert_cypher(
            &expand_path(bare_rel(Direction::Either)),
            "MATCH ()-[]-() ",
        );
    }

    #[test]
    fn inline_relation_variable_some() {
        assert_cypher(
            &expand_path(RelationPattern {
                variable: Some("r".into()), label: None,
                from: None, to: None, direction: Direction::Either,
                properties: HashMap::new(), length: None,
            }),
            "MATCH ()-[r]-() ",
        );
    }

    #[test]
    fn inline_relation_label_some() {
        assert_cypher(
            &expand_path(RelationPattern {
                variable: None, label: Some("KNOWS".into()),
                from: None, to: None, direction: Direction::Either,
                properties: HashMap::new(), length: None,
            }),
            "MATCH ()-[:KNOWS]-() ",
        );
    }

    #[test]
    fn inline_relation_length_some() {
        // length Some → compile_relation_length is called (None is unwrap_or_default "").
        assert_cypher(
            &expand_path(RelationPattern {
                variable: None, label: None,
                from: None, to: None, direction: Direction::Either,
                properties: HashMap::new(),
                length: Some(RelationLength { min: None, max: None }),
            }),
            "MATCH ()-[*]-() ",
        );
    }

    // ------------------------------------------------------------------ //
    // compile_relation_length: all four (min, max) combinations
    // ------------------------------------------------------------------ //

    #[test]
    fn relation_length_both_none() {
        assert_cypher(
            &expand_path(RelationPattern {
                variable: None, label: None, from: None, to: None,
                direction: Direction::Either, properties: HashMap::new(),
                length: Some(RelationLength { min: None, max: None }),
            }),
            "MATCH ()-[*]-() ",
        );
    }

    #[test]
    fn relation_length_min_only() {
        assert_cypher(
            &expand_path(RelationPattern {
                variable: None, label: None, from: None, to: None,
                direction: Direction::Either, properties: HashMap::new(),
                length: Some(RelationLength { min: Some(2), max: None }),
            }),
            "MATCH ()-[*2..]-() ",
        );
    }

    #[test]
    fn relation_length_max_only() {
        assert_cypher(
            &expand_path(RelationPattern {
                variable: None, label: None, from: None, to: None,
                direction: Direction::Either, properties: HashMap::new(),
                length: Some(RelationLength { min: None, max: Some(4) }),
            }),
            "MATCH ()-[*..4]-() ",
        );
    }

    #[test]
    fn relation_length_both_some() {
        assert_cypher(
            &expand_path(RelationPattern {
                variable: None, label: None, from: None, to: None,
                direction: Direction::Either, properties: HashMap::new(),
                length: Some(RelationLength { min: Some(1), max: Some(3) }),
            }),
            "MATCH ()-[*1..3]-() ",
        );
    }

    // ------------------------------------------------------------------ //
    // compile_property_map: empty, Literal arm, Parameter arm
    // ------------------------------------------------------------------ //

    #[test]
    fn property_map_empty_emits_nothing() {
        // Covered by any node with no properties — exercises early return.
        assert_cypher(&expand(anon_node(), false), "MATCH ()");
    }

    #[test]
    fn property_map_literal_value() {
        assert_cypher(
            &expand(NodePattern {
                variable: Some("n".into()),
                label: Some("Person".into()),
                properties: HashMap::from([(
                    "name".into(),
                    PropertyValueOrParam::Literal(PropertyValue::String("Alice".into())),
                )]),
            }, false),
            r#"MATCH (n:Person {name: "Alice"})"#,
        );
    }

    #[test]
    fn property_map_parameter_value() {
        // PropertyValueOrParam::Parameter arm in compile_property_map.
        assert_cypher(
            &expand(NodePattern {
                variable: Some("n".into()),
                label: Some("Person".into()),
                properties: HashMap::from([(
                    "name".into(),
                    PropertyValueOrParam::Parameter("nameParam".into()),
                )]),
            }, false),
            "MATCH (n:Person {name: $nameParam})",
        );
    }

    // ------------------------------------------------------------------ //
    // compile_projection: distinct flag, order_by empty/non-empty
    // ------------------------------------------------------------------ //

    #[test]
    fn projection_not_distinct_no_order() {
        let plan = LogicalPlan::Project {
            input: Box::new(LogicalPlan::Start),
            projection: Projection {
                items: vec![ProjectionItem { expression: var("n"), alias: None }],
                distinct: false,
                order_by: vec![],
            },
        };
        assert_cypher(&plan, "RETURN n");
    }

    #[test]
    fn projection_distinct_no_order() {
        let plan = LogicalPlan::Project {
            input: Box::new(LogicalPlan::Start),
            projection: Projection {
                items: vec![ProjectionItem { expression: var("n"), alias: None }],
                distinct: true,
                order_by: vec![],
            },
        };
        assert_cypher(&plan, "RETURN DISTINCT n");
    }

    #[test]
    fn projection_with_order_by() {
        // order_by non-empty — exercises the `if !proj.order_by.is_empty()` branch.
        let plan = LogicalPlan::Project {
            input: Box::new(LogicalPlan::Start),
            projection: Projection {
                items: vec![ProjectionItem { expression: var("n"), alias: None }],
                distinct: false,
                order_by: vec![OrderBy { expression: var("n"), ascending: true }],
            },
        };
        assert_cypher(&plan, "RETURN n ORDER BY n");
    }

    // ------------------------------------------------------------------ //
    // compile_projection_item: alias Some/None
    // ------------------------------------------------------------------ //

    #[test]
    fn projection_item_no_alias() {
        let plan = LogicalPlan::Project {
            input: Box::new(LogicalPlan::Start),
            projection: Projection {
                items: vec![ProjectionItem { expression: var("n"), alias: None }],
                distinct: false,
                order_by: vec![],
            },
        };
        assert_cypher(&plan, "RETURN n");
    }

    #[test]
    fn projection_item_with_alias() {
        let plan = LogicalPlan::Project {
            input: Box::new(LogicalPlan::Start),
            projection: Projection {
                items: vec![ProjectionItem {
                    expression: var("n"),
                    alias: Some("node".into()),
                }],
                distinct: false,
                order_by: vec![],
            },
        };
        assert_cypher(&plan, "RETURN n AS node");
    }

    // ------------------------------------------------------------------ //
    // compile_order_by: ascending true/false
    // ------------------------------------------------------------------ //

    #[test]
    fn order_by_ascending() {
        let plan = LogicalPlan::Project {
            input: Box::new(LogicalPlan::Start),
            projection: Projection {
                items: vec![ProjectionItem { expression: var("n"), alias: None }],
                distinct: false,
                order_by: vec![OrderBy { expression: var("n"), ascending: true }],
            },
        };
        assert_cypher(&plan, "RETURN n ORDER BY n");
    }

    #[test]
    fn order_by_descending() {
        let plan = LogicalPlan::Project {
            input: Box::new(LogicalPlan::Start),
            projection: Projection {
                items: vec![ProjectionItem { expression: var("n"), alias: None }],
                distinct: false,
                order_by: vec![OrderBy { expression: var("n"), ascending: false }],
            },
        };
        assert_cypher(&plan, "RETURN n ORDER BY n DESC");
    }

    // ------------------------------------------------------------------ //
    // compile_aggregate_item: distinct flag, all 8 AggregateFunction variants
    // ------------------------------------------------------------------ //

    fn agg_plan(func: AggregateFunction, distinct: bool) -> LogicalPlan {
        LogicalPlan::Aggregate {
            input: Box::new(LogicalPlan::Start),
            aggregation: Aggregation {
                group_by: vec![],
                aggregates: vec![AggregateItem {
                    function: func,
                    expression: var("n"),
                    alias: "r".into(),
                    distinct,
                }],
                having: None,
            },
        }
    }

    #[test]
    fn aggregate_item_not_distinct() {
        assert_cypher(&agg_plan(AggregateFunction::Count, false), "WITH count(n) AS r");
    }

    #[test]
    fn aggregate_item_distinct() {
        assert_cypher(&agg_plan(AggregateFunction::Count, true), "WITH count(DISTINCT n) AS r");
    }

    #[test]
    fn aggregate_function_sum() {
        assert_cypher(&agg_plan(AggregateFunction::Sum, false), "WITH sum(n) AS r");
    }

    #[test]
    fn aggregate_function_avg() {
        assert_cypher(&agg_plan(AggregateFunction::Avg, false), "WITH avg(n) AS r");
    }

    #[test]
    fn aggregate_function_min() {
        assert_cypher(&agg_plan(AggregateFunction::Min, false), "WITH min(n) AS r");
    }

    #[test]
    fn aggregate_function_max() {
        assert_cypher(&agg_plan(AggregateFunction::Max, false), "WITH max(n) AS r");
    }

    #[test]
    fn aggregate_function_collect() {
        assert_cypher(&agg_plan(AggregateFunction::Collect, false), "WITH collect(n) AS r");
    }

    #[test]
    fn aggregate_function_stddev() {
        assert_cypher(&agg_plan(AggregateFunction::StdDev, false), "WITH stDev(n) AS r");
    }

    #[test]
    fn aggregate_function_percentile_returns_error() {
        assert!(compile(&agg_plan(AggregateFunction::Percentile, false)).is_err());
    }

    // ------------------------------------------------------------------ //
    // compile_set_operations: Property and Label variants
    // ------------------------------------------------------------------ //

    #[test]
    fn set_operation_property() {
        let plan = LogicalPlan::Set {
            input: Box::new(LogicalPlan::Start),
            operations: vec![SetOperation::Property {
                variable: "n".into(),
                property: "age".into(),
                value: int_lit(30),
            }],
        };
        assert_cypher(&plan, "SET n.age = 30");
    }

    #[test]
    fn set_operation_label() {
        let plan = LogicalPlan::Set {
            input: Box::new(LogicalPlan::Start),
            operations: vec![SetOperation::Label {
                variable: "n".into(),
                label: "Adult".into(),
            }],
        };
        assert_cypher(&plan, "SET n:Adult");
    }

    // ------------------------------------------------------------------ //
    // compile_subquery: Exists, Call with empty imports, Call with imports
    // ------------------------------------------------------------------ //

    #[test]
    fn subquery_exists() {
        let plan = LogicalPlan::Filter {
            input: Box::new(LogicalPlan::Start),
            predicate: Expression::Subquery(Subquery::Exists(Box::new(
                expand(node("m", "Company"), false),
            ))),
        };
        let compiled = compile(&plan).unwrap();
        assert!(normalise(&compiled.cypher).contains("EXISTS {"));
        assert!(normalise(&compiled.cypher).contains("MATCH (m:Company)"));
    }

    #[test]
    fn subquery_call_no_imports() {
        // imports empty — `import_clause` is "".
        let plan = LogicalPlan::Filter {
            input: Box::new(LogicalPlan::Start),
            predicate: Expression::Subquery(Subquery::Call {
                plan: Box::new(expand(node("m", "Order"), false)),
                imports: vec![],
            }),
        };
        let compiled = compile(&plan).unwrap();
        let cy = normalise(&compiled.cypher);
        assert!(cy.contains("CALL{"), "expected CALL without WITH, got: {cy}");
        assert!(!cy.contains("WITH"), "expected no WITH clause, got: {cy}");
    }

    #[test]
    fn subquery_call_with_imports() {
        // imports non-empty — `import_clause` is " WITH n".
        let plan = LogicalPlan::Filter {
            input: Box::new(LogicalPlan::Start),
            predicate: Expression::Subquery(Subquery::Call {
                plan: Box::new(expand(node("m", "Order"), false)),
                imports: vec!["n".into()],
            }),
        };
        let compiled = compile(&plan).unwrap();
        let cy = normalise(&compiled.cypher);
        assert!(cy.contains("CALL{ WITH n"), "expected WITH import clause, got: {cy}");
    }

    // ------------------------------------------------------------------ //
    // compile_expr: all 26 Expression variants
    // ------------------------------------------------------------------ //

    fn filter(pred: Expression) -> LogicalPlan {
        LogicalPlan::Filter { input: Box::new(LogicalPlan::Start), predicate: pred }
    }

    #[test]
    fn expr_variable() {
        assert_cypher(&filter(var("n")), "WHERE n");
    }

    #[test]
    fn expr_property() {
        assert_cypher(
            &filter(Expression::Property { variable: "n".into(), property: "age".into() }),
            "WHERE n.age",
        );
    }

    #[test]
    fn expr_literal_literal_arm() {
        // PropertyValueOrParam::Literal inside Expression::Literal.
        assert_cypher(
            &filter(Expression::Literal(PropertyValueOrParam::Literal(PropertyValue::Integer(1)))),
            "WHERE 1",
        );
    }

    #[test]
    fn expr_literal_parameter_arm() {
        // PropertyValueOrParam::Parameter inside Expression::Literal — distinct from
        // Expression::Parameter.
        assert_cypher(
            &filter(Expression::Literal(PropertyValueOrParam::Parameter("p".into()))),
            "WHERE $p",
        );
    }

    #[test]
    fn expr_parameter() {
        assert_cypher(&filter(Expression::Parameter("p".into())), "WHERE $p");
    }

    #[test]
    fn expr_add() {
        assert_cypher(&filter(Expression::Add(Box::new(var("a")), Box::new(var("b")))), "WHERE (a + b)");
    }

    #[test]
    fn expr_sub() {
        assert_cypher(&filter(Expression::Sub(Box::new(var("a")), Box::new(var("b")))), "WHERE (a - b)");
    }

    #[test]
    fn expr_mul() {
        assert_cypher(&filter(Expression::Mul(Box::new(var("a")), Box::new(var("b")))), "WHERE (a * b)");
    }

    #[test]
    fn expr_div() {
        assert_cypher(&filter(Expression::Div(Box::new(var("a")), Box::new(var("b")))), "WHERE (a / b)");
    }

    #[test]
    fn expr_eq() {
        assert_cypher(&filter(Expression::Eq(Box::new(var("a")), Box::new(var("b")))), "WHERE (a = b)");
    }

    #[test]
    fn expr_neq() {
        assert_cypher(&filter(Expression::Neq(Box::new(var("a")), Box::new(var("b")))), "WHERE (a <> b)");
    }

    #[test]
    fn expr_lt() {
        assert_cypher(&filter(Expression::Lt(Box::new(var("a")), Box::new(var("b")))), "WHERE (a < b)");
    }

    #[test]
    fn expr_lte() {
        assert_cypher(&filter(Expression::Lte(Box::new(var("a")), Box::new(var("b")))), "WHERE (a <= b)");
    }

    #[test]
    fn expr_gt() {
        assert_cypher(&filter(Expression::Gt(Box::new(var("a")), Box::new(var("b")))), "WHERE (a > b)");
    }

    #[test]
    fn expr_gte() {
        assert_cypher(&filter(Expression::Gte(Box::new(var("a")), Box::new(var("b")))), "WHERE (a >= b)");
    }

    #[test]
    fn expr_and() {
        assert_cypher(&filter(Expression::And(Box::new(var("a")), Box::new(var("b")))), "WHERE (a AND b)");
    }

    #[test]
    fn expr_or() {
        assert_cypher(&filter(Expression::Or(Box::new(var("a")), Box::new(var("b")))), "WHERE (a OR b)");
    }

    #[test]
    fn expr_not() {
        assert_cypher(&filter(Expression::Not(Box::new(var("a")))), "WHERE NOT (a)");
    }

    #[test]
    fn expr_nodes() {
        assert_cypher(&filter(Expression::Nodes(Box::new(var("p")))), "WHERE nodes(p)");
    }

    #[test]
    fn expr_length() {
        assert_cypher(&filter(Expression::Length(Box::new(var("p")))), "WHERE length(p)");
    }

    #[test]
    fn expr_all() {
        assert_cypher(
            &filter(Expression::All {
                variable: "n".into(),
                collection: Box::new(var("c")),
                predicate: Box::new(var("n")),
            }),
            "WHERE all(n IN c WHERE n)",
        );
    }

    #[test]
    fn expr_any() {
        assert_cypher(
            &filter(Expression::Any {
                variable: "n".into(),
                collection: Box::new(var("c")),
                predicate: Box::new(var("n")),
            }),
            "WHERE any(n IN c WHERE n)",
        );
    }

    #[test]
    fn expr_single() {
        assert_cypher(
            &filter(Expression::Single {
                variable: "n".into(),
                collection: Box::new(var("c")),
                predicate: Box::new(var("n")),
            }),
            "WHERE single(n IN c WHERE n)",
        );
    }

    #[test]
    fn expr_none() {
        assert_cypher(
            &filter(Expression::None {
                variable: "n".into(),
                collection: Box::new(var("c")),
                predicate: Box::new(var("n")),
            }),
            "WHERE none(n IN c WHERE n)",
        );
    }

    #[test]
    fn expr_function_no_args() {
        assert_cypher(
            &filter(Expression::Function { name: "timestamp".into(), args: vec![] }),
            "WHERE timestamp()",
        );
    }

    #[test]
    fn expr_function_with_args() {
        assert_cypher(
            &filter(Expression::Function {
                name: "toLower".into(),
                args: vec![var("n")],
            }),
            "WHERE toLower(n)",
        );
    }

    // ------------------------------------------------------------------ //
    // compile_literal: all 9 PropertyValue variants,
    //                  float fract()==0.0 and fract()!=0.0,
    //                  float array both sub-branches
    // ------------------------------------------------------------------ //

    fn literal_filter(pv: PropertyValue) -> LogicalPlan {
        filter(Expression::Literal(PropertyValueOrParam::Literal(pv)))
    }

    #[test]
    fn literal_string() {
        assert_cypher(&literal_filter(PropertyValue::String("hi".into())), r#"WHERE "hi""#);
    }

    #[test]
    fn literal_string_escapes_inner_quotes() {
        let plan = literal_filter(PropertyValue::String(r#"say "hi""#.into()));
        let compiled = compile(&plan).unwrap();
        assert!(compiled.cypher.contains(r#"\"hi\""#));
    }

    #[test]
    fn literal_integer() {
        assert_cypher(&literal_filter(PropertyValue::Integer(42)), "WHERE 42");
    }

    #[test]
    fn literal_float_with_fraction() {
        // fract() != 0.0 branch — emitted as-is.
        assert_cypher(&literal_filter(PropertyValue::Float(1.5)), "WHERE 1.5");
    }

    #[test]
    fn literal_float_whole_number() {
        // fract() == 0.0 branch — must emit ".0" suffix.
        let plan = literal_filter(PropertyValue::Float(3.0));
        let compiled = compile(&plan).unwrap();
        assert!(compiled.cypher.contains("3.0"), "expected decimal point, got: {}", compiled.cypher);
        assert!(!compiled.cypher.contains("3.00"));
    }

    #[test]
    fn literal_boolean_true() {
        assert_cypher(&literal_filter(PropertyValue::Boolean(true)), "WHERE true");
    }

    #[test]
    fn literal_boolean_false() {
        assert_cypher(&literal_filter(PropertyValue::Boolean(false)), "WHERE false");
    }

    #[test]
    fn literal_string_array() {
        assert_cypher(
            &literal_filter(PropertyValue::StringArray(vec!["a".into(), "b".into()])),
            r#"WHERE ["a", "b"]"#,
        );
    }

    #[test]
    fn literal_string_array_escapes_inner_quotes() {
        let plan = literal_filter(PropertyValue::StringArray(vec![r#"say "hi""#.into()]));
        let compiled = compile(&plan).unwrap();
        assert!(compiled.cypher.contains(r#"\"hi\""#));
    }

    #[test]
    fn literal_integer_array() {
        assert_cypher(
            &literal_filter(PropertyValue::IntegerArray(vec![1, 2, 3])),
            "WHERE [1, 2, 3]",
        );
    }

    #[test]
    fn literal_float_array_with_fractions() {
        // fract() != 0.0 path for each element.
        assert_cypher(
            &literal_filter(PropertyValue::FloatArray(vec![1.5, 2.5])),
            "WHERE [1.5, 2.5]",
        );
    }

    #[test]
    fn literal_float_array_whole_numbers() {
        // fract() == 0.0 path — each element must have ".0".
        let plan = literal_filter(PropertyValue::FloatArray(vec![1.0, 2.0]));
        let compiled = compile(&plan).unwrap();
        assert!(compiled.cypher.contains("1.0"), "got: {}", compiled.cypher);
        assert!(compiled.cypher.contains("2.0"), "got: {}", compiled.cypher);
    }

    #[test]
    fn literal_float_array_mixed() {
        // One element hits fract()==0.0, the other fract()!=0.0.
        let plan = literal_filter(PropertyValue::FloatArray(vec![1.0, 1.5]));
        let compiled = compile(&plan).unwrap();
        assert!(compiled.cypher.contains("1.0"), "got: {}", compiled.cypher);
        assert!(compiled.cypher.contains("1.5"), "got: {}", compiled.cypher);
    }

    #[test]
    fn literal_boolean_array() {
        assert_cypher(
            &literal_filter(PropertyValue::BooleanArray(vec![true, false])),
            "WHERE [true, false]",
        );
    }

    #[test]
    fn literal_null() {
        assert_cypher(&literal_filter(PropertyValue::Null), "WHERE null");
    }
}

#[cfg(test)]
mod additional_tests {
    use std::collections::HashMap;
    use super::*;
    use crate::pattern::*;

    // ------------------------------------------------------------------ //
    // Helpers
    // ------------------------------------------------------------------ //

    fn normalise(s: &str) -> String {
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn assert_cypher(plan: &LogicalPlan, expected: &str) {
        let compiled = compile(plan).expect("compilation should succeed");
        assert_eq!(normalise(&compiled.cypher), normalise(expected));
    }

    fn assert_cypher_query(query: &Query, expected: &str) {
        assert_cypher(&query.clone().lower(), expected);
    }

    // ------------------------------------------------------------------ //
    // From impls on PropertyValueOrParam
    // ------------------------------------------------------------------ //

    // Each From impl is exercised by using it inside a node property map,
    // so the value reaches compile_property_map and gets rendered in the
    // output — giving us both the pattern.rs From branch and the cypher.rs
    // Literal/Parameter branch simultaneously.

    fn node_with_prop(variable: &str, label: &str, key: &str, val: PropertyValueOrParam) -> NodePattern {
        NodePattern {
            variable: Some(variable.into()),
            label: Some(label.into()),
            properties: HashMap::from([(key.into(), val)]),
        }
    }

    fn expand_node(n: NodePattern) -> LogicalPlan {
        LogicalPlan::Expand {
            input: Box::new(LogicalPlan::Start),
            pattern: Pattern { nodes: vec![n], relations: vec![], paths: vec![] },
            optional: false,
        }
    }

    #[test]
    fn from_str_ref_in_property() {
        let val: PropertyValueOrParam = "Alice".into();          // From<&str>
        assert_cypher(&expand_node(node_with_prop("n", "Person", "name", val)),
            r#"MATCH (n:Person {name: "Alice"})"#);
    }

    #[test]
    fn from_string_in_property() {
        let val: PropertyValueOrParam = String::from("Bob").into(); // From<String>
        assert_cypher(&expand_node(node_with_prop("n", "Person", "name", val)),
            r#"MATCH (n:Person {name: "Bob"})"#);
    }

    #[test]
    fn from_i64_in_property() {
        let val: PropertyValueOrParam = 30i64.into();            // From<i64>
        assert_cypher(&expand_node(node_with_prop("n", "Person", "age", val)),
            "MATCH (n:Person {age: 30})");
    }

    #[test]
    fn from_f64_in_property() {
        let val: PropertyValueOrParam = 1.5f64.into();           // From<f64>
        assert_cypher(&expand_node(node_with_prop("n", "Reading", "value", val)),
            "MATCH (n:Reading {value: 1.5})");
    }

    #[test]
    fn from_bool_true_in_property() {
        let val: PropertyValueOrParam = true.into();             // From<bool>, true branch
        assert_cypher(&expand_node(node_with_prop("n", "User", "active", val)),
            "MATCH (n:User {active: true})");
    }

    #[test]
    fn from_bool_false_in_property() {
        let val: PropertyValueOrParam = false.into();            // From<bool>, false branch
        assert_cypher(&expand_node(node_with_prop("n", "User", "active", val)),
            "MATCH (n:User {active: false})");
    }

    #[test]
    fn from_property_value_in_property() {
        let val: PropertyValueOrParam = PropertyValue::Null.into(); // From<PropertyValue>
        assert_cypher(&expand_node(node_with_prop("n", "Thing", "x", val)),
            "MATCH (n:Thing {x: null})");
    }

    // ------------------------------------------------------------------ //
    // PropertyValue PartialEq — exercised through Query::param storage and
    // retrieval, and PropertyValueOrParam PartialEq through properties maps
    // ------------------------------------------------------------------ //

    #[test]
    fn query_param_stores_all_property_value_variants() {
        // Exercises the Clone and PartialEq derives on every PropertyValue
        // variant — param() stores the value, parameters() retrieves it, and
        // the assert_eq! drives PartialEq on both sides.
        let q = Query::new()
            .param("s",  PropertyValue::String("hello".into()))
            .param("i",  PropertyValue::Integer(1))
            .param("f",  PropertyValue::Float(1.5))
            .param("b",  PropertyValue::Boolean(true))
            .param("sa", PropertyValue::StringArray(vec!["a".into()]))
            .param("ia", PropertyValue::IntegerArray(vec![1]))
            .param("fa", PropertyValue::FloatArray(vec![1.0]))
            .param("ba", PropertyValue::BooleanArray(vec![false]))
            .param("n",  PropertyValue::Null);

        assert_eq!(q.parameters().get("s"),  Some(&PropertyValue::String("hello".into())));
        assert_eq!(q.parameters().get("i"),  Some(&PropertyValue::Integer(1)));
        assert_eq!(q.parameters().get("f"),  Some(&PropertyValue::Float(1.5)));
        assert_eq!(q.parameters().get("b"),  Some(&PropertyValue::Boolean(true)));
        assert_eq!(q.parameters().get("sa"), Some(&PropertyValue::StringArray(vec!["a".into()])));
        assert_eq!(q.parameters().get("ia"), Some(&PropertyValue::IntegerArray(vec![1])));
        assert_eq!(q.parameters().get("fa"), Some(&PropertyValue::FloatArray(vec![1.0])));
        assert_eq!(q.parameters().get("ba"), Some(&PropertyValue::BooleanArray(vec![false])));
        assert_eq!(q.parameters().get("n"),  Some(&PropertyValue::Null));
    }

    // ------------------------------------------------------------------ //
    // Direction PartialEq — all three variants are exercised by the inline
    // relation direction match in compile_inline_relation, which means each
    // Direction variant must appear in at least one compiled query.
    // ------------------------------------------------------------------ //

    fn path_with_direction(dir: Direction) -> LogicalPlan {
        LogicalPlan::Expand {
            input: Box::new(LogicalPlan::Start),
            pattern: Pattern {
                nodes: vec![],
                relations: vec![],
                paths: vec![PathPattern {
                    variable: None,
                    segments: vec![PathSegmentPattern {
                        from: NodePattern { variable: None, label: None, properties: HashMap::new() },
                        relation: RelationPattern {
                            variable: None, label: None, from: None, to: None,
                            direction: dir, properties: HashMap::new(), length: None,
                        },
                        to: NodePattern { variable: None, label: None, properties: HashMap::new() },
                    }],
                }],
            },
            optional: false,
        }
    }

    #[test]
    fn direction_outgoing_compiles() {
        assert_cypher(&path_with_direction(Direction::Outgoing), "MATCH ()-[]->()");
    }

    #[test]
    fn direction_incoming_compiles() {
        assert_cypher(&path_with_direction(Direction::Incoming), "MATCH ()<-[]-()");
    }

    #[test]
    fn direction_either_compiles() {
        assert_cypher(&path_with_direction(Direction::Either), "MATCH ()-[]-()");
    }

    // ------------------------------------------------------------------ //
    // Query builder methods — every method exercised through a full compile
    // ------------------------------------------------------------------ //

    #[test]
    fn query_expand_and_project() {
        // expand + project builder methods + lower() Expand and Project arms
        let query = Query::new()
            .expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("n".into()),
                        label: Some("Person".into()),
                        properties: HashMap::new(),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                optional: false,
            })
            .project(Projection {
                items: vec![ProjectionItem {
                    expression: Expression::Variable("n".into()),
                    alias: None,
                }],
                distinct: false,
                order_by: vec![],
            });

        assert_cypher_query(&query, "MATCH (n:Person) RETURN n");
    }

    #[test]
    fn query_optional_expand() {
        // optional: true branch in lower() Expand arm
        let query = Query::new()
            .expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("n".into()),
                        label: Some("Person".into()),
                        properties: HashMap::new(),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                optional: true,
            });
        assert_cypher_query(&query, "OPTIONAL MATCH (n:Person)");
    }

    #[test]
    fn query_filter_builder() {
        // filter builder method + lower() Filter arm
        let query = Query::new()
            .expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("n".into()),
                        label: Some("Person".into()),
                        properties: HashMap::new(),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                optional: false,
            })
            .filter(Expression::Gt(
                Box::new(Expression::Property { variable: "n".into(), property: "age".into() }),
                Box::new(Expression::Literal(PropertyValueOrParam::Literal(PropertyValue::Integer(18)))),
            ));

        assert_cypher_query(&query, "MATCH (n:Person) WHERE (n.age > 18)");
    }

    #[test]
    fn query_paginate_builder() {
        // paginate builder + lower() Paginate arm — skip Some, limit Some
        let query = Query::new()
            .expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("n".into()),
                        label: Some("Person".into()),
                        properties: HashMap::new(),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                optional: false,
            })
            .paginate(Pagination {
                skip:  Some(Expression::Literal(PropertyValueOrParam::Literal(PropertyValue::Integer(10)))),
                limit: Some(Expression::Literal(PropertyValueOrParam::Literal(PropertyValue::Integer(5)))),
            });

        assert_cypher_query(&query, "MATCH (n:Person) SKIP 10 LIMIT 5");
    }

    #[test]
    fn query_set_builder() {
        // set builder + lower() Set arm
        let query = Query::new()
            .expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("n".into()),
                        label: Some("Person".into()),
                        properties: HashMap::new(),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                optional: false,
            })
            .set(SetClause {
                operations: vec![SetOperation::Label {
                    variable: "n".into(),
                    label: "Verified".into(),
                }],
            });

        assert_cypher_query(&query, "MATCH (n:Person) SET n:Verified");
    }

    #[test]
    fn query_create_builder() {
        // create builder + lower() Create arm
        let query = Query::new()
            .create(CreateStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("n".into()),
                        label: Some("Person".into()),
                        properties: HashMap::from([(
                            "name".into(),
                            PropertyValueOrParam::Parameter("name".into()),
                        )]),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
            });

        assert_cypher_query(&query, "CREATE (n:Person {name: $name})");
    }

    #[test]
    fn query_delete_builder_plain() {
        // delete builder + lower() Delete arm, detach: false
        let query = Query::new()
            .expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("n".into()),
                        label: Some("Person".into()),
                        properties: HashMap::new(),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                optional: false,
            })
            .delete(DeleteStep { variables: vec!["n".into()], detach: false });

        assert_cypher_query(&query, "MATCH (n:Person) DELETE n");
    }

    #[test]
    fn query_delete_builder_detach() {
        // detach: true branch in lower() Delete arm
        let query = Query::new()
            .expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("n".into()),
                        label: Some("Person".into()),
                        properties: HashMap::new(),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                optional: false,
            })
            .delete(DeleteStep { variables: vec!["n".into()], detach: true });

        assert_cypher_query(&query, "MATCH (n:Person) DETACH DELETE n");
    }

    #[test]
    fn query_merge_builder_both_on_clauses() {
        // merge builder + lower() Merge arm, on_create non-empty, on_match non-empty
        let query = Query::new()
            .merge(MergeStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("n".into()),
                        label: Some("Person".into()),
                        properties: HashMap::from([(
                            "name".into(),
                            PropertyValueOrParam::Parameter("name".into()),
                        )]),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                on_create: vec![SetOperation::Property {
                    variable: "n".into(),
                    property: "created".into(),
                    value: Expression::Literal(PropertyValueOrParam::Literal(PropertyValue::Boolean(true))),
                }],
                on_match: vec![SetOperation::Property {
                    variable: "n".into(),
                    property: "updated".into(),
                    value: Expression::Literal(PropertyValueOrParam::Literal(PropertyValue::Boolean(true))),
                }],
            });

        assert_cypher_query(
            &query,
            "MERGE (n:Person {name: $name}) \
             ON CREATE SET n.created = true \
             ON MATCH SET n.updated = true",
        );
    }

    #[test]
    fn query_merge_builder_empty_on_clauses() {
        // on_create empty, on_match empty — both `if !is_empty()` guards false
        let query = Query::new()
            .merge(MergeStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("n".into()),
                        label: Some("Person".into()),
                        properties: HashMap::new(),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                on_create: vec![],
                on_match: vec![],
            });

        assert_cypher_query(&query, "MERGE (n:Person)");
    }

    #[test]
    fn query_aggregate_builder() {
        // aggregate builder + lower() Aggregate arm, having None
        let query = Query::new()
            .expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("n".into()),
                        label: Some("Person".into()),
                        properties: HashMap::new(),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                optional: false,
            })
            .aggregate(Aggregation {
                group_by: vec![Expression::Property {
                    variable: "n".into(),
                    property: "country".into(),
                }],
                aggregates: vec![AggregateItem {
                    function: AggregateFunction::Count,
                    expression: Expression::Variable("n".into()),
                    alias: "total".into(),
                    distinct: false,
                }],
                having: None,
            });

        assert_cypher_query(&query, "MATCH (n:Person) WITH n.country, count(n) AS total");
    }

    #[test]
    fn query_aggregate_builder_with_having() {
        // having Some branch in compile_aggregation
        let query = Query::new()
            .expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("n".into()),
                        label: Some("Person".into()),
                        properties: HashMap::new(),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                optional: false,
            })
            .aggregate(Aggregation {
                group_by: vec![Expression::Variable("n".into())],
                aggregates: vec![AggregateItem {
                    function: AggregateFunction::Count,
                    expression: Expression::Variable("n".into()),
                    alias: "total".into(),
                    distinct: false,
                }],
                having: Some(Expression::Gt(
                    Box::new(Expression::Variable("total".into())),
                    Box::new(Expression::Literal(PropertyValueOrParam::Literal(PropertyValue::Integer(5)))),
                )),
            });

        assert_cypher_query(&query, "MATCH (n:Person) WITH n, count(n) AS total WHERE (total > 5)");
    }

    #[test]
    fn query_union_builder_deduped() {
        // union builder + lower() Union continue branch, all: false
        let branch = Query::new()
            .expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("n".into()),
                        label: Some("Robot".into()),
                        properties: HashMap::new(),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                optional: false,
            });

        let query = Query::new()
            .expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("n".into()),
                        label: Some("Person".into()),
                        properties: HashMap::new(),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                optional: false,
            })
            .union(UnionStep { branches: vec![branch], all: false });

        assert_cypher_query(&query, "MATCH (n:Person) UNION MATCH (n:Robot)");
    }

    #[test]
    fn query_union_builder_all() {
        // all: true branch in Union compilation
        let branch = Query::new()
            .expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("n".into()),
                        label: Some("Robot".into()),
                        properties: HashMap::new(),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                optional: false,
            });

        let query = Query::new()
            .expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("n".into()),
                        label: Some("Person".into()),
                        properties: HashMap::new(),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                optional: false,
            })
            .union(UnionStep { branches: vec![branch], all: true });

        assert_cypher_query(&query, "MATCH (n:Person) UNION ALL MATCH (n:Robot)");
    }

    /// The `continue` branch in lower(): a step added after union() must wrap
    /// the Union node, not the pre-union accumulated plan.
    #[test]
    fn query_step_after_union_wraps_union_node() {
        let branch = Query::new()
            .expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("m".into()),
                        label: Some("Robot".into()),
                        properties: HashMap::new(),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                optional: false,
            });

        let plan = Query::new()
            .expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("n".into()),
                        label: Some("Person".into()),
                        properties: HashMap::new(),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                optional: false,
            })
            .union(UnionStep { branches: vec![branch], all: false })
            .filter(Expression::Variable("n".into()))
            .lower();

        // Filter wraps Union — proves `continue` updated `plan` correctly.
        if let LogicalPlan::Filter { input, .. } = plan {
            assert!(matches!(*input, LogicalPlan::Union { .. }));
        } else {
            panic!("expected Filter wrapping Union");
        }
    }

    /// step.branches.iter().map(|q| q.lower()) — the inner Query has its own
    /// steps and must be recursively lowered and compiled.
    #[test]
    fn query_union_recursively_lowers_branch() {
        let branch = Query::new()
            .expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("n".into()),
                        label: Some("Robot".into()),
                        properties: HashMap::new(),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                optional: false,
            })
            .filter(Expression::Eq(
                Box::new(Expression::Property { variable: "n".into(), property: "active".into() }),
                Box::new(Expression::Literal(PropertyValueOrParam::Literal(PropertyValue::Boolean(true)))),
            ));

        let query = Query::new()
            .expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("n".into()),
                        label: Some("Person".into()),
                        properties: HashMap::new(),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                optional: false,
            })
            .union(UnionStep { branches: vec![branch], all: false });

        assert_cypher_query(
            &query,
            "MATCH (n:Person) UNION MATCH (n:Robot) WHERE (n.active = true)",
        );
    }

    // ------------------------------------------------------------------ //
    // Complex queries — each hits multiple pattern.rs and cypher.rs branches
    // ------------------------------------------------------------------ //

    /// Hits: expand (non-optional), filter, project, order_by non-empty,
    /// alias Some, distinct true, PropertyValue::String param, parameters().
    #[test]
    fn complex_match_filter_return_ordered() {
        let query = Query::new()
            .expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("n".into()),
                        label: Some("Person".into()),
                        properties: HashMap::from([(
                            "name".into(),
                            PropertyValueOrParam::Parameter("nameParam".into()),
                        )]),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                optional: false,
            })
            .filter(Expression::Gte(
                Box::new(Expression::Property { variable: "n".into(), property: "age".into() }),
                Box::new(Expression::Literal(PropertyValueOrParam::Literal(PropertyValue::Integer(21)))),
            ))
            .project(Projection {
                items: vec![
                    ProjectionItem { expression: Expression::Variable("n".into()), alias: None },
                    ProjectionItem {
                        expression: Expression::Property { variable: "n".into(), property: "age".into() },
                        alias: Some("years".into()),
                    },
                ],
                distinct: true,
                order_by: vec![OrderBy {
                    expression: Expression::Variable("years".into()),
                    ascending: false,
                }],
            })
            .param("nameParam", PropertyValue::String("Alice".into()));

        assert_cypher_query(
            &query,
            "MATCH (n:Person {name: $nameParam}) \
             WHERE (n.age >= 21) \
             RETURN DISTINCT n, n.age AS years \
             ORDER BY years DESC",
        );

        // parameters() accessor — PropertyValue::String PartialEq
        assert_eq!(
            query.parameters().get("nameParam"),
            Some(&PropertyValue::String("Alice".into())),
        );
    }

    /// The canonical shortest-path query. Hits: three chained expands, path
    /// pattern with variable Some, unbounded relation length, ALL + single list
    /// predicates, nodes() and length() expressions, alias Some, order_by
    /// ascending true, PropertyValue::String params on both sides of PartialEq.
    #[test]
    fn complex_shortest_path_query() {
        let query = Query::new()
            .expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("start".into()),
                        label: Some("Person".into()),
                        properties: HashMap::from([(
                            "name".into(),
                            PropertyValueOrParam::Parameter("start".into()),
                        )]),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                optional: false,
            })
            .expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("end".into()),
                        label: Some("Person".into()),
                        properties: HashMap::from([(
                            "name".into(),
                            PropertyValueOrParam::Parameter("end".into()),
                        )]),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                optional: false,
            })
            .expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![],
                    relations: vec![],
                    paths: vec![PathPattern {
                        variable: Some("p".into()),
                        segments: vec![PathSegmentPattern {
                            from: NodePattern {
                                variable: Some("start".into()),
                                label: None,
                                properties: HashMap::new(),
                            },
                            relation: RelationPattern {
                                variable: None, label: None,
                                from: Some("start".into()), to: Some("end".into()),
                                direction: Direction::Either,
                                properties: HashMap::new(),
                                length: Some(RelationLength { min: None, max: None }),
                            },
                            to: NodePattern {
                                variable: Some("end".into()),
                                label: None,
                                properties: HashMap::new(),
                            },
                        }],
                    }],
                },
                optional: false,
            })
            .filter(Expression::All {
                variable: "n".into(),
                collection: Box::new(Expression::Nodes(
                    Box::new(Expression::Variable("p".into())),
                )),
                predicate: Box::new(Expression::Single {
                    variable: "m".into(),
                    collection: Box::new(Expression::Nodes(
                        Box::new(Expression::Variable("p".into())),
                    )),
                    predicate: Box::new(Expression::Eq(
                        Box::new(Expression::Variable("m".into())),
                        Box::new(Expression::Variable("n".into())),
                    )),
                }),
            })
            .project(Projection {
                items: vec![
                    ProjectionItem {
                        expression: Expression::Variable("p".into()),
                        alias: None,
                    },
                    ProjectionItem {
                        expression: Expression::Length(Box::new(Expression::Variable("p".into()))),
                        alias: Some("pathLength".into()),
                    },
                ],
                distinct: false,
                order_by: vec![OrderBy {
                    expression: Expression::Variable("pathLength".into()),
                    ascending: true,
                }],
            })
            .param("start", PropertyValue::String("Alice".into()))
            .param("end",   PropertyValue::String("Bob".into()));

        assert_cypher_query(
            &query,
            "MATCH (start:Person {name: $start}) \
             MATCH (end:Person {name: $end}) \
             MATCH p = (start)-[*]-(end) \
             WHERE all(n IN nodes(p) WHERE single(m IN nodes(p) WHERE (m = n))) \
             RETURN p, length(p) AS pathLength \
             ORDER BY pathLength",
        );
    }

    /// Hits: create path without variable, merge with path pattern,
    /// SetOperation::Property in set builder, delete detach false,
    /// PropertyValue::Integer stored in param and compared via PartialEq.
    #[test]
    fn complex_create_merge_set_delete() {
        // CREATE with path, variable None
        let create = Query::new()
            .create(CreateStep {
                pattern: Pattern {
                    nodes: vec![],
                    relations: vec![],
                    paths: vec![PathPattern {
                        variable: None,
                        segments: vec![PathSegmentPattern {
                            from: NodePattern {
                                variable: Some("a".into()),
                                label: Some("Person".into()),
                                properties: HashMap::new(),
                            },
                            relation: RelationPattern {
                                variable: Some("r".into()),
                                label: Some("KNOWS".into()),
                                from: None, to: None,
                                direction: Direction::Outgoing,
                                properties: HashMap::new(),
                                length: None,
                            },
                            to: NodePattern {
                                variable: Some("b".into()),
                                label: Some("Person".into()),
                                properties: HashMap::new(),
                            },
                        }],
                    }],
                },
            });
        assert_cypher_query(&create, "CREATE (a:Person)-[r:KNOWS]->(b:Person)");

        // MERGE with path pattern — exercises path loop inside Merge
        let merge = Query::new()
            .merge(MergeStep {
                pattern: Pattern {
                    nodes: vec![],
                    relations: vec![],
                    paths: vec![PathPattern {
                        variable: Some("p".into()),
                        segments: vec![PathSegmentPattern {
                            from: NodePattern {
                                variable: Some("a".into()),
                                label: Some("A".into()),
                                properties: HashMap::new(),
                            },
                            relation: RelationPattern {
                                variable: None, label: None, from: None, to: None,
                                direction: Direction::Outgoing,
                                properties: HashMap::new(),
                                length: None,
                            },
                            to: NodePattern {
                                variable: Some("b".into()),
                                label: Some("B".into()),
                                properties: HashMap::new(),
                            },
                        }],
                    }],
                },
                on_create: vec![],
                on_match: vec![],
            });
        assert_cypher_query(&merge, "MERGE p = (a:A)-[]->(b:B)");

        // SET property + DELETE plain
        let set_then_delete = Query::new()
            .expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("n".into()),
                        label: Some("Person".into()),
                        properties: HashMap::new(),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                optional: false,
            })
            .set(SetClause {
                operations: vec![SetOperation::Property {
                    variable: "n".into(),
                    property: "score".into(),
                    value: Expression::Literal(PropertyValueOrParam::Literal(
                        PropertyValue::Integer(100),
                    )),
                }],
            })
            .delete(DeleteStep { variables: vec!["n".into()], detach: false });

        assert_cypher_query(&set_then_delete, "MATCH (n:Person) SET n.score = 100 DELETE n");
    }

    /// Hits: all four skip/limit combinations in Pagination, and
    /// Expression::Parameter reaching compile_expr (distinct from Literal).
    #[test]
    fn complex_pagination_all_combinations() {
        let base_expand = || ExpandStep {
            pattern: Pattern {
                nodes: vec![NodePattern {
                    variable: Some("n".into()),
                    label: Some("Person".into()),
                    properties: HashMap::new(),
                }],
                relations: vec![],
                paths: vec![],
            },
            optional: false,
        };

        // skip + limit (both Some)
        assert_cypher_query(
            &Query::new().expand(base_expand()).paginate(Pagination {
                skip:  Some(Expression::Literal(PropertyValueOrParam::Literal(PropertyValue::Integer(10)))),
                limit: Some(Expression::Literal(PropertyValueOrParam::Literal(PropertyValue::Integer(5)))),
            }),
            "MATCH (n:Person) SKIP 10 LIMIT 5",
        );

        // skip only (limit None)
        assert_cypher_query(
            &Query::new().expand(base_expand()).paginate(Pagination {
                skip:  Some(Expression::Parameter("offset".into())),
                limit: None,
            }),
            "MATCH (n:Person) SKIP $offset",
        );

        // limit only (skip None)
        assert_cypher_query(
            &Query::new().expand(base_expand()).paginate(Pagination {
                skip:  None,
                limit: Some(Expression::Literal(PropertyValueOrParam::Literal(PropertyValue::Integer(20)))),
            }),
            "MATCH (n:Person) LIMIT 20",
        );

        // neither (both None — both if-let branches skipped)
        assert_cypher_query(
            &Query::new().expand(base_expand()).paginate(Pagination { skip: None, limit: None }),
            "MATCH (n:Person)",
        );
    }

    /// Hits: all four RelationLength (min, max) combinations through the Query
    /// builder, exercising lower() Expand arm and compile_relation_length.
    #[test]
    fn complex_relation_length_all_combinations() {
        let path_query = |length: Option<RelationLength>| -> Query {
            Query::new().expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![],
                    relations: vec![],
                    paths: vec![PathPattern {
                        variable: None,
                        segments: vec![PathSegmentPattern {
                            from: NodePattern { variable: None, label: None, properties: HashMap::new() },
                            relation: RelationPattern {
                                variable: None, label: None, from: None, to: None,
                                direction: Direction::Either,
                                properties: HashMap::new(),
                                length,
                            },
                            to: NodePattern { variable: None, label: None, properties: HashMap::new() },
                        }],
                    }],
                },
                optional: false,
            })
        };

        assert_cypher_query(&path_query(Some(RelationLength { min: None,    max: None    })), "MATCH ()-[*]-()");
        assert_cypher_query(&path_query(Some(RelationLength { min: Some(2), max: None    })), "MATCH ()-[*2..]-()");
        assert_cypher_query(&path_query(Some(RelationLength { min: None,    max: Some(4) })), "MATCH ()-[*..4]-()");
        assert_cypher_query(&path_query(Some(RelationLength { min: Some(1), max: Some(3) })), "MATCH ()-[*1..3]-()");
    }

    /// Hits: all 8 AggregateFunction variants, distinct true/false.
    #[test]
    fn complex_all_aggregate_functions() {
        let agg_query = |func: AggregateFunction, distinct: bool| -> Query {
            Query::new()
                .expand(ExpandStep {
                    pattern: Pattern {
                        nodes: vec![NodePattern {
                            variable: Some("n".into()),
                            label: Some("Thing".into()),
                            properties: HashMap::new(),
                        }],
                        relations: vec![],
                        paths: vec![],
                    },
                    optional: false,
                })
                .aggregate(Aggregation {
                    group_by: vec![],
                    aggregates: vec![AggregateItem {
                        function: func,
                        expression: Expression::Variable("n".into()),
                        alias: "r".into(),
                        distinct,
                    }],
                    having: None,
                })
        };

        assert_cypher_query(&agg_query(AggregateFunction::Count,   false), "MATCH (n:Thing) WITH count(n) AS r");
        assert_cypher_query(&agg_query(AggregateFunction::Count,   true),  "MATCH (n:Thing) WITH count(DISTINCT n) AS r");
        assert_cypher_query(&agg_query(AggregateFunction::Sum,     false), "MATCH (n:Thing) WITH sum(n) AS r");
        assert_cypher_query(&agg_query(AggregateFunction::Avg,     false), "MATCH (n:Thing) WITH avg(n) AS r");
        assert_cypher_query(&agg_query(AggregateFunction::Min,     false), "MATCH (n:Thing) WITH min(n) AS r");
        assert_cypher_query(&agg_query(AggregateFunction::Max,     false), "MATCH (n:Thing) WITH max(n) AS r");
        assert_cypher_query(&agg_query(AggregateFunction::Collect, false), "MATCH (n:Thing) WITH collect(n) AS r");
        assert_cypher_query(&agg_query(AggregateFunction::StdDev,  false), "MATCH (n:Thing) WITH stDev(n) AS r");
        assert!(compile(&agg_query(AggregateFunction::Percentile, false).lower()).is_err());
    }

    /// Hits: every PropertyValue literal variant through compile_literal,
    /// including float whole vs fractional, float array mixed, string escaping,
    /// all array types, null, boolean — all wired through Query/lower/compile.
    #[test]
    fn complex_all_literal_types_in_properties() {
        let lit_query = |key: &str, pv: PropertyValue| -> Query {
            Query::new().expand(ExpandStep {
                pattern: Pattern {
                    nodes: vec![NodePattern {
                        variable: Some("n".into()),
                        label: Some("T".into()),
                        properties: HashMap::from([(
                            key.into(),
                            PropertyValueOrParam::Literal(pv),
                        )]),
                    }],
                    relations: vec![],
                    paths: vec![],
                },
                optional: false,
            })
        };

        assert_cypher_query(&lit_query("s",  PropertyValue::String("hi".into())),             r#"MATCH (n:T {s: "hi"})"#);
        assert_cypher_query(&lit_query("s",  PropertyValue::String(r#"say "hi""#.into())),    r#"MATCH (n:T {s: "say \"hi\""})"#);
        assert_cypher_query(&lit_query("i",  PropertyValue::Integer(42)),                      "MATCH (n:T {i: 42})");
        assert_cypher_query(&lit_query("f",  PropertyValue::Float(1.5)),                       "MATCH (n:T {f: 1.5})");
        assert_cypher_query(&lit_query("fw", PropertyValue::Float(3.0)),                       "MATCH (n:T {fw: 3.0})");
        assert_cypher_query(&lit_query("b",  PropertyValue::Boolean(true)),                    "MATCH (n:T {b: true})");
        assert_cypher_query(&lit_query("b",  PropertyValue::Boolean(false)),                   "MATCH (n:T {b: false})");
        assert_cypher_query(&lit_query("sa", PropertyValue::StringArray(vec!["a".into(), "b".into()])),
                              r#"MATCH (n:T {sa: ["a", "b"]})"#);
        assert_cypher_query(&lit_query("ia", PropertyValue::IntegerArray(vec![1, 2])),         "MATCH (n:T {ia: [1, 2]})");
        assert_cypher_query(&lit_query("fa", PropertyValue::FloatArray(vec![1.5, 2.5])),       "MATCH (n:T {fa: [1.5, 2.5]})");
        assert_cypher_query(&lit_query("fw", PropertyValue::FloatArray(vec![1.0, 2.0])),       "MATCH (n:T {fw: [1.0, 2.0]})");
        assert_cypher_query(&lit_query("fm", PropertyValue::FloatArray(vec![1.0, 1.5])),       "MATCH (n:T {fm: [1.0, 1.5]})");
        assert_cypher_query(&lit_query("ba", PropertyValue::BooleanArray(vec![true, false])),  "MATCH (n:T {ba: [true, false]})");
        assert_cypher_query(&lit_query("n",  PropertyValue::Null),                             "MATCH (n:T {n: null})");
    }
}

#[cfg(test)]
mod macro_tests {

    use crate::pattern::*;
    use crate::cypher::compile;

    // ------------------------------------------------------------------ //
    // Helpers
    // ------------------------------------------------------------------ //

    fn normalise(s: &str) -> String {
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Lower the query, compile it, normalise whitespace, and compare.
    fn assert_cypher(query: &Query, expected: &str) {
        let plan = query.lower();
        let compiled = compile(&plan).expect("compile should succeed");
        assert_eq!(normalise(&compiled.cypher), normalise(expected));
    }

    /// Assert the top-level LogicalPlan variant.
    macro_rules! assert_plan {
        ($query:expr, $variant:pat) => {
            assert!(matches!($query.lower(), $variant),
                "expected plan variant {}, got {:?}", stringify!($variant), $query.lower());
        };
    }

    // ================================================================== //
    // MATCH — node patterns
    // ================================================================== //

    #[test]
    fn match_anonymous_node() {
        let q = query!("MATCH () RETURN n");
        assert_cypher(&q, "MATCH () RETURN n");
    }

    #[test]
    fn match_node_variable_only() {
        let q = query!("MATCH (n) RETURN n");
        assert_cypher(&q, "MATCH (n) RETURN n");
    }

    #[test]
    fn match_node_label_only() {
        let q = query!("MATCH (:Person) RETURN n");
        assert_cypher(&q, "MATCH (:Person) RETURN n");
    }

    #[test]
    fn match_node_variable_and_label() {
        let q = query!("MATCH (n:Person) RETURN n");
        assert_cypher(&q, "MATCH (n:Person) RETURN n");
    }

    #[test]
    fn match_node_with_string_literal_prop() {
        let q = query!("MATCH (n:Person {name: \"Alice\"}) RETURN n");
        assert_cypher(&q, r#"MATCH (n:Person {name: "Alice"}) RETURN n"#);
    }

    #[test]
    fn match_node_with_param_prop() {
        let q = query!("MATCH (n:Person {name: $name}) RETURN n")
            .param("name", PropertyValue::String("Alice".into()));
        assert_cypher(&q, "MATCH (n:Person {name: $name}) RETURN n");
        assert_eq!(
            q.parameters().get("name"),
            Some(&PropertyValue::String("Alice".into()))
        );
    }

    #[test]
    fn match_node_with_integer_prop() {
        let q = query!("MATCH (n:Person {age: 30}) RETURN n");
        assert_cypher(&q, "MATCH (n:Person {age: 30}) RETURN n");
    }

    #[test]
    fn match_node_with_boolean_prop() {
        let q = query!("MATCH (n:User {active: true}) RETURN n");
        assert_cypher(&q, "MATCH (n:User {active: true}) RETURN n");
    }

    #[test]
    fn match_node_with_float_prop() {
        let q = query!("MATCH (n:Reading {value: 1.5}) RETURN n");
        assert_cypher(&q, "MATCH (n:Reading {value: 1.5}) RETURN n");
    }

    #[test]
    fn match_node_with_null_prop() {
        let q = query!("MATCH (n:Thing {x: null}) RETURN n");
        assert_cypher(&q, "MATCH (n:Thing {x: null}) RETURN n");
    }

    #[test]
    fn match_node_with_multiple_props() {
        // Property map order is non-deterministic; just verify it compiles
        // and lowers to an Expand with a node that has 2 properties.
        let q = query!("MATCH (n:Person {name: $name, age: 30}) RETURN n")
            .param("name", PropertyValue::String("Alice".into()));
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Expand { pattern, .. } = *input {
                assert_eq!(pattern.nodes[0].properties.len(), 2);
            } else { panic!("expected Expand"); }
        } else { panic!("expected Project"); }
    }

    #[test]
    fn multiple_sequential_match_clauses() {
        // Each MATCH becomes a separate Expand step — lowers to
        // Project { Expand { Expand { Start } } }
        let q = query!("
            MATCH (a:Person)
            MATCH (b:Company)
            RETURN a, b
        ");
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            assert!(matches!(*input, LogicalPlan::Expand { .. }), "expected second Expand");
            if let LogicalPlan::Expand { input: inner, .. } = *input {
                assert!(matches!(*inner, LogicalPlan::Expand { .. }), "expected first Expand");
            }
        } else { panic!("expected Project at top"); }
    }

    // ================================================================== //
    // MATCH — OPTIONAL MATCH
    // ================================================================== //

    #[test]
    fn optional_match_sets_flag() {
        let q = query!("OPTIONAL MATCH (n:Person) RETURN n");
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Expand { optional, .. } = *input {
                assert!(optional, "optional flag should be true");
            } else { panic!("expected Expand"); }
        } else { panic!("expected Project"); }
    }

    #[test]
    fn optional_match_compiles_correctly() {
        let q = query!("OPTIONAL MATCH (n:Person) RETURN n");
        assert_cypher(&q, "OPTIONAL MATCH (n:Person) RETURN n");
    }

    // ================================================================== //
    // MATCH — path patterns
    // ================================================================== //

    #[test]
    fn match_outgoing_relationship() {
        let q = query!("MATCH (a:Person)-[r:KNOWS]->(b:Person) RETURN r");
        assert_cypher(&q, "MATCH (a:Person)-[r:KNOWS]->(b:Person) RETURN r");
        // Direction should be Outgoing
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Expand { pattern, .. } = *input {
                let rel = &pattern.paths[0].segments[0].relation;
                assert_eq!(rel.direction, Direction::Outgoing);
                assert_eq!(rel.label, Some("KNOWS".into()));
            } else { panic!("expected Expand"); }
        } else { panic!("expected Project"); }
    }

    #[test]
    fn match_incoming_relationship() {
        let q = query!("MATCH (a:Person)<-[r:KNOWS]-(b:Person) RETURN r");
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Expand { pattern, .. } = *input {
                let rel = &pattern.paths[0].segments[0].relation;
                assert_eq!(rel.direction, Direction::Incoming);
            } else { panic!("expected Expand"); }
        } else { panic!("expected Project"); }
    }

    #[test]
    fn match_either_direction_relationship() {
        let q = query!("MATCH (a)-[r:KNOWS]-(b) RETURN r");
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Expand { pattern, .. } = *input {
                let rel = &pattern.paths[0].segments[0].relation;
                assert_eq!(rel.direction, Direction::Either);
            } else { panic!("expected Expand"); }
        } else { panic!("expected Project"); }
    }

    #[test]
    fn match_named_path() {
        let q = query!("MATCH p = (a:Person)-[*]-(b:Person) RETURN p");
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Expand { pattern, .. } = *input {
                let path = &pattern.paths[0];
                assert_eq!(path.variable, Some("p".into()));
                let rel = &path.segments[0].relation;
                assert!(rel.length.is_some());
                let len = rel.length.as_ref().unwrap();
                assert!(len.min.is_none() && len.max.is_none());
            } else { panic!("expected Expand"); }
        } else { panic!("expected Project"); }
    }

    #[test]
    fn match_path_bounded_min_max() {
        let q = query!("MATCH p = (a)-[*1..3]-(b) RETURN p");
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Expand { pattern, .. } = *input {
                let len = pattern.paths[0].segments[0].relation.length.as_ref().unwrap();
                assert_eq!(len.min, Some(1));
                assert_eq!(len.max, Some(3));
            } else { panic!("expected Expand"); }
        } else { panic!("expected Project"); }
    }

    #[test]
    fn match_path_bounded_min_only() {
        let q = query!("MATCH p = (a)-[*2..]-(b) RETURN p");
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Expand { pattern, .. } = *input {
                let len = pattern.paths[0].segments[0].relation.length.as_ref().unwrap();
                assert_eq!(len.min, Some(2));
                assert!(len.max.is_none());
            } else { panic!("expected Expand"); }
        } else { panic!("expected Project"); }
    }

    #[test]
    fn match_path_bounded_max_only() {
        let q = query!("MATCH p = (a)-[*..4]-(b) RETURN p");
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Expand { pattern, .. } = *input {
                let len = pattern.paths[0].segments[0].relation.length.as_ref().unwrap();
                assert!(len.min.is_none());
                assert_eq!(len.max, Some(4));
            } else { panic!("expected Expand"); }
        } else { panic!("expected Project"); }
    }

    #[test]
    fn match_relationship_with_variable_only() {
        let q = query!("MATCH (a)-[r]-(b) RETURN r");
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Expand { pattern, .. } = *input {
                let rel = &pattern.paths[0].segments[0].relation;
                assert_eq!(rel.variable, Some("r".into()));
                assert!(rel.label.is_none());
            } else { panic!("expected Expand"); }
        } else { panic!("expected Project"); }
    }

    #[test]
    fn match_anonymous_relationship() {
        let q = query!("MATCH (a:Person)--(b:Person) RETURN a, b");
        // Should produce a path with direction Either, no variable, no label
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Expand { pattern, .. } = *input {
                let rel = &pattern.paths[0].segments[0].relation;
                assert!(rel.variable.is_none());
                assert!(rel.label.is_none());
                assert_eq!(rel.direction, Direction::Either);
            } else { panic!("expected Expand"); }
        } else { panic!("expected Project"); }
    }

    // ================================================================== //
    // WHERE — expression forms
    // ================================================================== //

    #[test]
    fn where_property_equals_param() {
        let q = query!("MATCH (n:Person) WHERE n.name = $name RETURN n")
            .param("name", PropertyValue::String("Alice".into()));
        assert_cypher(&q, "MATCH (n:Person) WHERE (n.name = $name) RETURN n");
    }

    #[test]
    fn where_property_gt_integer() {
        let q = query!("MATCH (n:Person) WHERE n.age > 18 RETURN n");
        assert_cypher(&q, "MATCH (n:Person) WHERE (n.age > 18) RETURN n");
    }

    #[test]
    fn where_property_gte() {
        let q = query!("MATCH (n:Person) WHERE n.age >= 21 RETURN n");
        assert_cypher(&q, "MATCH (n:Person) WHERE (n.age >= 21) RETURN n");
    }

    #[test]
    fn where_property_lt() {
        let q = query!("MATCH (n) WHERE n.score < 100 RETURN n");
        assert_cypher(&q, "MATCH (n) WHERE (n.score < 100) RETURN n");
    }

    #[test]
    fn where_property_lte() {
        let q = query!("MATCH (n) WHERE n.score <= 99 RETURN n");
        assert_cypher(&q, "MATCH (n) WHERE (n.score <= 99) RETURN n");
    }

    #[test]
    fn where_property_neq() {
        let q = query!("MATCH (n) WHERE n.status <> \"deleted\" RETURN n");
        assert_cypher(&q, r#"MATCH (n) WHERE (n.status <> "deleted") RETURN n"#);
    }

    #[test]
    fn where_not() {
        let q = query!("MATCH (n) WHERE NOT n.active RETURN n");
        assert_cypher(&q, "MATCH (n) WHERE NOT (n.active) RETURN n");
    }

    #[test]
    fn where_and() {
        let q = query!("MATCH (n:Person) WHERE n.age > 18 AND n.active = true RETURN n");
        assert_cypher(&q, "MATCH (n:Person) WHERE ((n.age > 18) AND (n.active = true)) RETURN n");
    }

    #[test]
    fn where_or() {
        let q = query!("MATCH (n) WHERE n.role = \"admin\" OR n.role = \"mod\" RETURN n");
        assert_cypher(&q, r#"MATCH (n) WHERE ((n.role = "admin") OR (n.role = "mod")) RETURN n"#);
    }

    #[test]
    fn where_and_or_precedence() {
        // AND binds tighter than OR: a AND b OR c → (a AND b) OR c
        let q = query!("MATCH (n) WHERE n.a = 1 AND n.b = 2 OR n.c = 3 RETURN n");
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Filter { predicate, .. } = *input {
                // Outer expression should be Or
                assert!(matches!(predicate, Expression::Or(..)),
                    "OR should be the outermost operator, got {:?}", predicate);
            } else { panic!("expected Filter"); }
        } else { panic!("expected Project"); }
    }

    #[test]
    fn where_not_binds_tighter_than_and() {
        let q = query!("MATCH (n) WHERE NOT n.a = 1 AND n.b = 2 RETURN n");
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Filter { predicate, .. } = *input {
                // Outer should be And, with Not on the left
                assert!(matches!(predicate, Expression::And(..)),
                    "AND should be outer, got {:?}", predicate);
                if let Expression::And(lhs, _) = predicate {
                    assert!(matches!(*lhs, Expression::Not(..)),
                        "NOT should be left child of AND, got {:?}", lhs);
                }
            } else { panic!("expected Filter"); }
        } else { panic!("expected Project"); }
    }

    #[test]
    fn where_all_list_predicate() {
        let q = query!("
            MATCH p = (a)-[*]-(b)
            WHERE ALL(n IN nodes(p) WHERE n.active = true)
            RETURN p
        ");
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Filter { predicate, .. } = *input {
                assert!(matches!(predicate, Expression::All { .. }),
                    "expected All, got {:?}", predicate);
                if let Expression::All { variable, collection, predicate } = predicate {
                    assert_eq!(variable, "n");
                    assert!(matches!(*collection, Expression::Nodes(_)));
                    assert!(matches!(*predicate, Expression::Eq(..)));
                }
            } else { panic!("expected Filter"); }
        } else { panic!("expected Project"); }
    }

    #[test]
    fn where_any_list_predicate() {
        let q = query!("
            MATCH p = (a)-[*]-(b)
            WHERE ANY(n IN nodes(p) WHERE n.active = true)
            RETURN p
        ");
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Filter { predicate, .. } = *input {
                assert!(matches!(predicate, Expression::Any { .. }));
            } else { panic!("expected Filter"); }
        } else { panic!("expected Project"); }
    }

    #[test]
    fn where_single_list_predicate() {
        let q = query!("
            MATCH p = (a)-[*]-(b)
            WHERE SINGLE(m IN nodes(p) WHERE m = n)
            RETURN p
        ");
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Filter { predicate, .. } = *input {
                assert!(matches!(predicate, Expression::Single { .. }));
            } else { panic!("expected Filter"); }
        } else { panic!("expected Project"); }
    }

    #[test]
    fn where_none_list_predicate() {
        let q = query!("
            MATCH p = (a)-[*]-(b)
            WHERE NONE(n IN nodes(p) WHERE n.deleted = true)
            RETURN p
        ");
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Filter { predicate, .. } = *input {
                assert!(matches!(predicate, Expression::None { .. }));
            } else { panic!("expected Filter"); }
        } else { panic!("expected Project"); }
    }

    #[test]
    fn where_nested_all_and_single() {
        // The canonical shortest-path filter
        let q = query!("
            MATCH p = (start:Person {name: $start})-[*]-(end:Person {name: $end})
            WHERE ALL(n IN nodes(p) WHERE SINGLE(m IN nodes(p) WHERE m = n))
            RETURN p, length(p) AS pathLength
            ORDER BY pathLength
        ")
        .param("start", PropertyValue::String("Alice".into()))
        .param("end",   PropertyValue::String("Bob".into()));

        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Filter { predicate, .. } = *input {
                // Outer: All
                if let Expression::All { predicate: inner, .. } = predicate {
                    // Inner predicate: Single
                    assert!(matches!(*inner, Expression::Single { .. }),
                        "expected Single inside All, got {:?}", inner);
                } else { panic!("expected All"); }
            } else { panic!("expected Filter"); }
        } else { panic!("expected Project"); }
    }

    #[test]
    fn where_nodes_function() {
        let q = query!("MATCH p = (a)-[*]-(b) WHERE length(nodes(p)) > 2 RETURN p");
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Filter { predicate, .. } = *input {
                // Gt(Length(Nodes(p)), 2)
                assert!(matches!(predicate, Expression::Gt(..)));
            } else { panic!("expected Filter"); }
        } else { panic!("expected Project"); }
    }

    #[test]
    fn where_arithmetic_expression() {
        let q = query!("MATCH (n) WHERE n.score + n.bonus > 100 RETURN n");
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Filter { predicate, .. } = *input {
                if let Expression::Gt(lhs, _) = predicate {
                    assert!(matches!(*lhs, Expression::Add(..)));
                } else { panic!("expected Gt"); }
            } else { panic!("expected Filter"); }
        } else { panic!("expected Project"); }
    }

    #[test]
    fn where_function_call() {
        let q = query!("MATCH (n) WHERE toLower(n.name) = \"alice\" RETURN n");
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Filter { predicate, .. } = *input {
                if let Expression::Eq(lhs, _) = predicate {
                    assert!(matches!(*lhs, Expression::Function { .. }));
                } else { panic!("expected Eq"); }
            } else { panic!("expected Filter"); }
        } else { panic!("expected Project"); }
    }

    // ================================================================== //
    // RETURN / WITH — projection forms
    // ================================================================== //

    #[test]
    fn return_single_variable() {
        let q = query!("MATCH (n:Person) RETURN n");
        assert_cypher(&q, "MATCH (n:Person) RETURN n");
    }

    #[test]
    fn return_multiple_variables() {
        let q = query!("MATCH (a:Person) MATCH (b:Company) RETURN a, b");
        assert_cypher(&q, "MATCH (a:Person) MATCH (b:Company) RETURN a, b");
    }

    #[test]
    fn return_with_alias() {
        let q = query!("MATCH (n:Person) RETURN n.age AS years");
        assert_cypher(&q, "MATCH (n:Person) RETURN n.age AS years");
    }

    #[test]
    fn return_mixed_alias_and_bare() {
        let q = query!("MATCH (n:Person) RETURN n, n.age AS years");
        assert_cypher(&q, "MATCH (n:Person) RETURN n, n.age AS years");
    }

    #[test]
    fn return_distinct() {
        let q = query!("MATCH (n:Person) RETURN DISTINCT n");
        let plan = q.lower();
        if let LogicalPlan::Project { projection, .. } = plan {
            assert!(projection.distinct);
        } else { panic!("expected Project"); }
    }

    #[test]
    fn return_with_function_alias() {
        let q = query!("MATCH p = (a)-[*]-(b) RETURN p, length(p) AS pathLength");
        assert_cypher(&q, "MATCH p = (a)-[*]-(b) RETURN p, length(p) AS pathLength");
    }

    #[test]
    fn return_order_by_asc() {
        let q = query!("MATCH (n:Person) RETURN n ORDER BY n.age ASC");
        let plan = q.lower();
        if let LogicalPlan::Project { projection, .. } = plan {
            assert_eq!(projection.order_by.len(), 1);
            assert!(projection.order_by[0].ascending);
        } else { panic!("expected Project"); }
    }

    #[test]
    fn return_order_by_desc() {
        let q = query!("MATCH (n:Person) RETURN n ORDER BY n.age DESC");
        let plan = q.lower();
        if let LogicalPlan::Project { projection, .. } = plan {
            assert!(!projection.order_by[0].ascending);
        } else { panic!("expected Project"); }
    }

    #[test]
    fn return_order_by_default_asc() {
        // ORDER BY without ASC/DESC defaults to ascending
        let q = query!("MATCH (n:Person) RETURN n ORDER BY n.age");
        let plan = q.lower();
        if let LogicalPlan::Project { projection, .. } = plan {
            assert!(projection.order_by[0].ascending);
        } else { panic!("expected Project"); }
    }

    #[test]
    fn return_order_by_multiple_columns() {
        let q = query!("MATCH (n:Person) RETURN n ORDER BY n.age DESC, n.name ASC");
        let plan = q.lower();
        if let LogicalPlan::Project { projection, .. } = plan {
            assert_eq!(projection.order_by.len(), 2);
            assert!(!projection.order_by[0].ascending); // age DESC
            assert!(projection.order_by[1].ascending);  // name ASC
        } else { panic!("expected Project"); }
    }

    // ================================================================== //
    // SKIP / LIMIT
    // ================================================================== //

    #[test]
    fn skip_clause() {
        let q = query!("MATCH (n:Person) RETURN n SKIP 10");
        let plan = q.lower();
        if let LogicalPlan::Paginate { pagination, .. } = plan {
            assert!(pagination.skip.is_some());
            assert!(pagination.limit.is_none());
        } else { panic!("expected Paginate"); }
    }

    #[test]
    fn limit_clause() {
        let q = query!("MATCH (n:Person) RETURN n LIMIT 5");
        let plan = q.lower();
        if let LogicalPlan::Paginate { pagination, .. } = plan {
            assert!(pagination.limit.is_some());
            assert!(pagination.skip.is_none());
        } else { panic!("expected Paginate"); }
    }

    #[test]
    fn skip_then_limit_as_separate_clauses() {
        // SKIP and LIMIT on separate lines produce two Paginate steps
        let q = query!("MATCH (n:Person) RETURN n SKIP 10 LIMIT 5");
        // The outermost plan should be Paginate(limit) wrapping Paginate(skip)
        let plan = q.lower();
        assert!(matches!(plan, LogicalPlan::Paginate { .. }));
    }

    #[test]
    fn skip_with_param() {
        let q = query!("MATCH (n:Person) RETURN n SKIP $offset")
            .param("offset", PropertyValue::Integer(20));
        let plan = q.lower();
        if let LogicalPlan::Paginate { pagination, .. } = plan {
            assert!(matches!(pagination.skip, Some(Expression::Parameter(_))));
        } else { panic!("expected Paginate"); }
    }

    // ================================================================== //
    // CREATE
    // ================================================================== //

    #[test]
    fn create_bare_node() {
        let q = query!("CREATE (n:Person)");
        assert_plan!(q, LogicalPlan::Create { .. });
    }

    #[test]
    fn create_node_with_props() {
        let q = query!("CREATE (n:Person {name: $name, age: 30})")
            .param("name", PropertyValue::String("Alice".into()));
        let plan = q.lower();
        if let LogicalPlan::Create { pattern, .. } = plan {
            assert_eq!(pattern.nodes[0].properties.len(), 2);
        } else { panic!("expected Create"); }
    }

    #[test]
    fn create_path() {
        let q = query!("CREATE (a:Person)-[r:KNOWS]->(b:Person)");
        let plan = q.lower();
        if let LogicalPlan::Create { pattern, .. } = plan {
            assert!(!pattern.paths.is_empty());
            let seg = &pattern.paths[0].segments[0];
            assert_eq!(seg.relation.label, Some("KNOWS".into()));
            assert_eq!(seg.relation.direction, Direction::Outgoing);
        } else { panic!("expected Create"); }
    }

    // ================================================================== //
    // MERGE
    // ================================================================== //

    #[test]
    fn merge_node_no_on_clauses() {
        let q = query!("MERGE (n:Person {name: $name})")
            .param("name", PropertyValue::String("Alice".into()));
        let plan = q.lower();
        if let LogicalPlan::Merge { on_create, on_match, .. } = plan {
            assert!(on_create.is_empty());
            assert!(on_match.is_empty());
        } else { panic!("expected Merge"); }
    }

    #[test]
    fn merge_with_on_create_set() {
        let q = query!("
            MERGE (n:Person {name: $name})
            ON CREATE SET n.created = true
        ")
        .param("name", PropertyValue::String("Alice".into()));
        let plan = q.lower();
        if let LogicalPlan::Merge { on_create, on_match, .. } = plan {
            assert_eq!(on_create.len(), 1);
            assert!(on_match.is_empty());
            assert!(matches!(on_create[0], SetOperation::Property { .. }));
        } else { panic!("expected Merge"); }
    }

    #[test]
    fn merge_with_on_match_set() {
        let q = query!("
            MERGE (n:Person {name: $name})
            ON MATCH SET n.updated = true
        ")
        .param("name", PropertyValue::String("Bob".into()));
        let plan = q.lower();
        if let LogicalPlan::Merge { on_create, on_match, .. } = plan {
            assert!(on_create.is_empty());
            assert_eq!(on_match.len(), 1);
        } else { panic!("expected Merge"); }
    }

    #[test]
    fn merge_with_both_on_clauses() {
        let q = query!("
            MERGE (n:Person {name: $name})
            ON CREATE SET n.created = true
            ON MATCH SET n.updated = true, n:Seen
        ")
        .param("name", PropertyValue::String("Carol".into()));
        let plan = q.lower();
        if let LogicalPlan::Merge { on_create, on_match, .. } = plan {
            assert_eq!(on_create.len(), 1);
            assert_eq!(on_match.len(), 2);
            assert!(matches!(on_match[1], SetOperation::Label { .. }));
        } else { panic!("expected Merge"); }
    }

    // ================================================================== //
    // SET
    // ================================================================== //

    #[test]
    fn set_property() {
        let q = query!("MATCH (n:Person) SET n.age = 30");
        let plan = q.lower();
        if let LogicalPlan::Set { operations, .. } = plan {
            assert_eq!(operations.len(), 1);
            assert!(matches!(operations[0], SetOperation::Property { .. }));
        } else { panic!("expected Set"); }
    }

    #[test]
    fn set_label() {
        let q = query!("MATCH (n:Person) SET n:Verified");
        let plan = q.lower();
        if let LogicalPlan::Set { operations, .. } = plan {
            assert_eq!(operations.len(), 1);
            if let SetOperation::Label { variable, label } = &operations[0] {
                assert_eq!(variable, "n");
                assert_eq!(label, "Verified");
            } else { panic!("expected Label operation"); }
        } else { panic!("expected Set"); }
    }

    #[test]
    fn set_multiple_operations() {
        let q = query!("MATCH (n:Person) SET n.age = 30, n:Adult, n.active = true");
        let plan = q.lower();
        if let LogicalPlan::Set { operations, .. } = plan {
            assert_eq!(operations.len(), 3);
        } else { panic!("expected Set"); }
    }

    #[test]
    fn set_with_expression_value() {
        let q = query!("MATCH (n) SET n.total = n.price + n.tax");
        let plan = q.lower();
        if let LogicalPlan::Set { operations, .. } = plan {
            if let SetOperation::Property { value, .. } = &operations[0] {
                assert!(matches!(value, Expression::Add(..)));
            } else { panic!("expected Property operation"); }
        } else { panic!("expected Set"); }
    }

    // ================================================================== //
    // DELETE / DETACH DELETE
    // ================================================================== //

    #[test]
    fn delete_single_variable() {
        let q = query!("MATCH (n:Person) DELETE n");
        let plan = q.lower();
        if let LogicalPlan::Delete { variables, detach, .. } = plan {
            assert_eq!(variables, vec!["n".to_string()]);
            assert!(!detach);
        } else { panic!("expected Delete"); }
    }

    #[test]
    fn delete_multiple_variables() {
        let q = query!("MATCH (a)-[r]-(b) DELETE a, r, b");
        let plan = q.lower();
        if let LogicalPlan::Delete { variables, detach, .. } = plan {
            assert_eq!(variables.len(), 3);
            assert!(!detach);
        } else { panic!("expected Delete"); }
    }

    #[test]
    fn detach_delete() {
        let q = query!("MATCH (n:Person) DETACH DELETE n");
        let plan = q.lower();
        if let LogicalPlan::Delete { detach, .. } = plan {
            assert!(detach);
        } else { panic!("expected Delete"); }
    }

    // ================================================================== //
    // Complex multi-clause queries
    // ================================================================== //

    #[test]
    fn full_shortest_path_query() {
        let q = query!("
            MATCH (start:Person {name: $start})
            MATCH (end:Person {name: $end})
            MATCH p = (start)-[*]-(end)
            WHERE ALL(n IN nodes(p) WHERE SINGLE(m IN nodes(p) WHERE m = n))
            RETURN p, length(p) AS pathLength
            ORDER BY pathLength
        ")
        .param("start", PropertyValue::String("Alice".into()))
        .param("end",   PropertyValue::String("Bob".into()));

        assert_cypher(
            &q,
            "MATCH (start:Person {name: $start}) \
             MATCH (end:Person {name: $end}) \
             MATCH p = (start)-[*]-(end) \
             WHERE all(n IN nodes(p) WHERE single(m IN nodes(p) WHERE (m = n))) \
             RETURN p, length(p) AS pathLength \
             ORDER BY pathLength",
        );
    }

    #[test]
    fn match_filter_return_with_skip_limit() {
        let q = query!("
            MATCH (n:Person)
            WHERE n.age >= 18 AND n.active = true
            RETURN n, n.age AS years
            ORDER BY years DESC
            SKIP 10
            LIMIT 5
        ");

        // Verify nesting depth: Paginate(Paginate(Project(Filter(Expand(Start)))))
        let plan = q.lower();
        assert!(matches!(plan, LogicalPlan::Paginate { .. }));
        if let LogicalPlan::Paginate { input, .. } = plan {
            assert!(matches!(*input, LogicalPlan::Paginate { .. }));
            if let LogicalPlan::Paginate { input, .. } = *input {
                assert!(matches!(*input, LogicalPlan::Project { .. }));
                if let LogicalPlan::Project { input, projection, .. } = *input {
                    assert!(projection.order_by[0].ascending == false);
                    assert!(matches!(*input, LogicalPlan::Filter { .. }));
                }
            }
        }
    }

    #[test]
    fn create_then_match_then_return() {
        let q = query!("
            CREATE (n:Person {name: $name})
            MATCH (n:Person)
            RETURN n
        ")
        .param("name", PropertyValue::String("Alice".into()));

        // Plan: Project { Expand { Create { Start } } }
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            assert!(matches!(*input, LogicalPlan::Expand { .. }));
            if let LogicalPlan::Expand { input, .. } = *input {
                assert!(matches!(*input, LogicalPlan::Create { .. }));
            }
        } else { panic!("expected Project"); }
    }

    #[test]
    fn merge_then_set_then_return() {
        let q = query!("
            MERGE (n:Person {name: $name})
            ON CREATE SET n.created = true
            ON MATCH SET n.updated = true
            SET n:Verified
            RETURN n
        ")
        .param("name", PropertyValue::String("Dan".into()));

        // Plan: Project { Set { Merge { Start } } }
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            assert!(matches!(*input, LogicalPlan::Set { .. }));
            if let LogicalPlan::Set { input, operations, .. } = *input {
                assert_eq!(operations.len(), 1);
                assert!(matches!(*input, LogicalPlan::Merge { .. }));
            }
        } else { panic!("expected Project"); }
    }

    #[test]
    fn match_with_relationship_props_and_where() {
        let q = query!("
            MATCH (a:Person)-[r:KNOWS {since: 2020}]->(b:Person)
            WHERE r.weight > 0.5
            RETURN a, b, r
        ");
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Filter { input, .. } = *input {
                if let LogicalPlan::Expand { pattern, .. } = *input {
                    let rel = &pattern.paths[0].segments[0].relation;
                    assert_eq!(rel.properties.len(), 1);
                    assert!(rel.properties.contains_key("since"));
                } else { panic!("expected Expand"); }
            } else { panic!("expected Filter"); }
        } else { panic!("expected Project"); }
    }

    #[test]
    fn case_insensitive_keywords() {
        // lowercase keywords should parse identically to uppercase
        let q_upper = query!("MATCH (n:Person) WHERE n.age > 18 RETURN n");
        let q_lower = query!("match (n:Person) where n.age > 18 return n");

        assert_cypher(&q_upper, "MATCH (n:Person) WHERE (n.age > 18) RETURN n");
        assert_cypher(&q_lower, "MATCH (n:Person) WHERE (n.age > 18) RETURN n");
    }

    #[test]
    fn params_are_independent_of_query_structure() {
        // .param() is a separate operation and does not affect lowering
        let q = query!("MATCH (n:Person {name: $name}) RETURN n");
        assert!(q.parameters().is_empty()); // before binding

        let q = q.param("name", PropertyValue::String("Alice".into()));
        assert_eq!(
            q.parameters().get("name"),
            Some(&PropertyValue::String("Alice".into()))
        );

        // The compiled Cypher is the same regardless of whether params are bound
        assert_cypher(&q, "MATCH (n:Person {name: $name}) RETURN n");
    }

    #[test]
    fn with_clause_treated_as_return() {
        // WITH produces a Project step just like RETURN
        let q = query!("MATCH (n:Person) WITH n MATCH (n)-[r:KNOWS]->(m) RETURN m");
        let plan = q.lower();
        // Plan: Project { Expand { Project { Expand { Start } } } }
        // The WITH produces a Project, and the second MATCH wraps it
        assert!(matches!(plan, LogicalPlan::Project { .. }));
    }

    #[test]
    fn deeply_nested_boolean_expression() {
        let q = query!("
            MATCH (n:Person)
            WHERE (n.age > 18 AND n.active = true) OR (n.role = \"admin\" AND NOT n.suspended = true)
            RETURN n
        ");
        let plan = q.lower();
        if let LogicalPlan::Project { input, .. } = plan {
            if let LogicalPlan::Filter { predicate, .. } = *input {
                // Top level: Or
                assert!(matches!(predicate, Expression::Or(..)));
                if let Expression::Or(lhs, rhs) = predicate {
                    assert!(matches!(*lhs, Expression::And(..)));
                    assert!(matches!(*rhs, Expression::And(..)));
                }
            } else { panic!("expected Filter"); }
        } else { panic!("expected Project"); }
    }
}