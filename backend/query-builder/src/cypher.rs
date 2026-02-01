use crate::*;
use std::fmt::Write;
use std::collections::HashMap;

/// Converts a Query into a Cypher string
pub(crate) fn to_cypher(query: &Query) -> String {
    let mut s = String::new();

    for clause in &query.clauses {
        match clause {
            QueryClause::Match(block) => write!(s, "MATCH {}", render_match_block(block)).unwrap(),
            QueryClause::OptionalMatch(block) => write!(s, "OPTIONAL MATCH {}", render_match_block(block)).unwrap(),
            QueryClause::With(with) => write!(s, "WITH {}", render_with_clause(with)).unwrap(),
            QueryClause::Set(set) => write!(s, "SET {}", render_set_clause(set)).unwrap(),
            QueryClause::Return(ret) => write!(s, "RETURN {}", render_return_clause(ret)).unwrap(),
        }
        s.push(' ');
    }

    s.trim().to_string()
}

// -----------------------------------------------------------------------------
// MATCH BLOCK
// -----------------------------------------------------------------------------

fn render_match_block(block: &MatchBlock) -> String {
    let mut s = block.patterns.iter()
        .map(render_match_pattern)
        .collect::<Vec<_>>()
        .join(", ");

    if let Some(where_clause) = &block.where_clause {
        write!(s, " WHERE {}", render_expression(&where_clause.expression)).unwrap();
    }

    s
}

fn render_match_pattern(pattern: &MatchPattern) -> String {
    match pattern {
        MatchPattern::Node(n) => render_node_pattern(n),
        MatchPattern::Relation(r) => render_relation_pattern_full(r),
        MatchPattern::Path(p) => render_path_pattern(p),
    }
}

fn render_node_pattern(node: &NodePattern) -> String {
    let mut s = String::new();
    s.push('(');
    if let Some(var) = &node.variable { write!(s, "{}", var).unwrap(); }
    if let Some(label) = &node.label { write!(s, ":{}", label).unwrap(); }
    if !node.properties.is_empty() {
        write!(s, " {}", render_properties(&node.properties)).unwrap();
    }
    s.push(')');
    s
}

// Full relation pattern for MATCH clause: includes nodes
fn render_relation_pattern_full(rel: &RelationPattern) -> String {
    let mut s = String::new();
    s.push('(');
    if let Some(from) = &rel.from { write!(s, "{}", from).unwrap(); }
    s.push(')');
    s.push_str(match rel.direction { Direction::Outgoing => "-", Direction::Incoming => "<-", Direction::Either => "-" });
    s.push('[');
    if let Some(var) = &rel.variable { write!(s, "{}", var).unwrap(); }
    if let Some(label) = &rel.label { write!(s, ":{}", label).unwrap(); }
    if !rel.properties.is_empty() {
        write!(s, " {}", render_properties(&rel.properties)).unwrap();
    }
    s.push(']');
    s.push_str(match rel.direction { Direction::Outgoing => "->", Direction::Incoming => "-", Direction::Either => "-" });
    s.push('(');
    if let Some(to) = &rel.to { write!(s, "{}", to).unwrap(); }
    s.push(')');
    s
}

// Relation pattern for paths: only renders the relation itself (nodes rendered separately)
fn render_relation_pattern(rel: &RelationPattern) -> String {
    let mut s = String::new();
    s.push_str(match rel.direction { Direction::Outgoing => "-", Direction::Incoming => "<-", Direction::Either => "-" });
    s.push('[');
    if let Some(var) = &rel.variable { write!(s, "{}", var).unwrap(); }
    if let Some(label) = &rel.label { write!(s, ":{}", label).unwrap(); }
    if !rel.properties.is_empty() {
        write!(s, " {}", render_properties(&rel.properties)).unwrap();
    }
    s.push(']');
    s.push_str(match rel.direction { Direction::Outgoing => "->", Direction::Incoming => "-", Direction::Either => "-" });
    s
}

fn render_path_pattern(path: &PathPattern) -> String {
    if path.segments.is_empty() {
        return String::new();
    }

    let mut s = render_node_pattern(&path.segments[0].from);

    for seg in &path.segments {
        s.push_str(&render_relation_pattern(&seg.relation));
        s.push_str(&render_node_pattern(&seg.to));
    }

    s
}

// -----------------------------------------------------------------------------
// EXPRESSIONS
// -----------------------------------------------------------------------------

