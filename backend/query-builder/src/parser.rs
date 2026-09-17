use crate::pattern::{
    CreateStep, DeleteStep, Direction, ExpandStep, Expression, MergeStep, NodePattern, OrderBy,
    Pagination, PathPattern, PathSegmentPattern, Pattern, Projection, ProjectionItem,
    PropertyValue, PropertyValueOrParam, Query, RelationLength, RelationPattern, SetClause,
    SetOperation,
};
use std::collections::HashMap;

/// Parse a Cypher string at runtime and return a [`Query`].
///
/// Supports: `MATCH`, `OPTIONAL MATCH`, `WHERE`, `RETURN`, `WITH`,
/// `ORDER BY`, `SKIP`, `LIMIT`, `CREATE`, `MERGE`, `ON CREATE SET`,
/// `ON MATCH SET`, `SET`, `DELETE`, `DETACH DELETE`.
///
/// Parameters (`$name`) are left as [`PropertyValueOrParam::Parameter`]
/// references — bind values by chaining `.param()` on the returned [`Query`].
pub fn parse(src: &str) -> Result<Query, String> {
    let src = src.trim().trim_matches('"');

    let tokens = tokenize(src)?;
    let mut cursor = Cursor::new(tokens);
    let mut q = Query::new();
    apply_clauses(&mut cursor, &mut q)?;
    Ok(q)
}

// ====================================================================== //
// Tokenizer
// ====================================================================== //

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Word(String, String), // (uppercase for matching, original for output)
    Param(String),        // $name
    Str(String),          // "..." or '...'
    Int(i64),
    Float(f64),
    Bool(bool),
    Null,
    LParen,    // (
    RParen,    // )
    LBrace,    // {
    RBrace,    // }
    LBracket,  // [
    RBracket,  // ]
    Colon,     // :
    Comma,     // ,
    Dot,       // .
    Star,      // *
    Eq,        // =
    Neq,       // <>
    Lt,        // 
    Lte,       // <=
    Gt,        // >
    Gte,       // >=
    Plus,      // +
    Minus,     // -
    Slash,     // /
    Arrow,     // ->
    LeftArrow, // <-
    DotDot,    // ..
    Pipe,      // |
}

fn tokenize(src: &str) -> Result<Vec<Tok>, String> {
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();

    while i < chars.len() {
        let ch = chars[i];

        if ch.is_whitespace() {
            i += 1;
            continue;
        }

        if ch == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }

        if ch == '"' || ch == '\'' {
            let quote = ch;
            i += 1;
            let mut s = String::new();
            while i < chars.len() && chars[i] != quote {
                if chars[i] == '\\' {
                    i += 1;
                }
                if i < chars.len() {
                    s.push(chars[i]);
                    i += 1;
                }
            }
            i += 1; // closing quote
            out.push(Tok::Str(s));
            continue;
        }

        if ch == '$' {
            i += 1;
            let mut name = String::new();
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                name.push(chars[i]);
                i += 1;
            }
            if name.is_empty() {
                return Err("bare `$` with no parameter name".to_string());
            }
            out.push(Tok::Param(name));
            continue;
        }

        if ch.is_ascii_digit()
            || (ch == '-' && chars.get(i + 1).map(|c| c.is_ascii_digit()).unwrap_or(false))
        {
            let mut num = String::new();
            if ch == '-' {
                num.push(ch);
                i += 1;
            }
            while i < chars.len() && chars[i].is_ascii_digit() {
                num.push(chars[i]);
                i += 1;
            }
            if chars.get(i) == Some(&'.')
                && chars.get(i + 1).map(|c| c.is_ascii_digit()).unwrap_or(false)
            {
                num.push('.');
                i += 1;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    num.push(chars[i]);
                    i += 1;
                }
                out.push(Tok::Float(num.parse::<f64>().map_err(|e| e.to_string())?));
            } else {
                out.push(Tok::Int(num.parse::<i64>().map_err(|e| e.to_string())?));
            }
            continue;
        }

        if ch.is_alphabetic() || ch == '_' {
            let mut word = String::new();
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                word.push(chars[i]);
                i += 1;
            }
            let upper = word.to_uppercase();
            match upper.as_str() {
                "TRUE" => out.push(Tok::Bool(true)),
                "FALSE" => out.push(Tok::Bool(false)),
                "NULL" => out.push(Tok::Null),
                _ => out.push(Tok::Word(upper, word)),
            }
            continue;
        }

        match ch {
            '<' if chars.get(i + 1) == Some(&'>') => {
                out.push(Tok::Neq);
                i += 2;
                continue;
            }
            '<' if chars.get(i + 1) == Some(&'=') => {
                out.push(Tok::Lte);
                i += 2;
                continue;
            }
            '<' if chars.get(i + 1) == Some(&'-') => {
                out.push(Tok::LeftArrow);
                i += 2;
                continue;
            }
            '>' if chars.get(i + 1) == Some(&'=') => {
                out.push(Tok::Gte);
                i += 2;
                continue;
            }
            '-' if chars.get(i + 1) == Some(&'>') => {
                out.push(Tok::Arrow);
                i += 2;
                continue;
            }
            '.' if chars.get(i + 1) == Some(&'.') => {
                out.push(Tok::DotDot);
                i += 2;
                continue;
            }
            _ => {}
        }

        let tok = match ch {
            '(' => Tok::LParen,
            ')' => Tok::RParen,
            '{' => Tok::LBrace,
            '}' => Tok::RBrace,
            '[' => Tok::LBracket,
            ']' => Tok::RBracket,
            ':' => Tok::Colon,
            ',' => Tok::Comma,
            '.' => Tok::Dot,
            '*' => Tok::Star,
            '=' => Tok::Eq,
            '<' => Tok::Lt,
            '>' => Tok::Gt,
            '+' => Tok::Plus,
            '-' => Tok::Minus,
            '/' => Tok::Slash,
            '|' => Tok::Pipe,
            c => return Err(format!("unexpected character: `{c}`")),
        };
        out.push(tok);
        i += 1;
    }

    Ok(out)
}

