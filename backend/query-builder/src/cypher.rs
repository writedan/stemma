//! Prints a [`Statement`] back to Cypher text (feature `cypher`).
//!
//! The AST is faithful (case preserved, clauses in source order), so this is
//! close to a plain traversal. What it normalizes:
//!
//! * keywords are upper-case, spacing is uniform, strings use single quotes;
//! * names are quoted only when they must be (see
//!   [`quote_ident`](crate::parser::lexer::quote_ident));
//! * parentheses are re-derived from operator precedence, because the AST has
//!   no parenthesis node. Only what is needed is emitted, with one deliberate
//!   exception: the operands of `IN`, `STARTS WITH`, `ENDS WITH`, `CONTAINS`
//!   and `IS NULL` are parenthesized unless they are atoms. Dialects disagree
//!   about how tightly those operators bind relative to arithmetic and
//!   unary minus, so `(a + 1) IN $xs` is emitted rather than relying on the
//!   database to agree with us.
//!
//! The guarantee (tested over every operator pair): parsing the printed text
//! gives the same tree, ignoring spans.

use crate::ast::{
    BinaryOp, Clause, Direction, Expr, ExprKind, Len, Literal, NodePattern, PathPattern,
    Projection, PropEntry, RelPattern, Statement, UnaryOp,
};
use crate::parser::lexer::{quote_ident, quote_name};
use crate::query::Query;

/// Prints `stmt` as a single line of Cypher.
pub fn print(stmt: &Statement) -> String {
    stmt.clauses.iter().map(clause).collect::<Vec<_>>().join(" ")
}

impl Query {
    /// This query as Cypher text (parameters are left as `$name`).
    pub fn to_cypher(&self) -> String {
        print(self.statement())
    }
}

// ====================================================================== //
// Clauses and patterns
// ====================================================================== //