fn render_expression(expr: &Expression) -> String {
    match expr {
        Expression::Variable(v) => v.clone(),
        Expression::Property { variable, property } => format!("{}.{}", variable, property),
        Expression::Literal(l) => render_literal(l),
        Expression::Parameter(name) => format!("${}", name),
        Expression::Add(a, b) => format!("({} + {})", render_expression(a), render_expression(b)),
        Expression::Sub(a, b) => format!("({} - {})", render_expression(a), render_expression(b)),
        Expression::Mul(a, b) => format!("({} * {})", render_expression(a), render_expression(b)),
        Expression::Div(a, b) => format!("({} / {})", render_expression(a), render_expression(b)),
        Expression::Eq(a, b) => format!("{} = {}", render_expression(a), render_expression(b)),
        Expression::Neq(a, b) => format!("{} <> {}", render_expression(a), render_expression(b)),
        Expression::Lt(a, b) => format!("{} < {}", render_expression(a), render_expression(b)),
        Expression::Lte(a, b) => format!("{} <= {}", render_expression(a), render_expression(b)),
        Expression::Gt(a, b) => format!("{} > {}", render_expression(a), render_expression(b)),
        Expression::Gte(a, b) => format!("{} >= {}", render_expression(a), render_expression(b)),
        Expression::And(a, b) => format!("({} AND {})", render_expression(a), render_expression(b)),
        Expression::Or(a, b) => format!("({} OR {})", render_expression(a), render_expression(b)),
        Expression::Not(a) => format!("NOT {}", render_expression(a)),
        Expression::Nodes(e) => format!("nodes({})", render_expression(e)),
        Expression::Length(e) => format!("length({})", render_expression(e)),
        Expression::All { variable, collection, predicate } =>
            format!("ALL({} IN {} WHERE {})", variable, render_expression(collection), render_expression(predicate)),
        Expression::Any { variable, collection, predicate } =>
            format!("ANY({} IN {} WHERE {})", variable, render_expression(collection), render_expression(predicate)),
        Expression::Single { variable, collection, predicate } =>
            format!("SINGLE({} IN {} WHERE {})", variable, render_expression(collection), render_expression(predicate)),
        Expression::None { variable, collection, predicate } =>
            format!("NONE({} IN {} WHERE {})", variable, render_expression(collection), render_expression(predicate)),
        Expression::Count(e) => format!("COUNT({})", render_expression(e)),
        Expression::Collect(e) => format!("COLLECT({})", render_expression(e)),
        Expression::Function { name, args } =>
            format!("{}({})", name, args.iter().map(render_expression).collect::<Vec<_>>().join(", ")),
    }
}

fn render_literal(l: &PropertyValueOrParam) -> String {
    match l {
        PropertyValueOrParam::Literal(v) => match v {
            PropertyValue::String(s) => format!("'{}'", s),
            PropertyValue::Integer(i) => i.to_string(),
            PropertyValue::Float(f) => f.to_string(),
            PropertyValue::Boolean(b) => b.to_string(),
            PropertyValue::Null => "NULL".into(),
            PropertyValue::StringArray(arr) => format!("[{}]", arr.iter().map(|s| format!("'{}'", s)).collect::<Vec<_>>().join(", ")),
            PropertyValue::IntegerArray(arr) => format!("[{}]", arr.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(", ")),
            PropertyValue::FloatArray(arr) => format!("[{}]", arr.iter().map(|f| f.to_string()).collect::<Vec<_>>().join(", ")),
            PropertyValue::BooleanArray(arr) => format!("[{}]", arr.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(", ")),
        },
        PropertyValueOrParam::Parameter(name) => format!("${}", name),
    }
}

// -----------------------------------------------------------------------------
// PROPERTIES
// -----------------------------------------------------------------------------

fn render_properties(props: &HashMap<String, PropertyValueOrParam>) -> String {
    let pairs = props.iter()
        .map(|(k, v)| format!("{}: {}", k, render_literal(v)))
        .collect::<Vec<_>>()
        .join(", ");
    format!("{{{}}}", pairs)
}

// -----------------------------------------------------------------------------
// RETURN / WITH / SET
// -----------------------------------------------------------------------------

fn render_return_clause(ret: &ReturnClause) -> String {
    let mut s = ret.items.iter()
        .map(|item| {
            if let Some(alias) = &item.alias {
                format!("{} AS {}", render_expression(&item.expression), alias)
            } else {
                render_expression(&item.expression)
            }
        })
        .collect::<Vec<_>>()
        .join(", ");

    if ret.distinct {
        s = format!("DISTINCT {}", s);
    }

    if !ret.order_by.is_empty() {
        let orders = ret.order_by.iter()
            .map(|o| format!("{} {}", render_expression(&o.expression), if o.ascending { "ASC" } else { "DESC" }))
            .collect::<Vec<_>>()
            .join(", ");
        write!(s, " ORDER BY {}", orders).unwrap();
    }

    s
}