// ====================================================================== //
// Cursor
// ====================================================================== //

struct Cursor {
    tokens: Vec<Tok>,
    pos: usize,
}

impl Cursor {
    fn new(tokens: Vec<Tok>) -> Self {
        Self { tokens, pos: 0 }
    }
    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.pos)
    }
    fn peek2(&self) -> Option<&Tok> {
        self.tokens.get(self.pos + 1)
    }

    fn next(&mut self) -> Option<Tok> {
        if self.pos < self.tokens.len() {
            let t = self.tokens[self.pos].clone();
            self.pos += 1;
            Some(t)
        } else {
            None
        }
    }

    fn expect_word(&mut self, kw: &str) -> Result<(), String> {
        match self.next() {
            Some(Tok::Word(w, _)) if w == kw => Ok(()),
            Some(t) => Err(format!("expected `{kw}`, found `{t:?}`")),
            None => Err(format!("expected `{kw}`, found end of input")),
        }
    }

    fn eat_word(&mut self, kw: &str) -> bool {
        if matches!(self.peek(), Some(Tok::Word(w, _)) if w == kw) {
            self.next();
            true
        } else {
            false
        }
    }

    fn at_end(&self) -> bool {
        self.pos >= self.tokens.len()
    }

    fn is_clause_start(&self) -> bool {
        matches!(self.peek(), Some(Tok::Word(w, _)) if matches!(
            w.as_str(),
            "MATCH" | "OPTIONAL" | "WHERE" | "RETURN" | "WITH" |
            "ORDER" | "SKIP" | "LIMIT" | "CREATE" | "MERGE" |
            "SET" | "DELETE" | "DETACH"
        ))
    }
}

// ====================================================================== //
// Expression parser
// ====================================================================== //

fn parse_expr(c: &mut Cursor) -> Result<Expression, String> {
    parse_or(c)
}

fn parse_or(c: &mut Cursor) -> Result<Expression, String> {
    let mut lhs = parse_and(c)?;
    while c.eat_word("OR") {
        let rhs = parse_and(c)?;
        lhs = Expression::Or(Box::new(lhs), Box::new(rhs));
    }
    Ok(lhs)
}

fn parse_and(c: &mut Cursor) -> Result<Expression, String> {
    let mut lhs = parse_not(c)?;
    while c.eat_word("AND") {
        let rhs = parse_not(c)?;
        lhs = Expression::And(Box::new(lhs), Box::new(rhs));
    }
    Ok(lhs)
}