fn clause(c: &Clause) -> String {
    match c {
        Clause::Match(m) => {
            let mut s = String::from(if m.optional {
                "OPTIONAL MATCH "
            } else {
                "MATCH "
            });
            s += &patterns(&m.patterns);
            if let Some(p) = &m.predicate {
                s += " WHERE ";
                s += &expr(p, 0);
            }
            s
        }
        Clause::Unwind(u) => format!("UNWIND {} AS {}", expr(&u.expr, 0), quote_ident(&u.var.name)),
        Clause::With(p) => projection("WITH", p),
        Clause::Return(p) => projection("RETURN", p),
        Clause::Create(cr) => format!("CREATE {}", patterns(&cr.patterns)),
        Clause::Merge(m) => format!("MERGE {}", path(&m.pattern)),
        Clause::Set(s) => {
            let items = s
                .items
                .iter()
                .map(|i| {
                    format!(
                        "{}.{} = {}",
                        quote_ident(&i.target.name),
                        quote_name(&i.property.name),
                        expr(&i.value, 0)
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!("SET {items}")
        }
        Clause::Delete(d) => format!(
            "{}DELETE {}",
            if d.detach { "DETACH " } else { "" },
            d.targets
                .iter()
                .map(|t| quote_ident(&t.name))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Clause::Lock(l) => format!(
            "SET {}",
            l.targets
                .iter()
                .map(|t| format!("{}._lk = 0", quote_ident(&t.name)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn projection(keyword: &str, p: &Projection) -> String {
    let mut parts: Vec<String> = Vec::new();
    if p.star {
        parts.push("*".to_string());
    }
    for it in &p.items {
        let mut t = expr(&it.expr, 0);
        if let Some(a) = &it.alias {
            t += " AS ";
            t += &quote_name(&a.name);
        }
        parts.push(t);
    }

    let mut s = keyword.to_string();
    if p.distinct {
        s += " DISTINCT";
    }
    s.push(' ');
    s += &parts.join(", ");
    if !p.order_by.is_empty() {
        s += " ORDER BY ";
        s += &p
            .order_by
            .iter()
            .map(|o| {
                format!(
                    "{}{}",
                    expr(&o.expr, 0),
                    if o.ascending { "" } else { " DESC" }
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
    }
    if let Some(e) = &p.skip {
        s += " SKIP ";
        s += &expr(e, 0);
    }
    if let Some(e) = &p.limit {
        s += " LIMIT ";
        s += &expr(e, 0);
    }
    if let Some(e) = &p.predicate {
        s += " WHERE ";
        s += &expr(e, 0);
    }
    s
}

fn patterns(ps: &[PathPattern]) -> String {
    ps.iter().map(path).collect::<Vec<_>>().join(", ")
}

fn path(p: &PathPattern) -> String {
    let mut s = String::new();
    if let Some(v) = &p.var {
        s += &quote_ident(&v.name);
        s += " = ";
    }
    s += &node(&p.start);
    for h in &p.hops {
        s += &rel(&h.rel);
        s += &node(&h.node);
    }
    s
}

fn node(n: &NodePattern) -> String {
    let mut s = String::from("(");
    if let Some(v) = &n.var {
        s += &quote_ident(&v.name);
    }
    for l in &n.labels {
        s.push(':');
        s += &quote_name(&l.name);
    }
    if !n.props.is_empty() {
        if n.var.is_some() || !n.labels.is_empty() {
            s.push(' ');
        }
        s += &props(&n.props);
    }
    s.push(')');
    s
}

fn props(ps: &[PropEntry]) -> String {
    let inner = ps
        .iter()
        .map(|p| format!("{}: {}", quote_name(&p.key.name), expr(&p.value, 0)))
        .collect::<Vec<_>>()
        .join(", ");
    format!("{{{inner}}}")
}

fn rel(r: &RelPattern) -> String {
    let mut inner = String::new();
    if let Some(v) = &r.var {
        inner += &quote_ident(&v.name);
    }
    if !r.types.is_empty() {
        inner.push(':');
        inner += &r
            .types
            .iter()
            .map(|t| quote_name(&t.name))
            .collect::<Vec<_>>()
            .join("|");
    }
    if let Some(l) = r.len {
        inner += &len(l);
    }
    if !r.props.is_empty() {
        if !inner.is_empty() {
            inner.push(' ');
        }
        inner += &props(&r.props);
    }
    let body = if inner.is_empty() {
        String::new()
    } else {
        format!("[{inner}]")
    };
    match r.dir {
        Direction::Outgoing => format!("-{body}->"),
        Direction::Incoming => format!("<-{body}-"),
        Direction::Either => format!("-{body}-"),
    }
}

fn len(l: Len) -> String {
    match (l.min, l.max) {
        (1, None) => "*".to_string(),
        (n, Some(m)) if n == m => format!("*{n}"),
        (n, None) => format!("*{n}.."),
        (1, Some(m)) => format!("*..{m}"),
        (n, Some(m)) => format!("*{n}..{m}"),
    }
}

// ====================================================================== //
// Expressions
// ====================================================================== //
//
// Precedence levels, loosest to tightest:
//   1 OR   2 XOR   3 AND   4 NOT   5 comparison / predicates
//   6 + -  7 * / %   8 ^   9 unary + -   10 atoms (incl. postfix `.prop`)

fn op_prec(op: BinaryOp) -> u8 {
    match op {
        BinaryOp::Or => 1,
        BinaryOp::Xor => 2,
        BinaryOp::And => 3,
        BinaryOp::Eq
        | BinaryOp::Neq
        | BinaryOp::Lt
        | BinaryOp::Lte
        | BinaryOp::Gt
        | BinaryOp::Gte
        | BinaryOp::In
        | BinaryOp::StartsWith
        | BinaryOp::EndsWith
        | BinaryOp::Contains => 5,
        BinaryOp::Add | BinaryOp::Sub => 6,
        BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => 7,
        BinaryOp::Pow => 8,
    }
}

fn prec(e: &Expr) -> u8 {
    match &e.kind {
        ExprKind::Binary { op, .. } => op_prec(*op),
        ExprKind::Unary {
            op: UnaryOp::Not, ..
        } => 4,
        ExprKind::Unary { .. } => 9,
        ExprKind::IsNull { .. } => 5,
        // The parser folds `-1` into a literal; it must still print like a
        // unary minus so it is parenthesized where one would be.
        ExprKind::Literal(Literal::Int(n)) if *n < 0 => 9,
        ExprKind::Literal(Literal::Float(f)) if f.is_sign_negative() => 9,
        _ => 10,
    }
}

/// Minimum precedence for the (left, right) operands of a binary operator.
fn operand_mins(op: BinaryOp) -> (u8, u8) {
    match op {
        // Deliberately conservative; see the module docs.
        BinaryOp::In | BinaryOp::StartsWith | BinaryOp::EndsWith | BinaryOp::Contains => (10, 10),
        // Non-associative: a comparison operand must not itself be one.
        BinaryOp::Eq
        | BinaryOp::Neq
        | BinaryOp::Lt
        | BinaryOp::Lte
        | BinaryOp::Gt
        | BinaryOp::Gte => (6, 6),
        // Left-associative: an equal-precedence right operand needs parens.
        other => {
            let p = op_prec(other);
            (p, p + 1)
        }
    }
}

fn op_text(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Or => "OR",
        BinaryOp::Xor => "XOR",
        BinaryOp::And => "AND",
        BinaryOp::Eq => "=",
        BinaryOp::Neq => "<>",
        BinaryOp::Lt => "<",
        BinaryOp::Lte => "<=",
        BinaryOp::Gt => ">",
        BinaryOp::Gte => ">=",
        BinaryOp::In => "IN",
        BinaryOp::StartsWith => "STARTS WITH",
        BinaryOp::EndsWith => "ENDS WITH",
        BinaryOp::Contains => "CONTAINS",
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Mod => "%",
        BinaryOp::Pow => "^",
    }
}

/// Prints `e`, parenthesized if its precedence is below `min`.
fn expr(e: &Expr, min: u8) -> String {
    let s = expr_inner(e);
    if prec(e) < min {
        format!("({s})")
    } else {
        s
    }
}

fn join(items: &[Expr]) -> String {
    items
        .iter()
        .map(|i| expr(i, 0))
        .collect::<Vec<_>>()
        .join(", ")
}

fn expr_inner(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Literal(l) => literal(l),
        ExprKind::Param(name) => format!("${name}"),
        ExprKind::Variable(name) => quote_ident(name),
        ExprKind::Property(base, key) => format!("{}.{}", expr(base, 10), quote_name(&key.name)),
        ExprKind::List(items) => format!("[{}]", join(items)),
        ExprKind::Unary { op, operand } => match op {
            UnaryOp::Not => format!("NOT {}", expr(operand, 4)),
            UnaryOp::Neg | UnaryOp::Pos => {
                let sym = if *op == UnaryOp::Neg { "-" } else { "+" };
                let inner = expr(operand, 9);
                // Keep `- -a` from becoming the two-character run `--a`.
                let sep = if inner.starts_with('-') || inner.starts_with('+') {
                    " "
                } else {
                    ""
                };
                format!("{sym}{sep}{inner}")
            }
        },
        ExprKind::Binary { op, lhs, rhs } => {
            let (lm, rm) = operand_mins(*op);
            format!("{} {} {}", expr(lhs, lm), op_text(*op), expr(rhs, rm))
        }
        ExprKind::IsNull { operand, negated } => format!(
            "{} IS {}NULL",
            expr(operand, 10),
            if *negated { "NOT " } else { "" }
        ),
        ExprKind::Call {
            func,
            distinct,
            args,
        } => format!(
            "{}({}{})",
            func.name(),
            if *distinct { "DISTINCT " } else { "" },
            join(args)
        ),
        ExprKind::CountStar => "count(*)".to_string(),
        ExprKind::Exists {
            patterns: ps,
            predicate,
        } => {
            let mut s = format!("EXISTS {{ MATCH {}", patterns(ps));
            if let Some(p) = predicate {
                s += " WHERE ";
                s += &expr(p, 0);
            }
            s + " }"
        }
        ExprKind::Quantify {
            quantifier,
            variable,
            collection,
            predicate,
        } => format!(
            "{}({} IN {} WHERE {})",
            quantifier.keyword(),
            quote_ident(&variable.name),
            expr(collection, 0),
            expr(predicate, 0)
        ),
    }
}

fn literal(l: &Literal) -> String {
    match l {
        Literal::Null => "null".to_string(),
        Literal::Bool(b) => b.to_string(),
        Literal::Int(n) => n.to_string(),
        // `{:?}` keeps a fractional part (`1.0`, not `1`), so the text lexes
        // back as a float.
        Literal::Float(f) => format!("{f:?}"),
        Literal::String(s) => string_literal(s),
    }
}

fn string_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000C}' => out.push_str("\\f"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse;

    /// The tree's `Debug` text with every span erased, for structural
    /// comparison.
    fn shape(stmt: &Statement) -> String {
        let mut s = format!("{stmt:?}");
        while let Some(i) = s.find("Span { start: ") {
            let j = s[i..].find('}').expect("closing brace") + i;
            s.replace_range(i..=j, "Span");
        }
        s
    }

    /// `src` -> tree -> text -> tree must give the same tree, and printing
    /// must be a fixed point.
    fn round_trip(src: &str) {
        let t1 = parse(src)
            .unwrap_or_else(|e| panic!("parse failed for {src:?}:\n{}", e.render(src)));
        let printed = print(&t1);
        let t2 = parse(&printed).unwrap_or_else(|e| {
            panic!(
                "reparse failed\n  original: {src}\n  printed:  {printed}\n{}",
                e.render(&printed)
            )
        });
        assert_eq!(
            shape(&t1),
            shape(&t2),
            "\n  original: {src}\n  printed:  {printed}"
        );
        assert_eq!(print(&t2), printed, "printing is not a fixed point for {src}");
    }

    fn printed(src: &str) -> String {
        print(&parse(src).unwrap_or_else(|e| panic!("{}", e.render(src))))
    }

    // ---- exact output ----------------------------------------------------------

    #[test]
    fn normalizes_keywords_and_spacing() {
        assert_eq!(
            printed("match   (n:Person {name: $n})\n return n"),
            "MATCH (n:Person {name: $n}) RETURN n"
        );
        assert_eq!(
            printed("MATCH (a),(b) WHERE id(a)=$from AND id(b)=$to MERGE (a)-[:HAS_VALUE {name:$name}]->(b)"),
            "MATCH (a), (b) WHERE id(a) = $from AND id(b) = $to \
             MERGE (a)-[:HAS_VALUE {name: $name}]->(b)"
        );
    }

    #[test]
    fn relationship_forms() {
        assert_eq!(printed("MATCH (a)-->(b)<--(c)--(d) RETURN a"), "MATCH (a)-->(b)<--(c)--(d) RETURN a");
        assert_eq!(printed("MATCH (a)<-->(b) RETURN a"), "MATCH (a)--(b) RETURN a");
        assert_eq!(printed("MATCH (a)<-[:R]->(b) RETURN a"), "MATCH (a)-[:R]-(b) RETURN a");
        assert_eq!(
            printed("MATCH (n)-[:HAS_VALUE|:IS_A|HAS_TARGET]->(m) RETURN m"),
            "MATCH (n)-[:HAS_VALUE|IS_A|HAS_TARGET]->(m) RETURN m"
        );
        for (src, want) in [
            ("*", "*"),
            ("*3", "*3"),
            ("*..4", "*..4"),
            ("*2..", "*2.."),
            ("*2..4", "*2..4"),
            ("*0..", "*0.."),
            ("*0..1", "*0..1"),
            ("*..", "*"),
            ("*1..1", "*1"),
        ] {
            assert_eq!(
                printed(&format!("MATCH (a)-[r:R{src}]->(b) RETURN r")),
                format!("MATCH (a)-[r:R{want}]->(b) RETURN r"),
                "for {src}"
            );
        }
    }

    #[test]
    fn path_variables() {
        // `*1..3` and `*..3` are the same Len (min defaults to 1), and the
        // printer picks the shorter spelling — the same normalization
        // `relationship_forms` already checks for `*1..1` -> `*1`.
        assert_eq!(
            printed("MATCH p=(a)-[:R*1..3]->(b) RETURN p, length(p), nodes(p), relationships(p)"),
            "MATCH p = (a)-[:R*..3]->(b) RETURN p, length(p), nodes(p), relationships(p)"
        );
        // The empty property map constrains nothing, so it is not printed.
        assert_eq!(printed("MATCH p=()-[{}]-() RETURN p"), "MATCH p = ()--() RETURN p");
        assert_eq!(
            printed("MATCH Pth = (a), q = (b)--(c) RETURN Pth"),
            "MATCH Pth = (a), q = (b)--(c) RETURN Pth"
        );
        assert_eq!(
            printed("MATCH `match` = (a)--(b) RETURN `match`"),
            "MATCH `match` = (a)--(b) RETURN `match`"
        );
    }

    #[test]
    fn projections() {
        assert_eq!(
            printed("MATCH (n) RETURN DISTINCT n.name AS name, count(*) AS c ORDER BY c DESC, name SKIP 5 LIMIT $l"),
            "MATCH (n) RETURN DISTINCT n.name AS name, count(*) AS c \
             ORDER BY c DESC, name SKIP 5 LIMIT $l"
        );
        assert_eq!(
            printed("MATCH (n) WITH *, count(*) AS c WHERE c > 1 RETURN *"),
            "MATCH (n) WITH *, count(*) AS c WHERE c > 1 RETURN *"
        );
    }

    #[test]
    fn write_clauses() {
        assert_eq!(
            printed("CREATE (n:Person {name: $p}) SET n.scheme = $s, n.postalCode = $c RETURN n"),
            "CREATE (n:Person {name: $p}) SET n.scheme = $s, n.postalCode = $c RETURN n"
        );
        assert_eq!(printed("MATCH (n) DETACH DELETE n"), "MATCH (n) DETACH DELETE n");
        assert_eq!(printed("MATCH (a)-[r]->(b) DELETE r, a"), "MATCH (a)-[r]->(b) DELETE r, a");
        assert_eq!(
            printed("UNWIND $ids AS x MATCH (n) WHERE id(n) = x RETURN n"),
            "UNWIND $ids AS x MATCH (n) WHERE id(n) = x RETURN n"
        );
    }

    #[test]
    fn names_are_quoted_only_when_needed() {
        // Reserved words are quoted as variables, left alone as keys/labels.
        assert_eq!(printed("MATCH (`match`) RETURN `match`"), "MATCH (`match`) RETURN `match`");
        assert_eq!(
            printed("MATCH (n:Match {optional: false, order: 0}) RETURN n.order AS optional"),
            "MATCH (n:Match {optional: false, order: 0}) RETURN n.order AS optional"
        );
        assert_eq!(
            printed("MATCH (n:`Weird Label` {`odd key`: 1}) RETURN n"),
            "MATCH (n:`Weird Label` {`odd key`: 1}) RETURN n"
        );
        // Case is preserved.
        assert_eq!(
            printed("MATCH (Owner:SchemeEntity {withinScope: 1}) RETURN Owner"),
            "MATCH (Owner:SchemeEntity {withinScope: 1}) RETURN Owner"
        );
    }

    #[test]
    fn parentheses_are_minimal_but_sufficient() {
        for (src, want) in [
            ("(a + b) * c", "(a + b) * c"),
            ("a + b * c", "a + b * c"),
            ("(a + b) + c", "a + b + c"),
            ("a - (b - c)", "a - (b - c)"),
            ("a - (b + c)", "a - (b + c)"),
            ("(a * b) / c", "a * b / c"),
            ("a * (b / c)", "a * (b / c)"),
            ("2 ^ 3 ^ 4", "2 ^ 3 ^ 4"),
            ("2 ^ (3 ^ 4)", "2 ^ (3 ^ 4)"),
            ("NOT (a AND b)", "NOT (a AND b)"),
            ("NOT a AND b", "NOT a AND b"),
            ("(a OR b) AND c", "(a OR b) AND c"),
            ("a OR b AND c", "a OR b AND c"),
            ("a OR (b OR c)", "a OR (b OR c)"),
            ("-(a + b)", "-(a + b)"),
            ("- -a", "- -a"),
            ("-(-a)", "- -a"),
            ("-2 ^ 2", "-2 ^ 2"),
            ("-(2 ^ 2)", "-(2 ^ 2)"),
            ("a - -1", "a - -1"),
            ("NOT a = b", "NOT a = b"),
            ("(NOT a) = b", "(NOT a) = b"),
            // Predicate operands are parenthesized unless atoms.
            ("a + 1 IN $xs", "(a + 1) IN $xs"),
            ("n.x IN [1, 2]", "n.x IN [1, 2]"),
            ("-1 IN xs", "(-1) IN xs"),
            ("a + b IS NULL", "(a + b) IS NULL"),
            ("n.x IS NOT NULL", "n.x IS NOT NULL"),
            ("n.name STARTS WITH 'a'", "n.name STARTS WITH 'a'"),
        ] {
            assert_eq!(printed(&format!("RETURN {src}")), format!("RETURN {want}"), "for {src}");
        }
    }

    #[test]
    fn literals() {
        assert_eq!(printed("RETURN 1, 1.0, 1e3, 0.5, -1, -1.5"), "RETURN 1, 1.0, 1000.0, 0.5, -1, -1.5");
        assert_eq!(printed("RETURN true, FALSE, NULL"), "RETURN true, false, null");
        assert_eq!(printed("RETURN \"a\", 'it\\'s'"), "RETURN 'a', 'it\\'s'");
        assert_eq!(printed("RETURN [1, 'a', $p]"), "RETURN [1, 'a', $p]");
    }

    #[test]
    fn function_names_are_canonical() {
        assert_eq!(
            printed("MATCH (n) RETURN COUNT(DISTINCT n) AS c, Labels(n) AS l"),
            "MATCH (n) RETURN count(DISTINCT n) AS c, labels(n) AS l"
        );
    }

    // ---- round trips -----------------------------------------------------------

    const CORPUS: &[&str] = &[
        "MATCH (s:SchemeEntity) RETURN max(s.scheme) AS v",
        "MATCH (e:SchemeEntity {name:$name, scheme:$scheme}) RETURN e",
        "MATCH (e:SchemeEntity {name:$name, scheme:$scheme})-[:HAS_TARGET]->(t) \
         RETURN t.name AS name, t.scheme AS scheme",
        "MATCH (owner:SchemeEntity {name:$name, scheme:$scheme})-[r:HAS_FIELD]->(target) \
         RETURN r.name AS fieldName, r.cardinality AS cardinality, r.optional AS optional, \
                r.via AS via, labels(target) AS targetLabels, target.name AS targetName, \
                target.format AS targetFormat, target.scheme AS targetScheme",
        "MATCH (i:Identifier {value:$identifier})<-[:HAS_VALUE {name:'identifiers'}]-(carrier) \
         MATCH (owner)-[:IS_A*0..1]->(carrier) \
         WHERE $entity IN labels(owner) \
         RETURN owner",
        "CREATE (n:Person {name:$p0}) SET n.scheme = $scheme RETURN n",
        "CREATE (n:Person {}) SET n.scheme = $scheme RETURN n",
        "MATCH (a),(b) WHERE id(a)=$from AND id(b)=$to MERGE (a)-[:HAS_VALUE {name:$name}]->(b)",
        "MATCH (a)-[r:HAS_VALUE {name:$name}]->(b) WHERE id(a)=$from AND id(b)=$to DELETE r",
        "MATCH (n) WHERE id(n)=$id SET n.postalCode = $value",
        "MATCH (n) WHERE id(n)=$id RETURN labels(n) AS labels",
        "MATCH (n)-[:HAS_VALUE|IS_A|HAS_TARGET]->(m) WHERE id(n)=$id RETURN m",
        "MATCH (n)-[:HAS_VALUE {name:'identifiers'}]->(:Identifier) WHERE id(n)=$id RETURN n LIMIT 1",
        "MATCH (n) WHERE id(n)=$id DETACH DELETE n",
        "MATCH (p1),(p2) WHERE id(p1)=$p1 AND id(p2)=$p2 \
         MERGE (p1)-[:X_RELATIONSHIP {type:$variant, relationship:$rel}]->(p2)",
        "MATCH (:SchemeType {scheme: $s, name: $root})-[:HAS_TYPE*]->(t:SchemeType) RETURN DISTINCT t.name",
        "MATCH (:SchemeEntity {scheme: $s, name: $e})-[:HAS_DERIVED_PATH {name: $f}]->(:SchemeHop)\
         -[:NEXT*0..]->(h:SchemeHop) RETURN h.property, h.direction ORDER BY h.order",
        "MATCH (p)-[x:X_PARTICIPANT_IN]->(e) \
         MATCH (p)-[:HAS_VALUE {name:'events'}]->(r)-[:HAS_TARGET]->(e) RETURN x.role, r",
        "MATCH (a) WHERE id(a) = $owner UNWIND $targets AS t MATCH (b) WHERE id(b) = t \
         MERGE (a)-[:HAS_VALUE {name: $field}]->(b)",
        "MATCH (o:SchemeEntity {name: $e})-[f:HAS_FIELD]->(t) OPTIONAL MATCH (t)-[:HAS_TARGET]->(x) \
         RETURN f.name, f.cardinality, t, x",
        "MATCH (n:Person) WITH n, count(*) AS c WHERE c > 1 RETURN n, c",
        "MATCH (n) WITH DISTINCT n ORDER BY n.x DESC SKIP 1 LIMIT 2 WHERE n.y > 1 RETURN n",
        "MATCH (n) WITH * MATCH (n)-[:R]->(m) RETURN *",
        "MATCH (a)-[r*1..3 {k: 1}]-(b) RETURN r",
        "MATCH (a)<-->(b)-->(c)<--(d) RETURN a",
        "MATCH (a) OPTIONAL MATCH (a)-[:R]->(b) WHERE b.x = 1 RETURN a, b",
        "CREATE (a:A {k: 1})-[:R]->(b:B), (c:C) RETURN a",
        "RETURN 1",
        "MATCH p = (a)-[:R*1..3]->(b) RETURN p, length(p), nodes(p), relationships(p)",
        "MATCH p=()-[{}]-() RETURN p",
        "MATCH p = (a)-->(b), q = (a)<--(c) RETURN p, q",
        "MATCH (a) OPTIONAL MATCH p = (a)-[:R*0..]-(b) RETURN p",
        "MATCH p = (a)-->(b) UNWIND nodes(p) AS n RETURN n",
        "MATCH `match` = (a)--(b) RETURN `match`",
        "MATCH (start:Person {name: $start}) MATCH (end:Person {name: $end}) \
         MATCH p = (start)-[*]-(end) \
         WHERE ALL(n IN nodes(p) WHERE SINGLE(m IN nodes(p) WHERE m = n)) \
         RETURN p, length(p) AS pathLength ORDER BY pathLength",
        "RETURN ALL(x IN [1, 2] WHERE x > 0)",
        "RETURN NONE(x IN xs WHERE x = 1)",
        "UNWIND [1, 2] AS x RETURN x",
        "MATCH (`match`) RETURN `match`",
        "MATCH (n:`Weird Label` {`odd key`: 1, optional: true}) RETURN n",
    ];

    #[test]
    fn quantifiers_round_trip() {
        for e in [
            "ALL(x IN [1, 2] WHERE x > 0)",
            "any(x IN xs WHERE x = 1)",
            "None(x IN xs WHERE x = 1)",
            "SINGLE(x IN xs WHERE x = 1)",
            "ALL(n IN nodes(p) WHERE SINGLE(m IN nodes(p) WHERE m = n))",
        ] {
            round_trip(&format!("RETURN {e}"));
        }
        assert_eq!(
            printed("RETURN aLL(x IN xs WHERE x > 0)"),
            "RETURN ALL(x IN xs WHERE x > 0)"
        );
    }

    #[test]
    fn multiple_labels_round_trip_and_are_quoted() {
        round_trip("MATCH (n:Obj:`github.com/x/y::Person` {_id: $id}) RETURN n");
        assert_eq!(
            printed("CREATE (n:Obj:`github.com/x/y::Person` {_id: $id})"),
            "CREATE (n:Obj:`github.com/x/y::Person` {_id: $id})"
        );
        round_trip("MERGE (n:A:B {k: $k})");
        round_trip("OPTIONAL MATCH (n:A:B) RETURN n");
    }

    #[test]
    fn exists_round_trips() {
        round_trip("MATCH (n) WHERE EXISTS { MATCH (n)-[:R]->(m:L) WHERE m.x = 1 } RETURN n");
        round_trip("MATCH (n) WHERE NOT EXISTS { MATCH (n)-[:R]->(:L) } AND n.a = 1 RETURN n");
        assert_eq!(
            printed("MATCH (n) WHERE exists { (n)-->(m) } RETURN n"),
            "MATCH (n) WHERE EXISTS { MATCH (n)-->(m) } RETURN n"
        );
    }

    #[test]
    fn lock_lowers_to_a_property_write() {
        assert_eq!(
            printed("MATCH (a), (b) WHERE a._id = $x AND b._id = $y LOCK a, b WITH a, b RETURN a, b"),
            "MATCH (a), (b) WHERE a._id = $x AND b._id = $y SET a._lk = 0, b._lk = 0 WITH a, b RETURN a, b"
        );
    }

    #[test]
    fn corpus_round_trips() {
        for q in CORPUS {
            round_trip(q);
        }
    }

    const BINARY_OPS: &[&str] = &[
        "OR", "XOR", "AND", "=", "<>", "<", "<=", ">", ">=", "IN", "STARTS WITH", "ENDS WITH",
        "CONTAINS", "+", "-", "*", "/", "%", "^",
    ];

    #[test]
    fn every_pair_of_binary_operators_round_trips() {
        for o1 in BINARY_OPS {
            for o2 in BINARY_OPS {
                round_trip(&format!("RETURN (a {o1} b) {o2} c"));
                round_trip(&format!("RETURN a {o1} (b {o2} c)"));
            }
        }
    }

    #[test]
    fn prefix_and_postfix_operators_round_trip_with_every_binary_operator() {
        for o in BINARY_OPS {
            for src in [
                format!("RETURN NOT (a {o} b)"),
                format!("RETURN -(a {o} b)"),
                format!("RETURN +(a {o} b)"),
                format!("RETURN (NOT a) {o} b"),
                format!("RETURN (-a) {o} b"),
                format!("RETURN a {o} (NOT b)"),
                format!("RETURN a {o} (-b)"),
                format!("RETURN (a {o} b) IS NULL"),
                format!("RETURN (a {o} b) IS NOT NULL"),
                format!("RETURN a {o} (b IS NULL)"),
                format!("RETURN (a IS NULL) {o} b"),
                format!("RETURN NOT (a {o} b) IS NULL"),
            ] {
                round_trip(&src);
            }
        }
    }

    #[test]
    fn assorted_expressions_round_trip() {
        for e in [
            "- -a",
            "NOT NOT a",
            "-(-a)",
            "+(+a)",
            "-(NOT a)",
            "NOT -a",
            "2 ^ -1",
            "-2 ^ 2",
            "(-2) ^ 2",
            "-(2 ^ 2)",
            "a - -1",
            "a * -1",
            "-1 * a",
            "-1 IN xs",
            "(a IS NULL) IS NULL",
            "a.b.c",
            "[a + 1, (b OR c)]",
            "coalesce(a, (b AND c))",
            "count(DISTINCT a + b)",
            "1.0",
            "1e100",
            "1e-7",
            "-0.0",
            "0.1 + 0.2",
            "9223372036854775807",
            "-9223372036854775807",
        ] {
            round_trip(&format!("RETURN {e}"));
        }
    }

    #[test]
    fn strings_round_trip() {
        for lit in [
            r"'plain'",
            r"'it\'s'",
            r#""say \"hi\"""#,
            r"'back\\slash'",
            r"'line\nbreak\ttab\rcr'",
            r"'\b\f'",
            r"'\u0001\u001F'",
            "'héllo 🎉'",
            r"'semi;colon // not a comment'",
            r"''",
        ] {
            round_trip(&format!("RETURN {lit}"));
        }
    }
}