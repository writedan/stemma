/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

/// Parse a Cypher string literal at compile time and return a [`Query`].
///
/// Supports: `MATCH`, `OPTIONAL MATCH`, `WHERE`, `RETURN`, `WITH`,
/// `ORDER BY`, `SKIP`, `LIMIT`, `CREATE`, `MERGE`, `ON CREATE SET`,
/// `ON MATCH SET`, `SET`, `DELETE`, `DETACH DELETE`.
///
/// Parameters (`$name`) are left as [`PropertyValueOrParam::Parameter`]
/// references — bind values by chaining `.param()` on the returned [`Query`]:
#[macro_export]
#[crabtime::expression]
fn query(src: String) -> String {
    let src = src.trim().trim_matches('"');

    // Tokenizer
    // ================================================================== //

    #[derive(Debug, Clone, PartialEq)]
    enum Tok {
        Word(String, String),   // (uppercase for matching, original for output)
        Param(String),      // $name
        Str(String),        // "..." or '...'
        Int(i64),
        Float(f64),
        Bool(bool),
        Null,
        LParen,             // (
        RParen,             // )
        LBrace,             // {
        RBrace,             // }
        LBracket,           // [
        RBracket,           // ]
        Colon,              // :
        Comma,              // ,
        Dot,                // .
        Star,               // *
        Eq,                 // =
        Neq,                // <>
        Lt,                 // <
        Lte,                // <=
        Gt,                 // >
        Gte,                // >=
        Plus,               // +
        Minus,              // -
        Slash,              // /
        Arrow,              // ->
        LeftArrow,          // <-
        DotDot,             // ..
        Pipe,               // |
    }

    fn tokenize(src: &str) -> Result<Vec<Tok>, String> {
        let chars: Vec<char> = src.chars().collect();
        let mut i = 0;
        let mut out = Vec::new();

        while i < chars.len() {
            let ch = chars[i];

            // Whitespace
            if ch.is_whitespace() { i += 1; continue; }

            // Comments: // to end of line
            if ch == '/' && chars.get(i+1) == Some(&'/') {
                while i < chars.len() && chars[i] != '\n' { i += 1; }
                continue;
            }

            // String literals
            if ch == '"' || ch == '\'' {
                let quote = ch;
                i += 1;
                let mut s = String::new();
                while i < chars.len() && chars[i] != quote {
                    if chars[i] == '\\' { i += 1; }
                    if i < chars.len() { s.push(chars[i]); i += 1; }
                }
                i += 1; // closing quote
                out.push(Tok::Str(s));
                continue;
            }

            // Parameter: $ident
            if ch == '$' {
                i += 1;
                let mut name = String::new();
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    name.push(chars[i]); i += 1;
                }
                if name.is_empty() { return Err("bare `$` with no parameter name".to_string()); }
                out.push(Tok::Param(name));
                continue;
            }

            // Numbers
            if ch.is_ascii_digit() || (ch == '-' && chars.get(i+1).map(|c| c.is_ascii_digit()).unwrap_or(false)) {
                let mut num = String::new();
                if ch == '-' { num.push(ch); i += 1; }
                while i < chars.len() && chars[i].is_ascii_digit() {
                    num.push(chars[i]); i += 1;
                }
                if chars.get(i) == Some(&'.') && chars.get(i+1).map(|c| c.is_ascii_digit()).unwrap_or(false) {
                    num.push('.'); i += 1;
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        num.push(chars[i]); i += 1;
                    }
                    out.push(Tok::Float(num.parse::<f64>().map_err(|e| e.to_string())?));
                } else {
                    out.push(Tok::Int(num.parse::<i64>().map_err(|e| e.to_string())?));
                }
                continue;
            }

            // Words / keywords / identifiers
            if ch.is_alphabetic() || ch == '_' {
                let mut word = String::new();
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    word.push(chars[i]); i += 1;
                }
                let upper = word.to_uppercase();
                match upper.as_str() {
                    "TRUE"  => out.push(Tok::Bool(true)),
                    "FALSE" => out.push(Tok::Bool(false)),
                    "NULL"  => out.push(Tok::Null),
                    _       => out.push(Tok::Word(upper, word)),
                }
                continue;
            }

            // Two-char operators
            match ch {
                '<' if chars.get(i+1) == Some(&'>') => { out.push(Tok::Neq);       i += 2; continue; }
                '<' if chars.get(i+1) == Some(&'=') => { out.push(Tok::Lte);       i += 2; continue; }
                '<' if chars.get(i+1) == Some(&'-') => { out.push(Tok::LeftArrow); i += 2; continue; }
                '>' if chars.get(i+1) == Some(&'=') => { out.push(Tok::Gte);       i += 2; continue; }
                '-' if chars.get(i+1) == Some(&'>') => { out.push(Tok::Arrow);     i += 2; continue; }
                '.' if chars.get(i+1) == Some(&'.') => { out.push(Tok::DotDot);    i += 2; continue; }
                _ => {}
            }

            let tok = match ch {
                '(' => Tok::LParen,   ')' => Tok::RParen,
                '{' => Tok::LBrace,   '}' => Tok::RBrace,
                '[' => Tok::LBracket, ']' => Tok::RBracket,
                ':' => Tok::Colon,    ',' => Tok::Comma,
                '.' => Tok::Dot,      '*' => Tok::Star,
                '=' => Tok::Eq,       '<' => Tok::Lt,
                '>' => Tok::Gt,       '+' => Tok::Plus,
                '-' => Tok::Minus,    '/' => Tok::Slash,
                '|' => Tok::Pipe,
                c   => return Err(format!("unexpected character: `{c}`")),
            };
            out.push(tok);
            i += 1;
        }

        Ok(out)
    }

    // ================================================================== //
    // Cursor
    // ================================================================== //

    struct Cursor { tokens: Vec<Tok>, pos: usize }

    impl Cursor {
        fn new(tokens: Vec<Tok>) -> Self { Self { tokens, pos: 0 } }
        fn peek(&self)  -> Option<&Tok> { self.tokens.get(self.pos) }
        fn peek2(&self) -> Option<&Tok> { self.tokens.get(self.pos + 1) }
        fn peek3(&self) -> Option<&Tok> { self.tokens.get(self.pos + 2) }

        fn next(&mut self) -> Option<Tok> {
            if self.pos < self.tokens.len() {
                let t = self.tokens[self.pos].clone();
                self.pos += 1;
                Some(t)
            } else { None }
        }

        fn expect_word(&mut self, kw: &str) -> Result<(), String> {
            match self.next() {
                Some(Tok::Word(w, _)) if w == kw => Ok(()),
                Some(t) => Err(format!("expected `{kw}`, found `{t:?}`")),
                None    => Err(format!("expected `{kw}`, found end of input")),
            }
        }

        fn eat_word(&mut self, kw: &str) -> bool {
            if matches!(self.peek(), Some(Tok::Word(w, _)) if w == kw) {
                self.next(); true
            } else { false }
        }

        fn at_end(&self) -> bool { self.pos >= self.tokens.len() }

        fn word_is(&self, kw: &str) -> bool {
            matches!(self.peek(), Some(Tok::Word(w, _)) if w == kw)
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

    // ================================================================== //
    // Expression parser
    // ================================================================== //

    // Precedence (low to high): OR → AND → NOT → comparison → add/sub → mul/div → unary → atom

    fn parse_expr(c: &mut Cursor) -> Result<String, String> {
        parse_or(c)
    }

    fn parse_or(c: &mut Cursor) -> Result<String, String> {
        let mut lhs = parse_and(c)?;
        while c.eat_word("OR") {
            let rhs = parse_and(c)?;
            lhs = format!("::query_builder::pattern::Expression::Or(Box::new({lhs}), Box::new({rhs}))");
        }
        Ok(lhs)
    }

    fn parse_and(c: &mut Cursor) -> Result<String, String> {
        let mut lhs = parse_not(c)?;
        while c.eat_word("AND") {
            let rhs = parse_not(c)?;
            lhs = format!("::query_builder::pattern::Expression::And(Box::new({lhs}), Box::new({rhs}))");
        }
        Ok(lhs)
    }

    fn parse_not(c: &mut Cursor) -> Result<String, String> {
        if c.eat_word("NOT") {
            let inner = parse_not(c)?;
            return Ok(format!("::query_builder::pattern::Expression::Not(Box::new({inner}))"));
        }
        parse_comparison(c)
    }

    fn parse_comparison(c: &mut Cursor) -> Result<String, String> {
        let lhs = parse_add(c)?;
        let op_variant = match c.peek() {
            Some(Tok::Eq)  => "Eq",
            Some(Tok::Neq) => "Neq",
            Some(Tok::Lt)  => "Lt",
            Some(Tok::Lte) => "Lte",
            Some(Tok::Gt)  => "Gt",
            Some(Tok::Gte) => "Gte",
            _ => return Ok(lhs),
        };
        c.next();
        let rhs = parse_add(c)?;
        Ok(format!("::query_builder::pattern::Expression::{op_variant}(Box::new({lhs}), Box::new({rhs}))"))
    }

    fn parse_add(c: &mut Cursor) -> Result<String, String> {
        let mut lhs = parse_mul(c)?;
        loop {
            match c.peek() {
                Some(Tok::Plus)  => { c.next(); let rhs = parse_mul(c)?; lhs = format!("::query_builder::pattern::Expression::Add(Box::new({lhs}), Box::new({rhs}))"); }
                Some(Tok::Minus) => { c.next(); let rhs = parse_mul(c)?; lhs = format!("::query_builder::pattern::Expression::Sub(Box::new({lhs}), Box::new({rhs}))"); }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_mul(c: &mut Cursor) -> Result<String, String> {
        let mut lhs = parse_atom(c)?;
        loop {
            match c.peek() {
                Some(Tok::Star)  => { c.next(); let rhs = parse_atom(c)?; lhs = format!("::query_builder::pattern::Expression::Mul(Box::new({lhs}), Box::new({rhs}))"); }
                Some(Tok::Slash) => { c.next(); let rhs = parse_atom(c)?; lhs = format!("::query_builder::pattern::Expression::Div(Box::new({lhs}), Box::new({rhs}))"); }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_atom(c: &mut Cursor) -> Result<String, String> {
        match c.peek().cloned() {

            // Null literal
            Some(Tok::Null) => { c.next(); Ok("::query_builder::pattern::Expression::Literal(::query_builder::pattern::PropertyValueOrParam::Literal(::query_builder::pattern::PropertyValue::Null))".to_string()) }

            // Boolean literal
            Some(Tok::Bool(b)) => { c.next(); Ok(format!("::query_builder::pattern::Expression::Literal(::query_builder::pattern::PropertyValueOrParam::Literal(::query_builder::pattern::PropertyValue::Boolean({b})))")) }

            // Integer literal
            Some(Tok::Int(n)) => { c.next(); Ok(format!("::query_builder::pattern::Expression::Literal(::query_builder::pattern::PropertyValueOrParam::Literal(::query_builder::pattern::PropertyValue::Integer({n}i64)))")) }

            // Float literal
            Some(Tok::Float(f)) => { c.next(); Ok(format!("::query_builder::pattern::Expression::Literal(::query_builder::pattern::PropertyValueOrParam::Literal(::query_builder::pattern::PropertyValue::Float({f}f64)))")) }

            // String literal
            Some(Tok::Str(s)) => { c.next(); Ok(format!("::query_builder::pattern::Expression::Literal(::query_builder::pattern::PropertyValueOrParam::Literal(::query_builder::pattern::PropertyValue::String(\"{s}\".to_string())))")) }

            // Parameter: $name
            Some(Tok::Param(name)) => { c.next(); Ok(format!("::query_builder::pattern::Expression::Parameter(\"{name}\".to_string())")) }

            // Parenthesised expression
            Some(Tok::LParen) => {
                c.next();
                let inner = parse_expr(c)?;
                match c.next() {
                    Some(Tok::RParen) => Ok(inner),
                    _ => Err("expected `)` to close expression".to_string()),
                }
            }

            // Word — could be: keyword function, list predicate, variable, property
            Some(Tok::Word(ref w, ref orig)) => {
                let upper = w.clone();

                // List predicates: ALL/ANY/SINGLE/NONE (var IN expr WHERE expr)
                if matches!(upper.as_str(), "ALL" | "ANY" | "SINGLE" | "NONE") {
                    let variant = match upper.as_str() {
                        "ALL"    => "All",
                        "ANY"    => "Any",
                        "SINGLE" => "Single",
                        "NONE"   => "None",
                        _        => unreachable!(),
                    };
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
                    return Ok(format!(
                        "::query_builder::pattern::Expression::{variant} {{ variable: \"{var}\".to_string(), collection: Box::new({coll}), predicate: Box::new({pred}) }}"
                    ));
                }

                // Built-in graph functions: NODES, LENGTH
                if upper == "NODES" {
                    c.next();
                    match c.next() { Some(Tok::LParen) => {} t => return Err(format!("expected `(` after NODES, got {t:?}")) }
                    let inner = parse_expr(c)?;
                    match c.next() { Some(Tok::RParen) => {} t => return Err(format!("expected `)` to close NODES(...), got {t:?}")) }
                    return Ok(format!("::query_builder::pattern::Expression::Nodes(Box::new({inner}))"));
                }
                if upper == "LENGTH" {
                    c.next();
                    match c.next() { Some(Tok::LParen) => {} t => return Err(format!("expected `(` after LENGTH, got {t:?}")) }
                    let inner = parse_expr(c)?;
                    match c.next() { Some(Tok::RParen) => {} t => return Err(format!("expected `)` to close LENGTH(...), got {t:?}")) }
                    return Ok(format!("::query_builder::pattern::Expression::Length(Box::new({inner}))"));
                }

                // General function call: name(arg, ...)
                if matches!(c.peek2(), Some(Tok::LParen)) {
                    let fname = upper.to_lowercase();
                    c.next(); // consume function name
                    c.next(); // consume `(`
                    let mut args = Vec::new();
                    while !matches!(c.peek(), Some(Tok::RParen) | None) {
                        if matches!(c.peek(), Some(Tok::Comma)) { c.next(); continue; }
                        args.push(parse_expr(c)?);
                    }
                    match c.next() { Some(Tok::RParen) => {} t => return Err(format!("expected `)` to close {fname}(...), got {t:?}")) }
                    let args_code = args.join(", ");
                    return Ok(format!(
                        "::query_builder::pattern::Expression::Function {{ name: \"{fname}\".to_string(), args: vec![{args_code}] }}"
                    ));
                }

                // Variable or Property (n or n.prop)
                let var_name = orig.clone();
                c.next();
                if matches!(c.peek(), Some(Tok::Dot)) {
                    c.next(); // consume `.`
                    let prop = match c.next() {
                        Some(Tok::Word(_, p)) => p.to_lowercase(),
                        t => return Err(format!("expected property name after `.`, got {t:?}")),
                    };
                    return Ok(format!(
                        "::query_builder::pattern::Expression::Property {{ variable: \"{var_name}\".to_string(), property: \"{prop}\".to_string() }}"
                    ));
                }

                Ok(format!("::query_builder::pattern::Expression::Variable(\"{var_name}\".to_string())"))
            }

            t => Err(format!("unexpected token in expression: {t:?}")),
        }
    }

    // ================================================================== //
    // Pattern parsers
    // ================================================================== //

    // Parse a property map: { key: value, key: $param, ... }
    fn parse_props(c: &mut Cursor) -> Result<String, String> {
        // Expects LBrace already consumed
        let mut entries = Vec::new();
        while !matches!(c.peek(), Some(Tok::RBrace) | None) {
            if matches!(c.peek(), Some(Tok::Comma)) { c.next(); continue; }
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
                    format!("::query_builder::pattern::PropertyValueOrParam::Parameter(\"{name}\".to_string())")
                }
                Some(Tok::Str(s)) => {
                    c.next();
                    format!("::query_builder::pattern::PropertyValueOrParam::Literal(::query_builder::pattern::PropertyValue::String(\"{s}\".to_string()))")
                }
                Some(Tok::Int(n)) => {
                    c.next();
                    format!("::query_builder::pattern::PropertyValueOrParam::Literal(::query_builder::pattern::PropertyValue::Integer({n}i64))")
                }
                Some(Tok::Float(f)) => {
                    c.next();
                    format!("::query_builder::pattern::PropertyValueOrParam::Literal(::query_builder::pattern::PropertyValue::Float({f}f64))")
                }
                Some(Tok::Bool(b)) => {
                    c.next();
                    format!("::query_builder::pattern::PropertyValueOrParam::Literal(::query_builder::pattern::PropertyValue::Boolean({b}))")
                }
                Some(Tok::Null) => {
                    c.next();
                    "::query_builder::pattern::PropertyValueOrParam::Literal(::query_builder::pattern::PropertyValue::Null)".to_string()
                }
                t => return Err(format!("unsupported property value for key `{key}`: {t:?}")),
            };
            entries.push(format!("m.insert(\"{key}\".to_string(), {val});"));
        }
        match c.next() {
            Some(Tok::RBrace) => {}
            t => return Err(format!("expected `}}` to close property map, got {t:?}")),
        }
        Ok(format!("{{ let mut m = ::std::collections::HashMap::new(); {} m }}", entries.join(" ")))
    }

    // Parse a node pattern: (var:Label {props}) — LParen already consumed
    fn parse_node_pattern(c: &mut Cursor) -> Result<String, String> {
        let mut variable = "None".to_string();
        let mut label    = "None".to_string();
        let mut props    = "::std::collections::HashMap::new()".to_string();

        // Optional variable
        if let Some(Tok::Word(_, w)) = c.peek().cloned() {
            if !matches!(c.peek2(), Some(Tok::Colon) | Some(Tok::RParen) | Some(Tok::LBrace) | Some(Tok::Comma)) {
                // Not a label-only or empty node
            }
            // Variable is any word not followed by nothing suspicious
            let lower = w.to_lowercase();
            c.next();
            variable = format!("Some(\"{lower}\".to_string())");
        }

        // Optional :Label
        if matches!(c.peek(), Some(Tok::Colon)) {
            c.next();
            match c.next() {
                Some(Tok::Word(_, l)) => {
                    let orig = l.clone(); // preserve original case for labels
                    label = format!("Some(\"{orig}\".to_string())");
                }
                t => return Err(format!("expected label after `:`, got {t:?}")),
            }
        }

        // Optional {props}
        if matches!(c.peek(), Some(Tok::LBrace)) {
            c.next();
            props = parse_props(c)?;
        }

        // Consume RParen
        match c.next() {
            Some(Tok::RParen) => {}
            t => return Err(format!("expected `)` to close node pattern, got {t:?}")),
        }

        Ok(format!(
            "::query_builder::pattern::NodePattern {{ variable: {variable}, label: {label}, properties: {props} }}"
        ))
    }

    // Parse relation content: [var:LABEL *min..max {props}] — LBracket consumed
    // Returns (variable, label, props, length_code)
    fn parse_rel_content(c: &mut Cursor) -> Result<(String, String, String, String), String> {
        let mut variable = "None".to_string();
        let mut label    = "None".to_string();
        let mut props    = "::std::collections::HashMap::new()".to_string();
        let mut length   = "None".to_string();

        // Optional variable
        if let Some(Tok::Word(_, w)) = c.peek().cloned() {
            let lower = w.to_lowercase();
            c.next();
            variable = format!("Some(\"{lower}\".to_string())");
        }

        // Optional :LABEL
        if matches!(c.peek(), Some(Tok::Colon)) {
            c.next();
            match c.next() {
                Some(Tok::Word(_, l)) => { label = format!("Some(\"{l}\".to_string())"); }
                t => return Err(format!("expected relation label after `:`, got {t:?}")),
            }
        }

        // Optional length: * or *n or *n..m or *..m or *n..
        if matches!(c.peek(), Some(Tok::Star)) {
            c.next();
            let min = if let Some(Tok::Int(n)) = c.peek().cloned() { c.next(); format!("Some({n}usize)") } else { "None".to_string() };
            let max = if matches!(c.peek(), Some(Tok::DotDot)) {
                c.next();
                if let Some(Tok::Int(n)) = c.peek().cloned() { c.next(); format!("Some({n}usize)") } else { "None".to_string() }
            } else { "None".to_string() };
            length = format!("Some(::query_builder::pattern::RelationLength {{ min: {min}, max: {max} }})");
        }

        // Optional {props}
        if matches!(c.peek(), Some(Tok::LBrace)) {
            c.next();
            props = parse_props(c)?;
        }

        match c.next() {
            Some(Tok::RBracket) => {}
            t => return Err(format!("expected `]` to close relation pattern, got {t:?}")),
        }

        Ok((variable, label, props, length))
    }

    // Parse a full path or node pattern from a MATCH clause.
    // Returns (is_path, path_var_opt, code) where code is either a
    // NodePattern code or a PathPattern code, plus an optional standalone
    // RelationPattern code.
    //
    // Formats handled:
    //   (n:Label)                        → single node
    //   (a)-[r:REL]->(b)                 → standalone relation
    //   p = (a)-[*]-(b)                  → named path
    //   (a)-[r:REL*1..3]->(b)            → path
    fn parse_match_pattern(c: &mut Cursor) -> Result<Vec<String>, String> {
        // Check for path variable: WORD =
        let path_var = if matches!(c.peek(), Some(Tok::Word(_, _))) && matches!(c.peek2(), Some(Tok::Eq)) {
            let v = match c.next() { Some(Tok::Word(_, orig)) => orig.to_lowercase(), _ => unreachable!() };
            c.next(); // consume `=`
            Some(v)
        } else {
            None
        };

        // Parse opening node
        match c.next() {
            Some(Tok::LParen) => {}
            t => return Err(format!("expected `(` to start node pattern, got {t:?}")),
        }
        let from_node = parse_node_pattern(c)?;

        // If no relation follows, it's a plain node pattern
        let rel_start = match c.peek() {
            Some(Tok::Minus) | Some(Tok::LeftArrow) => true,
            Some(Tok::Arrow) => true,
            _ => false,
        };

        if !rel_start {
            // Standalone node
            return Ok(vec![format!("__nodes__.push({from_node});")]);
        }

        // Parse relation segment
        let direction = match c.peek() {
            Some(Tok::LeftArrow) => { c.next(); "Incoming" }
            Some(Tok::Minus)     => { c.next(); "Either_or_Outgoing" } // resolved below
            Some(Tok::Arrow)     => { c.next(); return Err("-> without opening [-] not valid".to_string()) }
            _ => return Err("expected relation".to_string()),
        };

        // Consume `[` if present
        let (var, lbl, props, length) = if matches!(c.peek(), Some(Tok::LBracket)) {
            c.next();
            parse_rel_content(c)?
        } else {
            ("None".to_string(), "None".to_string(), "::std::collections::HashMap::new()".to_string(), "None".to_string())
        };

        // After `]` (or after `-` if no bracket), determine final direction
        let final_direction = match c.peek() {
            Some(Tok::Arrow) => {
                c.next();
                if direction == "Incoming" { return Err("ambiguous direction: `<-[...]->` not valid".to_string()); }
                "Outgoing"
            }
            Some(Tok::Minus) => {
                c.next();
                if direction == "Incoming" { "Incoming" } else { "Either" }
            }
            t => return Err(format!("expected `->` or `-` after relation bracket, got {t:?}")),
        };

        // Parse closing node
        match c.next() {
            Some(Tok::LParen) => {}
            t => return Err(format!("expected `(` for destination node, got {t:?}")),
        }
        let to_node = parse_node_pattern(c)?;

        let dir_code = format!("::query_builder::pattern::Direction::{final_direction}");

        if let Some(pvar) = path_var {
            // Named path → PathPattern
            let path_code = format!(
                "__paths__.push(::query_builder::pattern::PathPattern {{ \
                    variable: Some(\"{pvar}\".to_string()), \
                    segments: vec![::query_builder::pattern::PathSegmentPattern {{ \
                        from: {from_node}, \
                        relation: ::query_builder::pattern::RelationPattern {{ \
                            variable: {var}, label: {lbl}, \
                            from: None, to: None, \
                            direction: {dir_code}, \
                            properties: {props}, \
                            length: {length}, \
                        }}, \
                        to: {to_node}, \
                    }}], \
                }});"
            );
            Ok(vec![path_code])
        } else {
            // Anonymous path or standalone relation — emit as PathPattern with no variable
            let path_code = format!(
                "__paths__.push(::query_builder::pattern::PathPattern {{ \
                    variable: None, \
                    segments: vec![::query_builder::pattern::PathSegmentPattern {{ \
                        from: {from_node}, \
                        relation: ::query_builder::pattern::RelationPattern {{ \
                            variable: {var}, label: {lbl}, \
                            from: None, to: None, \
                            direction: {dir_code}, \
                            properties: {props}, \
                            length: {length}, \
                        }}, \
                        to: {to_node}, \
                    }}], \
                }});"
            );
            Ok(vec![path_code])
        }
    }

    // ================================================================== //
    // SET operation parser
    // ================================================================== //

    fn parse_set_ops(c: &mut Cursor) -> Result<Vec<String>, String> {
        let mut ops = Vec::new();
        loop {
            // n.prop = expr  OR  n:Label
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
                    let val = parse_expr(c)?;
                    ops.push(format!(
                        "::query_builder::pattern::SetOperation::Property {{ variable: \"{var}\".to_string(), property: \"{prop}\".to_string(), value: {val} }}"
                    ));
                }
                Some(Tok::Colon) => {
                    c.next();
                    let lbl = match c.next() {
                        Some(Tok::Word(_, l)) => l,
                        t => return Err(format!("expected label in SET, got {t:?}")),
                    };
                    ops.push(format!(
                        "::query_builder::pattern::SetOperation::Label {{ variable: \"{var}\".to_string(), label: \"{lbl}\".to_string() }}"
                    ));
                }
                t => return Err(format!("expected `.prop =` or `:Label` in SET, got {t:?}")),
            }
            if matches!(c.peek(), Some(Tok::Comma)) { c.next(); } else { break; }
        }
        Ok(ops)
    }

    // ================================================================== //
    // Top-level clause parser
    // ================================================================== //

    fn parse_clauses(c: &mut Cursor) -> Result<Vec<String>, String> {
        let mut steps: Vec<String> = Vec::new();

        while !c.at_end() {
            match c.peek().cloned() {

                // ---- MATCH / OPTIONAL MATCH ----------------------------
                Some(Tok::Word(ref w, _)) if w == "MATCH" || w == "OPTIONAL" => {
                    let optional = if c.eat_word("OPTIONAL") {
                        c.expect_word("MATCH")?;
                        true
                    } else {
                        c.expect_word("MATCH")?;
                        false
                    };

                    let mut node_pushes = Vec::new();
                    let mut path_pushes = Vec::new();

                    // Collect comma-separated patterns
                    loop {
                        let pushes = parse_match_pattern(c)?;
                        for push in pushes {
                            if push.contains("__nodes__") { node_pushes.push(push); }
                            else { path_pushes.push(push); }
                        }
                        if matches!(c.peek(), Some(Tok::Comma)) { c.next(); } else { break; }
                    }

                    let step = format!(
                        "__q__ = __q__.expand(::query_builder::pattern::ExpandStep {{ \
                            pattern: {{ \
                                let mut __nodes__: Vec<::query_builder::pattern::NodePattern> = Vec::new(); \
                                let mut __paths__: Vec<::query_builder::pattern::PathPattern> = Vec::new(); \
                                {} {} \
                                ::query_builder::pattern::Pattern {{ nodes: __nodes__, relations: Vec::new(), paths: __paths__ }} \
                            }}, \
                            optional: {optional}, \
                        }});",
                        node_pushes.join(" "),
                        path_pushes.join(" "),
                    );
                    steps.push(step);
                }

                // ---- WHERE ---------------------------------------------
                Some(Tok::Word(ref w, _)) if w == "WHERE" => {
                    c.next();
                    let expr = parse_expr(c)?;
                    steps.push(format!("__q__ = __q__.filter({expr});"));
                }

                // ---- RETURN / WITH -------------------------------------
                Some(Tok::Word(ref w, _)) if w == "RETURN" || w == "WITH" => {
                    c.next();
                    let distinct = c.eat_word("DISTINCT");
                    let mut items = Vec::new();

                    // Parse projection items until ORDER BY / SKIP / LIMIT / next clause / end
                    loop {
                        if c.at_end() || c.is_clause_start() { break; }
                        if matches!(c.peek(), Some(Tok::Word(w, _)) if w == "ORDER") { break; }

                        if matches!(c.peek(), Some(Tok::Comma)) { c.next(); continue; }

                        let expr = parse_expr(c)?;
                        let alias = if c.eat_word("AS") {
                            match c.next() {
                                Some(Tok::Word(_, a)) => format!("Some(\"{}\".to_string())", a),
                                t => return Err(format!("expected alias after AS, got {t:?}")),
                            }
                        } else {
                            "None".to_string()
                        };
                        items.push(format!(
                            "::query_builder::pattern::ProjectionItem {{ expression: {expr}, alias: {alias} }}"
                        ));
                    }

                    // ORDER BY
                    let mut order_by = Vec::new();
                    if matches!(c.peek(), Some(Tok::Word(w, _)) if w == "ORDER") {
                        c.next();
                        c.expect_word("BY")?;
                        loop {
                            if matches!(c.peek(), Some(Tok::Comma)) { c.next(); }
                            if c.at_end() || c.is_clause_start() { break; }
                            if matches!(c.peek(), Some(Tok::Word(w, _)) if matches!(w.as_str(), "SKIP" | "LIMIT")) { break; }

                            let expr = parse_expr(c)?;
                            let asc = if c.eat_word("DESC") { false } else { c.eat_word("ASC"); true };
                            order_by.push(format!(
                                "::query_builder::pattern::OrderBy {{ expression: {expr}, ascending: {asc} }}"
                            ));
                        }
                    }

                    let items_code   = items.join(", ");
                    let order_code   = order_by.join(", ");

                    steps.push(format!(
                        "__q__ = __q__.project(::query_builder::pattern::Projection {{ \
                            distinct: {distinct}, \
                            items: vec![{items_code}], \
                            order_by: vec![{order_code}], \
                        }});"
                    ));
                }

                // ---- SKIP ----------------------------------------------
                Some(Tok::Word(ref w, _)) if w == "SKIP" => {
                    c.next();
                    let expr = parse_expr(c)?;
                    steps.push(format!(
                        "__q__ = __q__.paginate(::query_builder::pattern::Pagination {{ skip: Some({expr}), limit: None }});"
                    ));
                }

                // ---- LIMIT ---------------------------------------------
                Some(Tok::Word(ref w, _)) if w == "LIMIT" => {
                    c.next();
                    let expr = parse_expr(c)?;
                    steps.push(format!(
                        "__q__ = __q__.paginate(::query_builder::pattern::Pagination {{ skip: None, limit: Some({expr}) }});"
                    ));
                }

                // ---- CREATE --------------------------------------------
                Some(Tok::Word(ref w, _)) if w == "CREATE" => {
                    c.next();
                    let mut node_pushes = Vec::new();
                    let mut path_pushes = Vec::new();
                    loop {
                        let pushes = parse_match_pattern(c)?;
                        for p in pushes {
                            if p.contains("__nodes__") { node_pushes.push(p); }
                            else { path_pushes.push(p); }
                        }
                        if matches!(c.peek(), Some(Tok::Comma)) { c.next(); } else { break; }
                    }
                    steps.push(format!(
                        "__q__ = __q__.create(::query_builder::pattern::CreateStep {{ \
                            pattern: {{ \
                                let mut __nodes__: Vec<::query_builder::pattern::NodePattern> = Vec::new(); \
                                let mut __paths__: Vec<::query_builder::pattern::PathPattern> = Vec::new(); \
                                {} {} \
                                ::query_builder::pattern::Pattern {{ nodes: __nodes__, relations: Vec::new(), paths: __paths__ }} \
                            }}, \
                        }});",
                        node_pushes.join(" "),
                        path_pushes.join(" "),
                    ));
                }

                // ---- MERGE ---------------------------------------------
                Some(Tok::Word(ref w, _)) if w == "MERGE" => {
                    c.next();
                    let mut node_pushes = Vec::new();
                    let mut path_pushes = Vec::new();
                    let pushes = parse_match_pattern(c)?;
                    for p in pushes {
                        if p.contains("__nodes__") { node_pushes.push(p); }
                        else { path_pushes.push(p); }
                    }

                    let mut on_create = Vec::new();
                    let mut on_match  = Vec::new();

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

                    let on_create_code = on_create.join(", ");
                    let on_match_code  = on_match.join(", ");

                    steps.push(format!(
                        "__q__ = __q__.merge(::query_builder::pattern::MergeStep {{ \
                            pattern: {{ \
                                let mut __nodes__: Vec<::query_builder::pattern::NodePattern> = Vec::new(); \
                                let mut __paths__: Vec<::query_builder::pattern::PathPattern> = Vec::new(); \
                                {} {} \
                                ::query_builder::pattern::Pattern {{ nodes: __nodes__, relations: Vec::new(), paths: __paths__ }} \
                            }}, \
                            on_create: vec![{on_create_code}], \
                            on_match:  vec![{on_match_code}], \
                        }});",
                        node_pushes.join(" "),
                        path_pushes.join(" "),
                    ));
                }

                // ---- SET -----------------------------------------------
                Some(Tok::Word(ref w, _)) if w == "SET" => {
                    c.next();
                    let ops = parse_set_ops(c)?;
                    let ops_code = ops.join(", ");
                    steps.push(format!(
                        "__q__ = __q__.set(::query_builder::pattern::SetClause {{ operations: vec![{ops_code}] }});"
                    ));
                }

                // ---- DETACH DELETE -------------------------------------
                Some(Tok::Word(ref w, _)) if w == "DETACH" => {
                    c.next();
                    c.expect_word("DELETE")?;
                    let mut vars = Vec::new();
                    loop {
                        match c.next() {
                            Some(Tok::Word(_, v)) => vars.push(format!("\"{}\".to_string()", v.to_lowercase())),
                            t => return Err(format!("expected variable in DETACH DELETE, got {t:?}")),
                        }
                        if matches!(c.peek(), Some(Tok::Comma)) { c.next(); } else { break; }
                    }
                    let vars_code = vars.join(", ");
                    steps.push(format!(
                        "__q__ = __q__.delete(::query_builder::pattern::DeleteStep {{ variables: vec![{vars_code}], detach: true }});"
                    ));
                }

                // ---- DELETE --------------------------------------------
                Some(Tok::Word(ref w, _)) if w == "DELETE" => {
                    c.next();
                    let mut vars = Vec::new();
                    loop {
                        match c.next() {
                            Some(Tok::Word(_, v)) => vars.push(format!("\"{}\".to_string()", v.to_lowercase())),
                            t => return Err(format!("expected variable in DELETE, got {t:?}")),
                        }
                        if matches!(c.peek(), Some(Tok::Comma)) { c.next(); } else { break; }
                    }
                    let vars_code = vars.join(", ");
                    steps.push(format!(
                        "__q__ = __q__.delete(::query_builder::pattern::DeleteStep {{ variables: vec![{vars_code}], detach: false }});"
                    ));
                }

                Some(t) => return Err(format!("unexpected token at top level: {t:?}")),
                None => break,
            }
        }

        Ok(steps)
    }

    // ================================================================== //
    // Entry point
    // ================================================================== //

    let tokens = match tokenize(src) {
        Ok(t) => t,
        Err(e) => panic!("query!: tokenizer error: {e}"),
    };

    let mut cursor = Cursor::new(tokens);

    let steps = match parse_clauses(&mut cursor) {
        Ok(s) => s,
        Err(e) => panic!("query!: parse error: {e}"),
    };

    let body = steps.join("\n    ");

    format!(
        "{{ \
            let mut __q__ = ::query_builder::pattern::Query::new(); \
            {body} \
            __q__ \
        }}"
    )
}