fn parse_not(c: &mut Cursor) -> Result<Expression, String> {
    if c.eat_word("NOT") {
        let inner = parse_not(c)?;
        return Ok(Expression::Not(Box::new(inner)));
    }
    parse_comparison(c)
}

fn parse_comparison(c: &mut Cursor) -> Result<Expression, String> {
    let lhs = parse_add(c)?;
    let make: fn(Box<Expression>, Box<Expression>) -> Expression = match c.peek() {
        Some(Tok::Eq) => Expression::Eq,
        Some(Tok::Neq) => Expression::Neq,
        Some(Tok::Lt) => Expression::Lt,
        Some(Tok::Lte) => Expression::Lte,
        Some(Tok::Gt) => Expression::Gt,
        Some(Tok::Gte) => Expression::Gte,
        _ => return Ok(lhs),
    };
    c.next();
    let rhs = parse_add(c)?;
    Ok(make(Box::new(lhs), Box::new(rhs)))
}

fn parse_add(c: &mut Cursor) -> Result<Expression, String> {
    let mut lhs = parse_mul(c)?;
    loop {
        match c.peek() {
            Some(Tok::Plus) => {
                c.next();
                let rhs = parse_mul(c)?;
                lhs = Expression::Add(Box::new(lhs), Box::new(rhs));
            }
            Some(Tok::Minus) => {
                c.next();
                let rhs = parse_mul(c)?;
                lhs = Expression::Sub(Box::new(lhs), Box::new(rhs));
            }
            _ => break,
        }
    }
    Ok(lhs)
}

fn parse_mul(c: &mut Cursor) -> Result<Expression, String> {
    let mut lhs = parse_atom(c)?;
    loop {
        match c.peek() {
            Some(Tok::Star) => {
                c.next();
                let rhs = parse_atom(c)?;
                lhs = Expression::Mul(Box::new(lhs), Box::new(rhs));
            }
            Some(Tok::Slash) => {
                c.next();
                let rhs = parse_atom(c)?;
                lhs = Expression::Div(Box::new(lhs), Box::new(rhs));
            }
            _ => break,
        }
    }
    Ok(lhs)
}