fn render_with_clause(with: &WithClause) -> String {
    let mut s = with.items.iter()
        .map(|item| format!("{} AS {}", render_expression(&item.expression), item.alias))
        .collect::<Vec<_>>()
        .join(", ");

    if with.distinct {
        s = format!("DISTINCT {}", s);
    }

    if let Some(where_clause) = &with.where_clause {
        write!(s, " WHERE {}", render_expression(&where_clause.expression)).unwrap();
    }

    s
}

fn render_set_clause(set: &SetClause) -> String {
    set.operations.iter()
        .map(|op| match op {
            SetOperation::Property { variable, property, value } =>
                format!("{}.{} = {}", variable, property, render_expression(value)),
            SetOperation::Label { variable, label } =>
                format!("{}.{} = {}", variable, label, label),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn node(var: &str, label: &str) -> NodePattern {
        NodePattern {
            variable: Some(var.into()),
            label: Some(label.into()),
            properties: HashMap::new(),
        }
    }

    fn property_expr(var: &str, prop: &str) -> Expression {
        Expression::Property { variable: var.into(), property: prop.into() }
    }

    #[test]
    fn simple_match_where_return() {
        let match_block = MatchBlock {
            patterns: vec![MatchPattern::Node(node("n", "Person"))],
            where_clause: Some(WhereClause {
                expression: Expression::Gt(
                    Box::new(property_expr("n", "age")),
                    Box::new(Expression::Parameter("min_age".into()))
                )
            }),
        };

        let return_clause = ReturnClause {
            items: vec![ReturnItem {
                expression: property_expr("n", "name"),
                alias: Some("name".into()),
            }],
            distinct: false,
            order_by: vec![],
        };

        let query = Query::new()
            .param("min_age", PropertyValue::Integer(18))
            .r#match(match_block)
            .r#return(return_clause);

        let cypher = to_cypher(&query);
        assert_eq!(
            cypher,
            "MATCH (n:Person) WHERE n.age > $min_age RETURN n.name AS name"
        );
    }

    #[test]
    fn match_with_relation_return() {
        let r = RelationPattern {
            from: Some("a".into()),
            to: Some("b".into()),
            variable: Some("rel".into()),
            label: Some("KNOWS".into()),
            direction: Direction::Outgoing,
            properties: HashMap::new(),
            length: None,
        };

        let match_block = MatchBlock {
            patterns: vec![MatchPattern::Relation(r)],
            where_clause: None,
        };

        let return_clause = ReturnClause {
            items: vec![ReturnItem { expression: property_expr("a", "name"), alias: Some("friend".into()) }],
            distinct: false,
            order_by: vec![],
        };

        let query = Query::new().r#match(match_block).r#return(return_clause);
        let cypher = to_cypher(&query);

        assert_eq!(
            cypher,
            "MATCH (a)-[rel:KNOWS]->(b) RETURN a.name AS friend"
        );
    }

    #[test]
    fn match_path_with_where_and_return() {
        let segment = PathSegmentPattern {
            from: node("x", "A"),
            relation: RelationPattern {
                from: Some("x".into()),
                to: Some("y".into()),
                variable: Some("r".into()),
                label: Some("LINK".into()),
                direction: Direction::Either,
                properties: HashMap::new(),
                length: None,
            },
            to: node("y", "B"),
        };
        let path = PathPattern { variable: Some("p".into()), segments: vec![segment] };

        let match_block = MatchBlock {
            patterns: vec![MatchPattern::Path(path)],
            where_clause: Some(WhereClause {
                expression: Expression::Eq(
                    Box::new(property_expr("x", "value")),
                    Box::new(Expression::Literal(PropertyValueOrParam::Literal(PropertyValue::Integer(10))))
                )
            }),
        };

        let return_clause = ReturnClause {
            items: vec![ReturnItem { expression: property_expr("y", "name"), alias: None }],
            distinct: false,
            order_by: vec![],
        };

        let query = Query::new().r#match(match_block).r#return(return_clause);
        let cypher = to_cypher(&query);

        assert_eq!(
            cypher,
            "MATCH (x:A)-[r:LINK]-(y:B) WHERE x.value = 10 RETURN y.name"
        );
    }

    #[test]
    fn optional_match_with_clause_return() {
        let opt_block = MatchBlock {
            patterns: vec![MatchPattern::Node(node("m", "Movie"))],
            where_clause: Some(WhereClause {
                expression: Expression::Eq(
                    Box::new(property_expr("m", "released")),
                    Box::new(Expression::Literal(PropertyValueOrParam::Literal(PropertyValue::Integer(1999))))
                )
            }),
        };

        let with_clause = WithClause {
            items: vec![WithItem { expression: Expression::Variable("m".into()), alias: "movie".into() }],
            where_clause: None,
            distinct: true,
        };

        let return_clause = ReturnClause {
            items: vec![ReturnItem { expression: Expression::Variable("movie".into()), alias: None }],
            distinct: false,
            order_by: vec![],
        };

        let query = Query::new()
            .optional_match(opt_block)
            .with(with_clause)
            .r#return(return_clause);

        let cypher = to_cypher(&query);

        assert_eq!(
            cypher,
            "OPTIONAL MATCH (m:Movie) WHERE m.released = 1999 WITH DISTINCT m AS movie RETURN movie"
        );
    }

    #[test]
    fn set_clause_full_query() {
        let set_clause = SetClause {
            operations: vec![
                SetOperation::Property {
                    variable: "n".into(),
                    property: "age".into(),
                    value: Expression::Literal(PropertyValueOrParam::Literal(PropertyValue::Integer(30))),
                },
                SetOperation::Label {
                    variable: "n".into(),
                    label: "Adult".into(),
                },
            ],
        };

        let match_block = MatchBlock {
            patterns: vec![MatchPattern::Node(node("n", "Person"))],
            where_clause: None,
        };

        let return_clause = ReturnClause {
            items: vec![ReturnItem { expression: property_expr("n", "age"), alias: None }],
            distinct: false,
            order_by: vec![],
        };

        let query = Query::new()
            .r#match(match_block)
            .set(set_clause)
            .r#return(return_clause);

        let cypher = to_cypher(&query);

        assert_eq!(
            cypher,
            "MATCH (n:Person) SET n.age = 30, n.Adult = Adult RETURN n.age"
        );
    }

    #[test]
    fn return_with_functions_and_order() {
        let match_block = MatchBlock { patterns: vec![MatchPattern::Node(node("n", "Person"))], where_clause: None };

        let return_clause = ReturnClause {
            items: vec![
                ReturnItem {
                    expression: Expression::Collect(Box::new(Expression::Function {
                        name: "upper".into(),
                        args: vec![property_expr("n", "name")],
                    })),
                    alias: Some("names".into()),
                },
                ReturnItem { expression: property_expr("n", "age"), alias: None }
            ],
            distinct: true,
            order_by: vec![OrderBy { expression: property_expr("n", "age"), ascending: false }]
        };

        let query = Query::new().r#match(match_block).r#return(return_clause);

        let cypher = to_cypher(&query);
        assert_eq!(
            cypher,
            "MATCH (n:Person) RETURN DISTINCT COLLECT(upper(n.name)) AS names, n.age ORDER BY n.age DESC"
        );
    }

    #[test]
    fn complex_full_query() {
        // MATCH, OPTIONAL MATCH, WHERE, SET, WITH, RETURN
        let match_block = MatchBlock {
            patterns: vec![MatchPattern::Node(node("n", "Person"))],
            where_clause: Some(WhereClause { expression: Expression::Gt(Box::new(property_expr("n","age")), Box::new(Expression::Parameter("min_age".into()))) })
        };

        let opt_block = MatchBlock {
            patterns: vec![MatchPattern::Node(node("m", "Movie"))],
            where_clause: None
        };

        let set_clause = SetClause {
            operations: vec![SetOperation::Property {
                variable: "n".into(),
                property: "seen".into(),
                value: Expression::Literal(PropertyValueOrParam::Literal(PropertyValue::Boolean(true))),
            }]
        };

        let with_clause = WithClause {
            items: vec![WithItem { expression: Expression::Variable("n".into()), alias: "person".into() }],
            where_clause: None,
            distinct: false
        };

        let return_clause = ReturnClause {
            items: vec![
                ReturnItem { expression: property_expr("person","name"), alias: Some("nm".into()) },
                ReturnItem { expression: property_expr("m","title"), alias: None }
            ],
            distinct: false,
            order_by: vec![]
        };

        let query = Query::new()
            .param("min_age", PropertyValue::Integer(18))
            .r#match(match_block)
            .optional_match(opt_block)
            .set(set_clause)
            .with(with_clause)
            .r#return(return_clause);

        let cypher = to_cypher(&query);
        assert_eq!(
            cypher,
            "MATCH (n:Person) WHERE n.age > $min_age OPTIONAL MATCH (m:Movie) SET n.seen = true WITH n AS person RETURN person.name AS nm, m.title"
        );
    }
}