fn parse_atom(c: &mut Cursor) -> Result<Expression, String> {
    match c.peek().cloned() {
        Some(Tok::Null) => {
            c.next();
            Ok(Expression::Literal(PropertyValueOrParam::Literal(
                PropertyValue::Null,
            )))
        }

        Some(Tok::Bool(b)) => {
            c.next();
            Ok(Expression::Literal(PropertyValueOrParam::Literal(
                PropertyValue::Boolean(b),
            )))
        }

        Some(Tok::Int(n)) => {
            c.next();
            Ok(Expression::Literal(PropertyValueOrParam::Literal(
                PropertyValue::Integer(n),
            )))
        }

        Some(Tok::Float(f)) => {
            c.next();
            Ok(Expression::Literal(PropertyValueOrParam::Literal(
                PropertyValue::Float(f),
            )))
        }

        Some(Tok::Str(s)) => {
            c.next();
            Ok(Expression::Literal(PropertyValueOrParam::Literal(
                PropertyValue::String(s),
            )))
        }

        Some(Tok::Param(name)) => {
            c.next();
            Ok(Expression::Parameter(name))
        }

        Some(Tok::LParen) => {
            c.next();
            let inner = parse_expr(c)?;
            match c.next() {
                Some(Tok::RParen) => Ok(inner),
                _ => Err("expected `)` to close expression".to_string()),
            }
        }

        Some(Tok::Word(ref w, ref orig)) => {
            let upper = w.clone();

            if matches!(upper.as_str(), "ALL" | "ANY" | "SINGLE" | "NONE") {
                c.next();
                match c.next() {
                    Some(Tok::LParen) => {}
                    t => return Err(format!("expected `(` after {upper}, got {t:?}")),
                }
                let var = match c.next() {
                    Some(Tok::Word(_, v)) => v,
                    t => return Err(format!("expected variable in {upper}(...), got {t:?}")),
                };
                c.expect_word("IN")?;
                let coll = parse_expr(c)?;
                c.expect_word("WHERE")?;
                let pred = parse_expr(c)?;
                match c.next() {
                    Some(Tok::RParen) => {}
                    t => return Err(format!("expected `)` to close {upper}(...), got {t:?}")),
                }
                let variable = var.to_lowercase();
                let collection = Box::new(coll);
                let predicate = Box::new(pred);
                return Ok(match upper.as_str() {
                    "ALL" => Expression::All { variable, collection, predicate },
                    "ANY" => Expression::Any { variable, collection, predicate },
                    "SINGLE" => Expression::Single { variable, collection, predicate },
                    "NONE" => Expression::None { variable, collection, predicate },
                    _ => unreachable!(),
                });
            }

            if upper == "NODES" {
                c.next();
                match c.next() {
                    Some(Tok::LParen) => {}
                    t => return Err(format!("expected `(` after NODES, got {t:?}")),
                }
                let inner = parse_expr(c)?;
                match c.next() {
                    Some(Tok::RParen) => {}
                    t => return Err(format!("expected `)` to close NODES(...), got {t:?}")),
                }
                return Ok(Expression::Nodes(Box::new(inner)));
            }
            if upper == "LENGTH" {
                c.next();
                match c.next() {
                    Some(Tok::LParen) => {}
                    t => return Err(format!("expected `(` after LENGTH, got {t:?}")),
                }
                let inner = parse_expr(c)?;
                match c.next() {
                    Some(Tok::RParen) => {}
                    t => return Err(format!("expected `)` to close LENGTH(...), got {t:?}")),
                }
                return Ok(Expression::Length(Box::new(inner)));
            }

            if matches!(c.peek2(), Some(Tok::LParen)) {
                let fname = upper.to_lowercase();
                c.next(); // consume function name
                c.next(); // consume `(`
                let mut args = Vec::new();
                while !matches!(c.peek(), Some(Tok::RParen) | None) {
                    if matches!(c.peek(), Some(Tok::Comma)) {
                        c.next();
                        continue;
                    }
                    args.push(parse_expr(c)?);
                }
                match c.next() {
                    Some(Tok::RParen) => {}
                    t => return Err(format!("expected `)` to close {fname}(...), got {t:?}")),
                }
                return Ok(Expression::Function { name: fname, args });
            }

            let var_name = orig.clone();
            c.next();
            if matches!(c.peek(), Some(Tok::Dot)) {
                c.next();
                let prop = match c.next() {
                    Some(Tok::Word(_, p)) => p.to_lowercase(),
                    t => return Err(format!("expected property name after `.`, got {t:?}")),
                };
                return Ok(Expression::Property { variable: var_name, property: prop });
            }

            Ok(Expression::Variable(var_name))
        }

        t => Err(format!("unexpected token in expression: {t:?}")),
    }
}

// ====================================================================== //
// Pattern parsers
// ====================================================================== //

fn parse_props(c: &mut Cursor) -> Result<HashMap<String, PropertyValueOrParam>, String> {
    let mut m = HashMap::new();
    while !matches!(c.peek(), Some(Tok::RBrace) | None) {
        if matches!(c.peek(), Some(Tok::Comma)) {
            c.next();
            continue;
        }
        let key = match c.next() {
            Some(Tok::Word(_, k)) => k.to_lowercase(),
            t => return Err(format!("expected property key, got {t:?}")),
        };
        match c.next() {
            Some(Tok::Colon) => {}
            t => return Err(format!("expected `:` after property key `{key}`, got {t:?}")),
        }
        let val = match c.peek().cloned() {
            Some(Tok::Param(name)) => {
                c.next();
                PropertyValueOrParam::Parameter(name)
            }
            Some(Tok::Str(s)) => {
                c.next();
                PropertyValueOrParam::Literal(PropertyValue::String(s))
            }
            Some(Tok::Int(n)) => {
                c.next();
                PropertyValueOrParam::Literal(PropertyValue::Integer(n))
            }
            Some(Tok::Float(f)) => {
                c.next();
                PropertyValueOrParam::Literal(PropertyValue::Float(f))
            }
            Some(Tok::Bool(b)) => {
                c.next();
                PropertyValueOrParam::Literal(PropertyValue::Boolean(b))
            }
            Some(Tok::Null) => {
                c.next();
                PropertyValueOrParam::Literal(PropertyValue::Null)
            }
            t => return Err(format!("unsupported property value for key `{key}`: {t:?}")),
        };
        m.insert(key, val);
    }
    match c.next() {
        Some(Tok::RBrace) => {}
        t => return Err(format!("expected `}}` to close property map, got {t:?}")),
    }
    Ok(m)
}

fn parse_node_pattern(c: &mut Cursor) -> Result<NodePattern, String> {
    let mut variable = None;
    let mut label = None;
    let mut properties = HashMap::new();

    if let Some(Tok::Word(_, w)) = c.peek().cloned() {
        let lower = w.to_lowercase();
        c.next();
        variable = Some(lower);
    }

    if matches!(c.peek(), Some(Tok::Colon)) {
        c.next();
        match c.next() {
            Some(Tok::Word(_, l)) => label = Some(l),
            t => return Err(format!("expected label after `:`, got {t:?}")),
        }
    }

    if matches!(c.peek(), Some(Tok::LBrace)) {
        c.next();
        properties = parse_props(c)?;
    }

    match c.next() {
        Some(Tok::RParen) => {}
        t => return Err(format!("expected `)` to close node pattern, got {t:?}")),
    }

    Ok(NodePattern { variable, label, properties })
}

// Returns (variable, label, properties, length)
fn parse_rel_content(
    c: &mut Cursor,
) -> Result<(Option<String>, Option<String>, HashMap<String, PropertyValueOrParam>, Option<RelationLength>), String> {
    let mut variable = None;
    let mut label = None;
    let mut properties = HashMap::new();
    let mut length = None;

    if let Some(Tok::Word(_, w)) = c.peek().cloned() {
        let lower = w.to_lowercase();
        c.next();
        variable = Some(lower);
    }

    if matches!(c.peek(), Some(Tok::Colon)) {
        c.next();
        match c.next() {
            Some(Tok::Word(_, l)) => label = Some(l),
            t => return Err(format!("expected relation label after `:`, got {t:?}")),
        }
    }

    if matches!(c.peek(), Some(Tok::Star)) {
        c.next();
        let min = if let Some(Tok::Int(n)) = c.peek().cloned() {
            c.next();
            Some(n as usize)
        } else {
            None
        };
        let max = if matches!(c.peek(), Some(Tok::DotDot)) {
            c.next();
            if let Some(Tok::Int(n)) = c.peek().cloned() {
                c.next();
                Some(n as usize)
            } else {
                None
            }
        } else {
            None
        };
        length = Some(RelationLength { min, max });
    }

    if matches!(c.peek(), Some(Tok::LBrace)) {
        c.next();
        properties = parse_props(c)?;
    }

    match c.next() {
        Some(Tok::RBracket) => {}
        t => return Err(format!("expected `]` to close relation pattern, got {t:?}")),
    }

    Ok((variable, label, properties, length))
}

enum MatchItem {
    Node(NodePattern),
    Path(PathPattern),
}

fn parse_match_pattern(c: &mut Cursor) -> Result<MatchItem, String> {
    let path_var = if matches!(c.peek(), Some(Tok::Word(_, _))) && matches!(c.peek2(), Some(Tok::Eq)) {
        let v = match c.next() {
            Some(Tok::Word(_, orig)) => orig.to_lowercase(),
            _ => unreachable!(),
        };
        c.next(); // consume `=`
        Some(v)
    } else {
        None
    };

    match c.next() {
        Some(Tok::LParen) => {}
        t => return Err(format!("expected `(` to start node pattern, got {t:?}")),
    }
    let from_node = parse_node_pattern(c)?;

    let rel_start = matches!(c.peek(), Some(Tok::Minus) | Some(Tok::LeftArrow) | Some(Tok::Arrow));
    if !rel_start {
        return Ok(MatchItem::Node(from_node));
    }

    let direction = match c.peek() {
        Some(Tok::LeftArrow) => {
            c.next();
            "Incoming"
        }
        Some(Tok::Minus) => {
            c.next();
            "Either_or_Outgoing"
        }
        Some(Tok::Arrow) => {
            c.next();
            return Err("-> without opening [-] not valid".to_string());
        }
        _ => return Err("expected relation".to_string()),
    };

    let (var, lbl, props, length) = if matches!(c.peek(), Some(Tok::LBracket)) {
        c.next();
        parse_rel_content(c)?
    } else {
        (None, None, HashMap::new(), None)
    };

    let final_direction = match c.peek() {
        Some(Tok::Arrow) => {
            c.next();
            if direction == "Incoming" {
                return Err("ambiguous direction: `<-[...]->` not valid".to_string());
            }
            Direction::Outgoing
        }
        Some(Tok::Minus) => {
            c.next();
            if direction == "Incoming" {
                Direction::Incoming
            } else {
                Direction::Either
            }
        }
        t => return Err(format!("expected `->` or `-` after relation bracket, got {t:?}")),
    };

    match c.next() {
        Some(Tok::LParen) => {}
        t => return Err(format!("expected `(` for destination node, got {t:?}")),
    }
    let to_node = parse_node_pattern(c)?;

    let segment = PathSegmentPattern {
        from: from_node,
        relation: RelationPattern {
            variable: var,
            label: lbl,
            from: None,
            to: None,
            direction: final_direction,
            properties: props,
            length,
        },
        to: to_node,
    };

    Ok(MatchItem::Path(PathPattern { variable: path_var, segments: vec![segment] }))
}

fn parse_pattern_list(c: &mut Cursor) -> Result<Pattern, String> {
    let mut nodes = Vec::new();
    let mut paths = Vec::new();
    loop {
        match parse_match_pattern(c)? {
            MatchItem::Node(n) => nodes.push(n),
            MatchItem::Path(p) => paths.push(p),
        }
        if matches!(c.peek(), Some(Tok::Comma)) {
            c.next();
        } else {
            break;
        }
    }
    Ok(Pattern { nodes, relations: Vec::new(), paths })
}

// ====================================================================== //
// SET operation parser
// ====================================================================== //

fn parse_set_ops(c: &mut Cursor) -> Result<Vec<SetOperation>, String> {
    let mut ops = Vec::new();
    loop {
        let var = match c.next() {
            Some(Tok::Word(_, w)) => w.to_lowercase(),
            t => return Err(format!("expected variable in SET, got {t:?}")),
        };
        match c.peek().cloned() {
            Some(Tok::Dot) => {
                c.next();
                let prop = match c.next() {
                    Some(Tok::Word(_, p)) => p.to_lowercase(),
                    t => return Err(format!("expected property after `.` in SET, got {t:?}")),
                };
                match c.next() {
                    Some(Tok::Eq) => {}
                    t => return Err(format!("expected `=` in SET property, got {t:?}")),
                }
                let value = parse_expr(c)?;
                ops.push(SetOperation::Property { variable: var, property: prop, value });
            }
            Some(Tok::Colon) => {
                c.next();
                let label = match c.next() {
                    Some(Tok::Word(_, l)) => l,
                    t => return Err(format!("expected label in SET, got {t:?}")),
                };
                ops.push(SetOperation::Label { variable: var, label });
            }
            t => return Err(format!("expected `.prop =` or `:Label` in SET, got {t:?}")),
        }
        if matches!(c.peek(), Some(Tok::Comma)) {
            c.next();
        } else {
            break;
        }
    }
    Ok(ops)
}

// ====================================================================== //
// Top-level clause parser — mutates `q` directly instead of emitting code
// ====================================================================== //

fn apply_clauses(c: &mut Cursor, q: &mut Query) -> Result<(), String> {
    while !c.at_end() {
        match c.peek().cloned() {
            Some(Tok::Word(ref w, _)) if w == "MATCH" || w == "OPTIONAL" => {
                let optional = if c.eat_word("OPTIONAL") {
                    c.expect_word("MATCH")?;
                    true
                } else {
                    c.expect_word("MATCH")?;
                    false
                };
                let pattern = parse_pattern_list(c)?;
                *q = q.clone().expand(ExpandStep { pattern, optional });
            }

            Some(Tok::Word(ref w, _)) if w == "WHERE" => {
                c.next();
                let expr = parse_expr(c)?;
                *q = q.clone().filter(expr);
            }

            Some(Tok::Word(ref w, _)) if w == "RETURN" || w == "WITH" => {
                c.next();
                let distinct = c.eat_word("DISTINCT");
                let mut items = Vec::new();

                loop {
                    if c.at_end() || c.is_clause_start() {
                        break;
                    }
                    if matches!(c.peek(), Some(Tok::Word(w, _)) if w == "ORDER") {
                        break;
                    }
                    if matches!(c.peek(), Some(Tok::Comma)) {
                        c.next();
                        continue;
                    }
                    let expression = parse_expr(c)?;
                    let alias = if c.eat_word("AS") {
                        match c.next() {
                            Some(Tok::Word(_, a)) => Some(a),
                            t => return Err(format!("expected alias after AS, got {t:?}")),
                        }
                    } else {
                        None
                    };
                    items.push(ProjectionItem { expression, alias });
                }

                let mut order_by = Vec::new();
                if matches!(c.peek(), Some(Tok::Word(w, _)) if w == "ORDER") {
                    c.next();
                    c.expect_word("BY")?;
                    loop {
                        if matches!(c.peek(), Some(Tok::Comma)) {
                            c.next();
                        }
                        if c.at_end() || c.is_clause_start() {
                            break;
                        }
                        if matches!(c.peek(), Some(Tok::Word(w, _)) if matches!(w.as_str(), "SKIP" | "LIMIT")) {
                            break;
                        }
                        let expression = parse_expr(c)?;
                        let ascending = if c.eat_word("DESC") {
                            false
                        } else {
                            c.eat_word("ASC");
                            true
                        };
                        order_by.push(OrderBy { expression, ascending });
                    }
                }

                *q = q.clone().project(Projection { distinct, items, order_by, is_with: w == "WITH" });
            }

            Some(Tok::Word(ref w, _)) if w == "SKIP" => {
                c.next();
                let expr = parse_expr(c)?;
                *q = q.clone().paginate(Pagination { skip: Some(expr), limit: None });
            }

            Some(Tok::Word(ref w, _)) if w == "LIMIT" => {
                c.next();
                let expr = parse_expr(c)?;
                *q = q.clone().paginate(Pagination { skip: None, limit: Some(expr) });
            }

            Some(Tok::Word(ref w, _)) if w == "CREATE" => {
                c.next();
                let pattern = parse_pattern_list(c)?;
                *q = q.clone().create(CreateStep { pattern });
            }

            Some(Tok::Word(ref w, _)) if w == "MERGE" => {
                c.next();
                let item = parse_match_pattern(c)?;
                let pattern = match item {
                    MatchItem::Node(n) => Pattern { nodes: vec![n], relations: Vec::new(), paths: Vec::new() },
                    MatchItem::Path(p) => Pattern { nodes: Vec::new(), relations: Vec::new(), paths: vec![p] },
                };

                let mut on_create = Vec::new();
                let mut on_match = Vec::new();

                while matches!(c.peek(), Some(Tok::Word(w, _)) if w == "ON") {
                    c.next();
                    match c.next() {
                        Some(Tok::Word(ref kw, _)) if kw == "CREATE" => {
                            c.expect_word("SET")?;
                            on_create = parse_set_ops(c)?;
                        }
                        Some(Tok::Word(ref kw, _)) if kw == "MATCH" => {
                            c.expect_word("SET")?;
                            on_match = parse_set_ops(c)?;
                        }
                        t => return Err(format!("expected CREATE or MATCH after ON, got {t:?}")),
                    }
                }

                *q = q.clone().merge(MergeStep { pattern, on_create, on_match });
            }

            Some(Tok::Word(ref w, _)) if w == "SET" => {
                c.next();
                let operations = parse_set_ops(c)?;
                *q = q.clone().set(SetClause { operations });
            }

            Some(Tok::Word(ref w, _)) if w == "DETACH" => {
                c.next();
                c.expect_word("DELETE")?;
                let mut variables = Vec::new();
                loop {
                    match c.next() {
                        Some(Tok::Word(_, v)) => variables.push(v.to_lowercase()),
                        t => return Err(format!("expected variable in DETACH DELETE, got {t:?}")),
                    }
                    if matches!(c.peek(), Some(Tok::Comma)) {
                        c.next();
                    } else {
                        break;
                    }
                }
                *q = q.clone().delete(DeleteStep { variables, detach: true });
            }

            Some(Tok::Word(ref w, _)) if w == "DELETE" => {
                c.next();
                let mut variables = Vec::new();
                loop {
                    match c.next() {
                        Some(Tok::Word(_, v)) => variables.push(v.to_lowercase()),
                        t => return Err(format!("expected variable in DELETE, got {t:?}")),
                    }
                    if matches!(c.peek(), Some(Tok::Comma)) {
                        c.next();
                    } else {
                        break;
                    }
                }
                *q = q.clone().delete(DeleteStep { variables, detach: false });
            }

            Some(t) => return Err(format!("unexpected token at top level: {t:?}")),
            None => break,
        }
    }

    Ok(())
}