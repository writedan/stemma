//! Recursive-descent parser for the supported Cypher dialect.
//!
//! ```text
//! statement  := clause+ [';']
//! clause     := [OPTIONAL] MATCH patterns [WHERE expr]
//!             | UNWIND expr AS var
//!             | (WITH | RETURN) [DISTINCT] ('*' [',' items] | items)
//!                 [ORDER BY sort,+] [SKIP expr] [LIMIT expr] [WHERE expr]   -- WHERE: WITH only
//!             | CREATE patterns
//!             | MERGE pattern
//!             | SET var.prop '=' expr (',' ...)*
//!             | [DETACH] DELETE var (',' var)*
//! pattern    := [var '='] node (rel node)*
//! node       := '(' [var] [':' Label] [props] ')'
//! rel        := ['<'] '-' ['[' [var] [':' T ('|' [':'] T)*] ['*' [n] ['..' [m]]] [props] ']'] '-' ['>']
//! ```
//!
//! # What this pass does and does not check
//!
//! It checks *syntax only*: enough to build an unambiguous tree. Clause
//! order (`RETURN` must be last, a write needs a `WITH` before a following
//! read), scoping, variable kinds, aggregate placement, function arity and
//! `DISTINCT`-on-non-aggregate are all the job of the later `resolve` pass, so
//! every semantic rule and its message lives in one place.
//!
//! It *does* reject, with a specific `Unsupported` error, the Cypher features
//! that are outside the dialect (shortest-path patterns, multiple labels, `+=`,
//! `REMOVE`, `ON CREATE`, `UNION`, `CASE`, map literals, subscripts,
//! list comprehensions, chained comparisons, ...), so a user sees
//! "unsupported: X" rather than a confusing "expected ..." error. It parses
//! `ALL`/`ANY`/`NONE`/`SINGLE` quantifiers as a dedicated form, not as
//! ordinary function calls, since they bind a variable and use `IN`/`WHERE`
//! keywords rather than a plain argument list.
//!
//! # Expression precedence (loosest to tightest)
//!
//! `OR` < `XOR` < `AND` < `NOT` < comparison < `+ -` < `* / %` < `^` <
//! unary `+ -` < postfix `.prop`.
//!
//! "Comparison" is one non-associative level containing `= <> < <= > >=`,
//! `IN`, `STARTS WITH`, `ENDS WITH`, `CONTAINS` and `IS [NOT] NULL`, so
//! `n.a + 1 IN $xs` and `n.x IS NULL` parse the way people expect. (The
//! openCypher grammar binds the string/list/null operators tighter than
//! arithmetic; we deliberately don't, because nobody writes
//! `a + (b IS NULL)`.) Unary minus binds tighter than `^`, as in openCypher,
//! so `-2 ^ 2` is `(-2) ^ 2`.

use super::lexer::{is_reserved, tokenize, Token, TokenKind as T};
use super::{ParseError, ParseErrorKind};
use crate::ast::{
    BinaryOp, Clause, CreateClause, DeleteClause, Direction, Expr, ExprKind, Func, Hop, Ident,
    Len, Literal, LockClause, MatchClause, MergeClause, NodePattern, PathPattern, Projection, ProjectionItem,
    PropEntry, Quantifier, RelPattern, SetClause, SetItem, SortItem, Span, Statement, UnaryOp,
    UnwindClause,
};

/// Deepest allowed expression nesting (parentheses, lists, call arguments,
/// property-map values). Guards against stack overflow on adversarial input;
/// each level costs ~12 stack frames (one per precedence function), so this
/// stays comfortably inside a default 2 MB test-thread stack in debug builds.
const MAX_DEPTH: usize = 64;

/// Parses one query.
pub fn parse(src: &str) -> Result<Statement, ParseError> {
    let toks = tokenize(src)?;
    Parser {
        toks,
        pos: 0,
        end: src.len(),
        depth: 0,
    }
    .statement()
}

struct Parser {
    toks: Vec<Token>,
    pos: usize,
    /// Byte length of the source, for end-of-input spans.
    end: usize,
    depth: usize,
}

/// A comparison-level operator, as read by [`Parser::eat_predicate`].
enum Pred {
    Bin(BinaryOp),
    IsNull { negated: bool },
}

#[derive(Default)]
struct RelDetails {
    var: Option<Ident>,
    types: Vec<Ident>,
    props: Vec<PropEntry>,
    len: Option<Len>,
}

// ====================================================================== //
// Token helpers
// ====================================================================== //

fn punct_text(k: &T) -> &'static str {
    match k {
        T::LParen => "(",
        T::RParen => ")",
        T::LBrace => "{",
        T::RBrace => "}",
        T::LBracket => "[",
        T::RBracket => "]",
        T::Colon => ":",
        T::Comma => ",",
        T::Dot => ".",
        T::DotDot => "..",
        T::Semicolon => ";",
        T::Star => "*",
        T::Slash => "/",
        T::Percent => "%",
        T::Caret => "^",
        T::Pipe => "|",
        T::Plus => "+",
        T::Minus => "-",
        T::Eq => "=",
        T::Neq => "<>",
        T::Lt => "<",
        T::Lte => "<=",
        T::Gt => ">",
        T::Gte => ">=",
        _ => "?",
    }
}

/// How a token (or end of input) is named in "expected X, found Y".
fn describe(kind: Option<&T>) -> String {
    match kind {
        None => "end of input".to_string(),
        Some(T::Word(w)) => format!("`{w}`"),
        Some(T::Quoted(q)) => format!("`{q}`"),
        Some(T::Param(p)) => format!("`${p}`"),
        Some(T::Int(n)) => format!("`{n}`"),
        Some(T::Float(f)) => format!("`{f}`"),
        Some(T::Str(_)) => "a string literal".to_string(),
        Some(other) => format!("`{}`", punct_text(other)),
    }
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.toks.get(self.pos)
    }

    fn peek_kind(&self) -> Option<&T> {
        self.peek().map(|t| &t.kind)
    }

    fn peek_at(&self, n: usize) -> Option<&Token> {
        self.toks.get(self.pos + n)
    }

    /// Span of the next token, or an empty span at end of input.
    fn cur_span(&self) -> Span {
        self.peek()
            .map_or(Span::new(self.end, self.end), |t| t.span)
    }

    /// Span of the token most recently consumed.
    fn prev_span(&self) -> Span {
        if self.pos == 0 {
            Span::new(0, 0)
        } else {
            self.toks[self.pos - 1].span
        }
    }

    fn at(&self, kind: &T) -> bool {
        self.peek_kind() == Some(kind)
    }

    fn eat(&mut self, kind: &T) -> bool {
        if self.at(kind) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn at_kw(&self, kw: &str) -> bool {
        self.peek().is_some_and(|t| t.is_word(kw))
    }

    fn eat_kw(&mut self, kw: &str) -> bool {
        if self.at_kw(kw) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    /// Next token is an unquoted word or a quoted name.
    fn at_name(&self) -> bool {
        matches!(self.peek_kind(), Some(T::Word(_)) | Some(T::Quoted(_)))
    }

    fn expected(&self, what: &str) -> ParseError {
        ParseError::new(
            ParseErrorKind::Expected {
                expected: what.to_string(),
                found: describe(self.peek_kind()),
            },
            self.cur_span(),
        )
    }

    fn unsupported(&self, what: &str, span: Span) -> ParseError {
        ParseError::new(ParseErrorKind::Unsupported(what.to_string()), span)
    }

    fn expect(&mut self, kind: &T, what: &str) -> Result<Span, ParseError> {
        if self.at(kind) {
            let span = self.cur_span();
            self.pos += 1;
            Ok(span)
        } else {
            Err(self.expected(what))
        }
    }

    fn expect_kw(&mut self, kw: &str) -> Result<Span, ParseError> {
        if self.at_kw(kw) {
            let span = self.cur_span();
            self.pos += 1;
            Ok(span)
        } else {
            Err(self.expected(&format!("`{kw}`")))
        }
    }

    /// Any word (keywords included) or quoted name. Used for labels,
    /// relationship types, property keys and aliases, where keywords are
    /// legal (`n.order`, `:Match`, `AS optional`).
    fn parse_name(&mut self, what: &str) -> Result<Ident, ParseError> {
        match self.peek().cloned() {
            Some(Token {
                kind: T::Word(w),
                span,
            })
            | Some(Token {
                kind: T::Quoted(w),
                span,
            }) => {
                self.pos += 1;
                Ok(Ident::new(w, span))
            }
            _ => Err(self.expected(what)),
        }
    }

    /// A variable name: like [`parse_name`](Self::parse_name) but a bare
    /// reserved word is rejected. Backtick-quote it to use it anyway.
    fn parse_variable(&mut self, what: &str) -> Result<Ident, ParseError> {
        match self.peek().cloned() {
            Some(Token {
                kind: T::Word(w),
                span,
            }) => {
                if is_reserved(&w) {
                    return Err(reserved(w, span));
                }
                self.pos += 1;
                Ok(Ident::new(w, span))
            }
            Some(Token {
                kind: T::Quoted(w),
                span,
            }) => {
                self.pos += 1;
                Ok(Ident::new(w, span))
            }
            _ => Err(self.expected(what)),
        }
    }
}

fn reserved(word: String, span: Span) -> ParseError {
    ParseError::new(ParseErrorKind::ReservedWord(word), span)
        .with_hint("wrap it in backticks to use it as a name, e.g. `match`")
}

// ====================================================================== //
// Statement and clauses
// ====================================================================== //

impl Parser {
    fn statement(mut self) -> Result<Statement, ParseError> {
        let mut clauses = Vec::new();
        while self.peek().is_some() && !self.at(&T::Semicolon) {
            clauses.push(self.clause()?);
        }
        if clauses.is_empty() {
            return Err(self.expected("a clause such as MATCH or CREATE"));
        }
        if self.eat(&T::Semicolon) {
            if let Some(tok) = self.peek() {
                return Err(self
                    .unsupported("multiple statements", tok.span)
                    .with_hint("run each statement as its own query"));
            }
        }
        let span = clauses[0].span().to(clauses[clauses.len() - 1].span());
        Ok(Statement { clauses, span })
    }

    fn expected_clause(&self) -> ParseError {
        self.expected(
            "a clause (MATCH, OPTIONAL MATCH, UNWIND, WITH, RETURN, CREATE, MERGE, SET, DELETE, LOCK)",
        )
    }

    fn clause(&mut self) -> Result<Clause, ParseError> {
        let Some(tok) = self.peek().cloned() else {
            return Err(self.expected_clause());
        };
        let (word, orig) = match &tok.kind {
            T::Word(w) => (w.to_ascii_uppercase(), w.clone()),
            _ => return Err(self.expected_clause()),
        };
        match word.as_str() {
            "MATCH" | "OPTIONAL" => self.match_clause(),
            "UNWIND" => self.unwind_clause(),
            "WITH" => Ok(Clause::With(self.parse_projection(true)?)),
            "RETURN" => Ok(Clause::Return(self.parse_projection(false)?)),
            "CREATE" => self.create_clause(),
            "MERGE" => self.merge_clause(),
            "SET" => self.set_clause(),
            "DELETE" | "DETACH" => self.delete_clause(),
            "LOCK" => self.lock_clause(),
            "REMOVE" => Err(self
                .unsupported("`REMOVE`", tok.span)
                .with_hint("to drop a property, set it to null: `SET n.prop = null`")),
            "UNION" => Err(self
                .unsupported("`UNION`", tok.span)
                .with_hint("run the queries separately and combine the results")),
            "CALL" | "FOREACH" | "LOAD" | "USE" => {
                Err(self.unsupported(&format!("`{orig}`"), tok.span))
            }
            "WHERE" => Err(self.expected_clause().with_hint(
                "`WHERE` can only follow MATCH, OPTIONAL MATCH or WITH (not RETURN, CREATE, ...)",
            )),
            _ => Err(self.expected_clause()),
        }
    }

    fn match_clause(&mut self) -> Result<Clause, ParseError> {
        let start = self.cur_span();
        let optional = self.eat_kw("OPTIONAL");
        self.expect_kw("MATCH")?;
        let patterns = self.parse_pattern_list()?;
        let predicate = if self.eat_kw("WHERE") {
            Some(self.parse_expr()?)
        } else {
            None
        };
        Ok(Clause::Match(MatchClause {
            optional,
            patterns,
            predicate,
            span: start.to(self.prev_span()),
        }))
    }

    fn unwind_clause(&mut self) -> Result<Clause, ParseError> {
        let start = self.cur_span();
        self.expect_kw("UNWIND")?;
        let expr = self.parse_expr()?;
        self.expect_kw("AS")?;
        let var = self.parse_variable("a variable name after `AS`")?;
        Ok(Clause::Unwind(UnwindClause {
            expr,
            var,
            span: start.to(self.prev_span()),
        }))
    }

    fn lock_clause(&mut self) -> Result<Clause, ParseError> {
        let start = self.cur_span();
        self.expect_kw("LOCK")?;
        let mut targets = vec![self.parse_variable("a variable to lock")?];
        while self.eat(&T::Comma) {
            targets.push(self.parse_variable("a variable to lock")?);
        }
        Ok(Clause::Lock(LockClause {
            targets,
            span: start.to(self.prev_span()),
        }))
    }

    fn create_clause(&mut self) -> Result<Clause, ParseError> {
        let start = self.cur_span();
        self.expect_kw("CREATE")?;
        let patterns = self.parse_pattern_list()?;
        Ok(Clause::Create(CreateClause {
            patterns,
            span: start.to(self.prev_span()),
        }))
    }

    fn merge_clause(&mut self) -> Result<Clause, ParseError> {
        let start = self.cur_span();
        self.expect_kw("MERGE")?;
        let pattern = self.parse_path_pattern()?;
        if self.at_kw("ON") {
            return Err(self
                .unsupported("`ON CREATE` / `ON MATCH`", self.cur_span())
                .with_hint("run the MERGE first, then update with a separate MATCH ... SET"));
        }
        Ok(Clause::Merge(MergeClause {
            pattern,
            span: start.to(self.prev_span()),
        }))
    }

    fn set_clause(&mut self) -> Result<Clause, ParseError> {
        let start = self.cur_span();
        self.expect_kw("SET")?;
        let mut items = Vec::new();
        loop {
            let item_start = self.cur_span();
            let target = self.parse_variable("a variable to set a property on")?;
            match self.peek_kind() {
                Some(T::Dot) => {}
                Some(T::Colon) => {
                    return Err(self
                        .unsupported("setting a label", self.cur_span())
                        .with_hint("a node has exactly one label, fixed when it is created"));
                }
                Some(T::Eq) | Some(T::Plus) => {
                    return Err(self
                        .unsupported("replacing or merging a whole property map", self.cur_span())
                        .with_hint("set properties one at a time: `SET n.a = 1, n.b = 2`"));
                }
                _ => return Err(self.expected("`.` followed by a property name")),
            }
            self.pos += 1; // '.'
            let property = self.parse_name("a property name")?;
            self.expect(&T::Eq, "`=` after the property name")?;
            let value = self.parse_expr()?;
            items.push(SetItem {
                target,
                property,
                value,
                span: item_start.to(self.prev_span()),
            });
            if !self.eat(&T::Comma) {
                break;
            }
        }
        Ok(Clause::Set(SetClause {
            items,
            span: start.to(self.prev_span()),
        }))
    }

    fn delete_clause(&mut self) -> Result<Clause, ParseError> {
        let start = self.cur_span();
        let detach = self.eat_kw("DETACH");
        self.expect_kw("DELETE")?;
        let mut targets = Vec::new();
        loop {
            targets.push(self.parse_variable("a variable to delete")?);
            if !self.eat(&T::Comma) {
                break;
            }
        }
        Ok(Clause::Delete(DeleteClause {
            detach,
            targets,
            span: start.to(self.prev_span()),
        }))
    }

    /// `WITH` / `RETURN`. `WHERE` is only consumed for `WITH`; on `RETURN`
    /// it is left for [`clause`](Self::clause) to reject.
    fn parse_projection(&mut self, is_with: bool) -> Result<Projection, ParseError> {
        let start = self.cur_span();
        self.expect_kw(if is_with { "WITH" } else { "RETURN" })?;
        let distinct = self.eat_kw("DISTINCT");

        let mut star = false;
        let mut items = Vec::new();
        if self.eat(&T::Star) {
            star = true;
            if self.eat(&T::Comma) {
                items = self.parse_items()?;
            }
        } else {
            items = self.parse_items()?;
        }

        let mut order_by = Vec::new();
        if self.eat_kw("ORDER") {
            self.expect_kw("BY")?;
            loop {
                order_by.push(self.parse_sort_item()?);
                if !self.eat(&T::Comma) {
                    break;
                }
            }
        }
        let skip = if self.eat_kw("SKIP") {
            Some(self.parse_expr()?)
        } else {
            None
        };
        let limit = if self.eat_kw("LIMIT") {
            Some(self.parse_expr()?)
        } else {
            None
        };
        let predicate = if is_with && self.eat_kw("WHERE") {
            Some(self.parse_expr()?)
        } else {
            None
        };

        Ok(Projection {
            distinct,
            star,
            items,
            order_by,
            skip,
            limit,
            predicate,
            span: start.to(self.prev_span()),
        })
    }

    fn parse_items(&mut self) -> Result<Vec<ProjectionItem>, ParseError> {
        let mut items = Vec::new();
        loop {
            let expr = self.parse_expr()?;
            let alias = if self.eat_kw("AS") {
                Some(self.parse_name("an alias after `AS`")?)
            } else {
                None
            };
            let span = expr.span.to(self.prev_span());
            items.push(ProjectionItem { expr, alias, span });
            if !self.eat(&T::Comma) {
                break;
            }
        }
        Ok(items)
    }

    fn parse_sort_item(&mut self) -> Result<SortItem, ParseError> {
        let expr = self.parse_expr()?;
        let ascending = if self.eat_kw("DESC") || self.eat_kw("DESCENDING") {
            false
        } else {
            let _ = self.eat_kw("ASC") || self.eat_kw("ASCENDING");
            true
        };
        let span = expr.span.to(self.prev_span());
        Ok(SortItem {
            expr,
            ascending,
            span,
        })
    }
}

// ====================================================================== //
// Patterns
// ====================================================================== //

impl Parser {
    fn parse_pattern_list(&mut self) -> Result<Vec<PathPattern>, ParseError> {
        let mut patterns = vec![self.parse_path_pattern()?];
        while self.eat(&T::Comma) {
            patterns.push(self.parse_path_pattern()?);
        }
        Ok(patterns)
    }

    fn parse_path_pattern(&mut self) -> Result<PathPattern, ParseError> {
        // Optional path variable: `p = (a)-->(b)`.
        let var = if self.at_name() && self.peek_at(1).map(|t| &t.kind) == Some(&T::Eq) {
            let v = self.parse_variable("a path variable name")?;
            self.pos += 1; // '='
            Some(v)
        } else {
            None
        };
        if self.at_name() && (self.at_kw("shortestPath") || self.at_kw("allShortestPaths")) {
            return Err(self.unsupported("shortest-path patterns", self.cur_span()));
        }

        let start = self.parse_node()?;
        let mut hops = Vec::new();
        while matches!(self.peek_kind(), Some(T::Minus) | Some(T::Lt)) {
            let rel = self.parse_rel()?;
            let node = self.parse_node()?;
            hops.push(Hop { rel, node });
        }
        let begin = var.as_ref().map_or(start.span, |v| v.span);
        let end = hops.last().map_or(start.span, |h| h.node.span);
        Ok(PathPattern {
            var,
            start,
            hops,
            span: begin.to(end),
        })
    }

    fn parse_node(&mut self) -> Result<NodePattern, ParseError> {
        let open = self.expect(&T::LParen, "a node pattern starting with `(`")?;
        let var = if self.at_name() {
            Some(self.parse_variable("a variable name")?)
        } else {
            None
        };
        let mut labels = Vec::new();
        while self.eat(&T::Colon) {
            labels.push(self.parse_name("a label name")?);
        }
        let props = if self.at(&T::LBrace) {
            self.parse_props()?
        } else {
            Vec::new()
        };
        let close = self.expect(&T::RParen, "`)` to close the node pattern")?;
        Ok(NodePattern {
            var,
            labels,
            props,
            span: open.to(close),
        })
    }

    /// `{key: expr, ...}` — entries must be comma-separated.
    fn parse_props(&mut self) -> Result<Vec<PropEntry>, ParseError> {
        self.expect(&T::LBrace, "`{`")?;
        let mut out = Vec::new();
        if self.eat(&T::RBrace) {
            return Ok(out);
        }
        loop {
            let key = self.parse_name("a property name")?;
            self.expect(&T::Colon, "`:` after the property name")?;
            let value = self.parse_expr()?;
            out.push(PropEntry { key, value });
            if self.eat(&T::Comma) {
                continue;
            }
            self.expect(&T::RBrace, "`,` or `}`")?;
            break;
        }
        Ok(out)
    }

    /// One relationship: `-->`, `<--`, `--`, `-[...]->`, `<-[...]-`, `-[...]-`
    /// (and `<-->` / `<-[...]->`, which mean "either direction", as in
    /// Neo4j). `<`+`-` and `-`+`>` must be written with no space between.
    fn parse_rel(&mut self) -> Result<RelPattern, ParseError> {
        let start = self.cur_span();
        let left = self.at(&T::Lt);
        if left {
            let lt = self.cur_span();
            self.pos += 1;
            match self.peek().cloned() {
                Some(t) if t.kind == T::Minus && lt.is_adjacent_to(t.span) => {}
                _ => return Err(self.expected("`-` directly after `<`")),
            }
        }
        self.expect(&T::Minus, "`-`")?;

        let details = if self.at(&T::LBracket) {
            Some(self.parse_rel_details()?)
        } else {
            None
        };

        let second = self
            .expect(&T::Minus, "`-` to continue the relationship")
            .map_err(|e| {
                e.with_hint(
                    "relationships are written `-->`, `<--`, `--`, `-[...]->`, `<-[...]-` or `-[...]-`",
                )
            })?;
        let mut right = false;
        if let Some(t) = self.peek().cloned() {
            if t.kind == T::Gt {
                if !second.is_adjacent_to(t.span) {
                    return Err(self.expected("`->` with no space between `-` and `>`"));
                }
                self.pos += 1;
                right = true;
            }
        }

        let dir = match (left, right) {
            (false, true) => Direction::Outgoing,
            (true, false) => Direction::Incoming,
            // `--` and `<-->`
            _ => Direction::Either,
        };
        let d = details.unwrap_or_default();
        Ok(RelPattern {
            var: d.var,
            types: d.types,
            props: d.props,
            dir,
            len: d.len,
            span: start.to(self.prev_span()),
        })
    }

    fn parse_rel_details(&mut self) -> Result<RelDetails, ParseError> {
        self.expect(&T::LBracket, "`[`")?;
        let var = if self.at_name() {
            Some(self.parse_variable("a variable name")?)
        } else {
            None
        };
        let mut types = Vec::new();
        if self.eat(&T::Colon) {
            types.push(self.parse_name("a relationship type")?);
            while self.eat(&T::Pipe) {
                // Both `[:A|B]` and `[:A|:B]` are accepted.
                let _ = self.eat(&T::Colon);
                types.push(self.parse_name("a relationship type")?);
            }
        }
        let len = if self.at(&T::Star) {
            Some(self.parse_len()?)
        } else {
            None
        };
        let props = if self.at(&T::LBrace) {
            self.parse_props()?
        } else {
            Vec::new()
        };
        self.expect(&T::RBracket, "`]` to close the relationship pattern")?;
        Ok(RelDetails {
            var,
            types,
            props,
            len,
        })
    }

    /// `*`, `*n`, `*..m`, `*n..`, `*n..m`, normalized as documented on
    /// [`Len`].
    fn parse_len(&mut self) -> Result<Len, ParseError> {
        let star = self.expect(&T::Star, "`*`")?;
        let min = self.eat_bound()?;
        if self.eat(&T::DotDot) {
            let max = self.eat_bound()?;
            let min = min.unwrap_or(1);
            if let Some(m) = max {
                if min > m {
                    return Err(ParseError::new(
                        ParseErrorKind::InvalidRange { min, max: m },
                        star.to(self.prev_span()),
                    ));
                }
            }
            Ok(Len { min, max })
        } else {
            Ok(match min {
                Some(n) => Len::exactly(n),
                None => Len::unbounded(),
            })
        }
    }

    fn eat_bound(&mut self) -> Result<Option<u32>, ParseError> {
        if let Some(Token {
            kind: T::Int(n),
            span,
        }) = self.peek().cloned()
        {
            self.pos += 1;
            let v = u32::try_from(n)
                .map_err(|_| ParseError::new(ParseErrorKind::NumberTooLarge, span))?;
            Ok(Some(v))
        } else {
            Ok(None)
        }
    }
}

// ====================================================================== //
// Expressions
// ====================================================================== //

fn bin(op: BinaryOp, lhs: Expr, rhs: Expr) -> Expr {
    let span = lhs.span.to(rhs.span);
    Expr::new(
        ExprKind::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        },
        span,
    )
}

impl Parser {
    /// Every recursive path (parentheses, lists, call arguments, property
    /// values) goes through here, so this is where depth is bounded.
    fn parse_expr(&mut self) -> Result<Expr, ParseError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(ParseError::new(ParseErrorKind::TooDeep, self.cur_span()));
        }
        let result = self.parse_or();
        self.depth -= 1;
        result
    }

    fn parse_or(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_xor()?;
        while self.eat_kw("OR") {
            let rhs = self.parse_xor()?;
            lhs = bin(BinaryOp::Or, lhs, rhs);
        }
        Ok(lhs)
    }

    fn parse_xor(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_and()?;
        while self.eat_kw("XOR") {
            let rhs = self.parse_and()?;
            lhs = bin(BinaryOp::Xor, lhs, rhs);
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_not()?;
        while self.eat_kw("AND") {
            let rhs = self.parse_not()?;
            lhs = bin(BinaryOp::And, lhs, rhs);
        }
        Ok(lhs)
    }

    /// `NOT` prefixes are collected in a loop (not by recursion) so a long
    /// run of them can't overflow the stack.
    fn parse_not(&mut self) -> Result<Expr, ParseError> {
        let mut nots = Vec::new();
        while self.at_kw("NOT") {
            nots.push(self.cur_span());
            self.pos += 1;
        }
        let mut e = self.parse_comparison()?;
        for sp in nots.into_iter().rev() {
            let span = sp.to(e.span);
            e = Expr::new(
                ExprKind::Unary {
                    op: UnaryOp::Not,
                    operand: Box::new(e),
                },
                span,
            );
        }
        Ok(e)
    }

    fn at_predicate(&self) -> bool {
        match self.peek_kind() {
            Some(T::Eq | T::Neq | T::Lt | T::Lte | T::Gt | T::Gte) => true,
            Some(T::Word(w)) => ["IN", "CONTAINS", "STARTS", "ENDS", "IS"]
                .iter()
                .any(|k| w.eq_ignore_ascii_case(k)),
            _ => false,
        }
    }

    /// Consumes one comparison-level operator if present.
    fn eat_predicate(&mut self) -> Result<Option<Pred>, ParseError> {
        let Some(tok) = self.peek().cloned() else {
            return Ok(None);
        };
        let op = match &tok.kind {
            T::Eq => BinaryOp::Eq,
            T::Neq => BinaryOp::Neq,
            T::Lt => BinaryOp::Lt,
            T::Lte => BinaryOp::Lte,
            T::Gt => BinaryOp::Gt,
            T::Gte => BinaryOp::Gte,
            T::Word(w) => match w.to_ascii_uppercase().as_str() {
                "IN" => BinaryOp::In,
                "CONTAINS" => BinaryOp::Contains,
                "STARTS" => {
                    self.pos += 1;
                    self.expect_kw("WITH")?;
                    return Ok(Some(Pred::Bin(BinaryOp::StartsWith)));
                }
                "ENDS" => {
                    self.pos += 1;
                    self.expect_kw("WITH")?;
                    return Ok(Some(Pred::Bin(BinaryOp::EndsWith)));
                }
                "IS" => {
                    self.pos += 1;
                    let negated = self.eat_kw("NOT");
                    self.expect_kw("NULL")?;
                    return Ok(Some(Pred::IsNull { negated }));
                }
                _ => return Ok(None),
            },
            _ => return Ok(None),
        };
        self.pos += 1;
        Ok(Some(Pred::Bin(op)))
    }

    /// One non-associative comparison-level operator. `a < b < c` is
    /// rejected rather than silently parsed as `(a < b) < c`.
    fn parse_comparison(&mut self) -> Result<Expr, ParseError> {
        let lhs = self.parse_additive()?;
        let result = match self.eat_predicate()? {
            None => return Ok(lhs),
            Some(Pred::IsNull { negated }) => {
                let span = lhs.span.to(self.prev_span());
                Expr::new(
                    ExprKind::IsNull {
                        operand: Box::new(lhs),
                        negated,
                    },
                    span,
                )
            }
            Some(Pred::Bin(op)) => {
                let rhs = self.parse_additive()?;
                bin(op, lhs, rhs)
            }
        };
        if self.at_predicate() {
            return Err(self
                .unsupported("chained comparisons like `a < b < c`", self.cur_span())
                .with_hint("combine separate comparisons with AND"));
        }
        Ok(result)
    }

    fn parse_additive(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_multiplicative()?;
        loop {
            let op = match self.peek_kind() {
                Some(T::Plus) => BinaryOp::Add,
                Some(T::Minus) => BinaryOp::Sub,
                _ => break,
            };
            self.pos += 1;
            let rhs = self.parse_multiplicative()?;
            lhs = bin(op, lhs, rhs);
        }
        Ok(lhs)
    }

    fn parse_multiplicative(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_power()?;
        loop {
            let op = match self.peek_kind() {
                Some(T::Star) => BinaryOp::Mul,
                Some(T::Slash) => BinaryOp::Div,
                Some(T::Percent) => BinaryOp::Mod,
                _ => break,
            };
            self.pos += 1;
            let rhs = self.parse_power()?;
            lhs = bin(op, lhs, rhs);
        }
        Ok(lhs)
    }

    /// Left-associative, as in openCypher: `2 ^ 3 ^ 4` is `(2 ^ 3) ^ 4`.
    fn parse_power(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_unary()?;
        while self.eat(&T::Caret) {
            let rhs = self.parse_unary()?;
            lhs = bin(BinaryOp::Pow, lhs, rhs);
        }
        Ok(lhs)
    }

    /// Prefix `+`/`-`, collected in a loop. Negating a numeric literal is
    /// folded into the literal (`-1` is `Int(-1)`), which lets `SKIP`/`LIMIT`
    /// checks and backends see plain literals.
    fn parse_unary(&mut self) -> Result<Expr, ParseError> {
        let mut ops = Vec::new();
        loop {
            match self.peek_kind() {
                Some(T::Minus) => ops.push((UnaryOp::Neg, self.cur_span())),
                Some(T::Plus) => ops.push((UnaryOp::Pos, self.cur_span())),
                _ => break,
            }
            self.pos += 1;
        }
        let mut e = self.parse_postfix()?;
        for (op, sp) in ops.into_iter().rev() {
            let span = sp.to(e.span);
            let folded = match (op, &e.kind) {
                (UnaryOp::Neg, ExprKind::Literal(Literal::Int(n))) if n.checked_neg().is_some() => {
                    Some(ExprKind::Literal(Literal::Int(-*n)))
                }
                (UnaryOp::Neg, ExprKind::Literal(Literal::Float(f))) => {
                    Some(ExprKind::Literal(Literal::Float(-*f)))
                }
                _ => None,
            };
            e = match folded {
                Some(kind) => Expr::new(kind, span),
                None => Expr::new(
                    ExprKind::Unary {
                        op,
                        operand: Box::new(e),
                    },
                    span,
                ),
            };
        }
        Ok(e)
    }

    fn parse_postfix(&mut self) -> Result<Expr, ParseError> {
        let mut e = self.parse_atom()?;
        loop {
            if self.at(&T::Dot) {
                self.pos += 1;
                let key = self.parse_name("a property name")?;
                let span = e.span.to(key.span);
                e = Expr::new(ExprKind::Property(Box::new(e), key), span);
            } else if self.at(&T::LBracket) {
                return Err(self
                    .unsupported("subscripts and slices", self.cur_span())
                    .with_hint("access list elements by UNWINDing the list"));
            } else {
                break;
            }
        }
        Ok(e)
    }

    fn parse_atom(&mut self) -> Result<Expr, ParseError> {
        let Some(tok) = self.peek().cloned() else {
            return Err(self.expected("an expression"));
        };
        let span = tok.span;
        match tok.kind {
            T::Int(n) => {
                self.pos += 1;
                Ok(Expr::new(ExprKind::Literal(Literal::Int(n)), span))
            }
            T::Float(f) => {
                self.pos += 1;
                Ok(Expr::new(ExprKind::Literal(Literal::Float(f)), span))
            }
            T::Str(s) => {
                self.pos += 1;
                Ok(Expr::new(ExprKind::Literal(Literal::String(s)), span))
            }
            T::Param(p) => {
                self.pos += 1;
                Ok(Expr::new(ExprKind::Param(p), span))
            }
            T::LParen => {
                self.pos += 1;
                let inner = self.parse_expr()?;
                self.expect(&T::RParen, "`)`")?;
                Ok(inner)
            }
            T::LBracket => self.parse_list(),
            T::LBrace => Err(self
                .unsupported("map literals", span)
                .with_hint("pass values as separate parameters")),
            T::Word(w) => self.parse_word_atom(w, span),
            T::Quoted(q) => {
                self.pos += 1;
                Ok(Expr::new(ExprKind::Variable(q), span))
            }
            _ => Err(self.expected("an expression")),
        }
    }

    /// `true` / `false` / `null`, a function call, or a variable.
    fn parse_word_atom(&mut self, w: String, span: Span) -> Result<Expr, ParseError> {
        match w.to_ascii_uppercase().as_str() {
            "TRUE" => {
                self.pos += 1;
                return Ok(Expr::new(ExprKind::Literal(Literal::Bool(true)), span));
            }
            "FALSE" => {
                self.pos += 1;
                return Ok(Expr::new(ExprKind::Literal(Literal::Bool(false)), span));
            }
            "NULL" => {
                self.pos += 1;
                return Ok(Expr::new(ExprKind::Literal(Literal::Null), span));
            }
            "CASE" => return Err(self.unsupported("`CASE` expressions", span)),
            "EXISTS" if matches!(self.peek_at(1).map(|t| &t.kind), Some(T::LBrace)) => {
                self.pos += 1;
                return self.parse_exists(span);
            }
            _ => {}
        }

        if matches!(self.peek_at(1).map(|t| &t.kind), Some(T::LParen)) {
            self.pos += 1; // consume the name; `(` is next
            if let Some(q) = Quantifier::from_name(&w) {
                return self.parse_quantifier(q, span);
            }
            return self.parse_call(Ident::new(w, span));
        }
        if is_reserved(&w) {
            return Err(reserved(w, span));
        }
        self.pos += 1;
        Ok(Expr::new(ExprKind::Variable(w), span))
    }

    /// `ALL`/`ANY`/`NONE`/`SINGLE(var IN collection WHERE predicate)`. The
    /// keyword is already consumed; `(` is next.
    fn parse_quantifier(&mut self, quantifier: Quantifier, start: Span) -> Result<Expr, ParseError> {
        self.expect(&T::LParen, "`(`")?;
        let variable = self.parse_variable("a variable name")?;
        self.expect_kw("IN")?;
        let collection = self.parse_expr()?;
        self.expect_kw("WHERE")?;
        let predicate = self.parse_expr()?;
        let close = self.expect(
            &T::RParen,
            &format!("`)` to close {}(...)", quantifier.keyword()),
        )?;
        Ok(Expr::new(
            ExprKind::Quantify {
                quantifier,
                variable,
                collection: Box::new(collection),
                predicate: Box::new(predicate),
            },
            start.to(close),
        ))
    }

    /// `EXISTS { [MATCH] pattern, ... [WHERE predicate] }`. The keyword is
    /// already consumed; `{` is next.
    fn parse_exists(&mut self, start: Span) -> Result<Expr, ParseError> {
        self.expect(&T::LBrace, "`{`")?;
        self.eat_kw("MATCH");
        let patterns = self.parse_pattern_list()?;
        let predicate = if self.eat_kw("WHERE") {
            Some(Box::new(self.parse_expr()?))
        } else {
            None
        };
        let close = self.expect(&T::RBrace, "`}` to close EXISTS { ... }")?;
        Ok(Expr::new(
            ExprKind::Exists {
                patterns,
                predicate,
            },
            start.to(close),
        ))
    }

    /// Function call; the name is already consumed, `(` is next.
    fn parse_call(&mut self, name: Ident) -> Result<Expr, ParseError> {
        let Some(func) = Func::from_name(&name.name) else {
            return Err(ParseError::new(
                ParseErrorKind::UnknownFunction(name.name),
                name.span,
            )
            .with_hint(
                "supported functions: id, labels, type, coalesce, size, nodes, relationships, \
                 length, count, sum, min, max, avg, collect",
            ));
        };
        self.expect(&T::LParen, "`(`")?;

        if self.at(&T::Star) {
            if func != Func::Count {
                return Err(self.expected("an expression"));
            }
            self.pos += 1;
            let close = self.expect(&T::RParen, "`)`")?;
            return Ok(Expr::new(ExprKind::CountStar, name.span.to(close)));
        }

        let distinct = self.eat_kw("DISTINCT");
        let mut args = Vec::new();
        if !self.at(&T::RParen) {
            loop {
                args.push(self.parse_expr()?);
                if !self.eat(&T::Comma) {
                    break;
                }
            }
        }
        let close = self.expect(&T::RParen, "`,` or `)`")?;
        Ok(Expr::new(
            ExprKind::Call {
                func,
                distinct,
                args,
            },
            name.span.to(close),
        ))
    }

    fn parse_list(&mut self) -> Result<Expr, ParseError> {
        let open = self.expect(&T::LBracket, "`[`")?;
        let mut items = Vec::new();
        if !self.at(&T::RBracket) {
            loop {
                items.push(self.parse_expr()?);
                if self.eat(&T::Comma) {
                    continue;
                }
                if self.at(&T::Pipe) || self.at_kw("WHERE") {
                    return Err(self.unsupported("list comprehensions", self.cur_span()));
                }
                break;
            }
        }
        let close = self.expect(&T::RBracket, "`,` or `]`")?;
        Ok(Expr::new(ExprKind::List(items), open.to(close)))
    }
}

// ====================================================================== //
// Tests
// ====================================================================== //

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::lexer::LexErrorKind;

    // ---- helpers --------------------------------------------------------

    fn ok(src: &str) -> Statement {
        parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}:\n{}", e.render(src)))
    }

    fn err(src: &str) -> ParseError {
        parse(src).expect_err(&format!("expected {src:?} to fail"))
    }

    fn unsupported_msg(e: &ParseError) -> String {
        match &e.kind {
            ParseErrorKind::Unsupported(s) => s.clone(),
            other => panic!("expected Unsupported, got {other:?}"),
        }
    }

    fn opname(op: BinaryOp) -> &'static str {
        match op {
            BinaryOp::Or => "or",
            BinaryOp::Xor => "xor",
            BinaryOp::And => "and",
            BinaryOp::Eq => "=",
            BinaryOp::Neq => "<>",
            BinaryOp::Lt => "<",
            BinaryOp::Lte => "<=",
            BinaryOp::Gt => ">",
            BinaryOp::Gte => ">=",
            BinaryOp::In => "in",
            BinaryOp::StartsWith => "starts-with",
            BinaryOp::EndsWith => "ends-with",
            BinaryOp::Contains => "contains",
            BinaryOp::Add => "+",
            BinaryOp::Sub => "-",
            BinaryOp::Mul => "*",
            BinaryOp::Div => "/",
            BinaryOp::Mod => "%",
            BinaryOp::Pow => "^",
        }
    }

    /// S-expression rendering of an expression, for compact assertions.
    fn ex(e: &Expr) -> String {
        match &e.kind {
            ExprKind::Literal(Literal::Null) => "null".into(),
            ExprKind::Literal(Literal::Bool(b)) => b.to_string(),
            ExprKind::Literal(Literal::Int(n)) => n.to_string(),
            ExprKind::Literal(Literal::Float(f)) => f.to_string(),
            ExprKind::Literal(Literal::String(s)) => format!("{s:?}"),
            ExprKind::Param(p) => format!("${p}"),
            ExprKind::Variable(v) => v.clone(),
            ExprKind::Property(b, k) => format!("{}.{}", ex(b), k.name),
            ExprKind::List(xs) => format!(
                "[{}]",
                xs.iter().map(ex).collect::<Vec<_>>().join(",")
            ),
            ExprKind::Unary { op, operand } => {
                let n = match op {
                    UnaryOp::Not => "not",
                    UnaryOp::Neg => "neg",
                    UnaryOp::Pos => "pos",
                };
                format!("({n} {})", ex(operand))
            }
            ExprKind::Binary { op, lhs, rhs } => {
                format!("({} {} {})", opname(*op), ex(lhs), ex(rhs))
            }
            ExprKind::IsNull { operand, negated } => {
                let n = if *negated { "is-not-null" } else { "is-null" };
                format!("({n} {})", ex(operand))
            }
            ExprKind::Call {
                func,
                distinct,
                args,
            } => format!(
                "{}{}({})",
                func.name(),
                if *distinct { "!" } else { "" },
                args.iter().map(ex).collect::<Vec<_>>().join(",")
            ),
            ExprKind::CountStar => "count(*)".into(),
            ExprKind::Exists { patterns, predicate } => format!(
                "exists{{{}{}}}",
                patterns.iter().map(path).collect::<Vec<_>>().join(","),
                predicate.as_ref().map(|p| format!(" where {}", ex(p))).unwrap_or_default()
            ),
            ExprKind::Quantify {
                quantifier,
                variable,
                collection,
                predicate,
            } => format!(
                "{}({} in {} where {})",
                quantifier.keyword().to_lowercase(),
                variable.name,
                ex(collection),
                ex(predicate)
            ),
        }
    }

    /// Parses `RETURN <src>` and renders its first item.
    fn expr(src: &str) -> String {
        let st = ok(&format!("RETURN {src}"));
        match &st.clauses[0] {
            Clause::Return(p) => ex(&p.items[0].expr),
            other => panic!("expected RETURN, got {other:?}"),
        }
    }

    fn props(ps: &[PropEntry]) -> String {
        ps.iter()
            .map(|p| format!("{}={}", p.key.name, ex(&p.value)))
            .collect::<Vec<_>>()
            .join(",")
    }

    fn node(n: &NodePattern) -> String {
        let mut s = String::from("(");
        if let Some(v) = &n.var {
            s += &v.name;
        }
        for l in &n.labels {
            s += ":";
            s += &l.name;
        }
        if !n.props.is_empty() {
            s += &format!(" {{{}}}", props(&n.props));
        }
        s + ")"
    }

    fn rel(r: &RelPattern) -> String {
        let mut inner = String::new();
        if let Some(v) = &r.var {
            inner += &v.name;
        }
        if !r.types.is_empty() {
            inner += ":";
            inner += &r
                .types
                .iter()
                .map(|t| t.name.clone())
                .collect::<Vec<_>>()
                .join("|");
        }
        if let Some(l) = r.len {
            inner += &format!("*{}..{}", l.min, l.max.map_or(String::new(), |m| m.to_string()));
        }
        if !r.props.is_empty() {
            inner += &format!(" {{{}}}", props(&r.props));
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

    fn path(p: &PathPattern) -> String {
        let mut s = String::new();
        if let Some(v) = &p.var {
            s += &v.name;
            s += " = ";
        }
        s += &node(&p.start);
        for h in &p.hops {
            s += &rel(&h.rel);
            s += &node(&h.node);
        }
        s
    }

    /// Parses `src` (whose first clause must be MATCH/CREATE) and renders
    /// its patterns.
    fn patterns(src: &str) -> Vec<String> {
        let st = ok(src);
        match &st.clauses[0] {
            Clause::Match(m) => m.patterns.iter().map(path).collect(),
            Clause::Create(c) => c.patterns.iter().map(path).collect(),
            other => panic!("expected MATCH/CREATE, got {other:?}"),
        }
    }

    fn proj(st: &Statement, i: usize) -> &Projection {
        match &st.clauses[i] {
            Clause::With(p) | Clause::Return(p) => p,
            other => panic!("expected WITH/RETURN, got {other:?}"),
        }
    }

    // ---- expressions ----------------------------------------------------

    #[test]
    fn arithmetic_precedence_and_associativity() {
        assert_eq!(expr("1 + 2 * 3"), "(+ 1 (* 2 3))");
        assert_eq!(expr("1 - 2 - 3"), "(- (- 1 2) 3)");
        assert_eq!(expr("(1 + 2) * 3"), "(* (+ 1 2) 3)");
        assert_eq!(expr("6 / 3 % 2"), "(% (/ 6 3) 2)");
        assert_eq!(expr("2 ^ 3 ^ 4"), "(^ (^ 2 3) 4)");
        assert_eq!(expr("2 * 3 ^ 2"), "(* 2 (^ 3 2))");
        assert_eq!(expr("1.5 * 2"), "(* 1.5 2)");
    }

    #[test]
    fn subtraction_is_not_a_negative_literal() {
        // Regression: the old lexer turned `n.age-1` into `n.age` and `-1`.
        assert_eq!(expr("n.age-1"), "(- n.age 1)");
        assert_eq!(expr("n.age - 1"), "(- n.age 1)");
    }

    #[test]
    fn unary_minus() {
        assert_eq!(expr("-1"), "-1");
        assert_eq!(expr("-a"), "(neg a)");
        assert_eq!(expr("+a"), "(pos a)");
        assert_eq!(expr("-2 ^ 2"), "(^ -2 2)"); // unary binds tighter than ^
        assert_eq!(expr("a - -1"), "(- a -1)");
    }

    #[test]
    fn logical_precedence() {
        assert_eq!(expr("a OR b AND c"), "(or a (and b c))");
        assert_eq!(expr("a OR b XOR c"), "(or a (xor b c))");
        assert_eq!(expr("a XOR b AND c"), "(xor a (and b c))");
        assert_eq!(expr("NOT a AND b"), "(and (not a) b)");
        assert_eq!(expr("NOT a = b"), "(not (= a b))");
        assert_eq!(expr("NOT NOT a"), "(not (not a))");
    }

    #[test]
    fn comparison_and_predicates() {
        assert_eq!(expr("a <> b"), "(<> a b)");
        assert_eq!(expr("a <= b"), "(<= a b)");
        assert_eq!(expr("a >= 1"), "(>= a 1)");
        assert_eq!(expr("a < -1"), "(< a -1)");
        assert_eq!(expr("x IN [1, 2]"), "(in x [1,2])");
        assert_eq!(expr("n.a + 1 IN $xs"), "(in (+ n.a 1) $xs)");
        assert_eq!(expr("n.x IS NULL"), "(is-null n.x)");
        assert_eq!(expr("n.x IS NOT NULL"), "(is-not-null n.x)");
        assert_eq!(expr("n.name STARTS WITH 'a'"), "(starts-with n.name \"a\")");
        assert_eq!(expr("n.name ENDS WITH 'z'"), "(ends-with n.name \"z\")");
        assert_eq!(expr("n.name CONTAINS 'm'"), "(contains n.name \"m\")");
        assert_eq!(
            expr("n.x IS NULL AND n.y > 1"),
            "(and (is-null n.x) (> n.y 1))"
        );
    }

    #[test]
    fn chained_comparisons_are_rejected() {
        let e = err("RETURN a < b < c");
        assert!(unsupported_msg(&e).contains("chained comparisons"));
        assert!(e.hint.as_deref().unwrap().contains("AND"));
    }

    #[test]
    fn literals_and_parameters() {
        assert_eq!(expr("NULL"), "null");
        assert_eq!(expr("True"), "true");
        assert_eq!(expr("false"), "false");
        assert_eq!(expr("'a'"), "\"a\"");
        assert_eq!(expr("$ids"), "$ids");
        assert_eq!(expr("[1, 'a', $p]"), "[1,\"a\",$p]");
        assert_eq!(expr("[]"), "[]");
    }

    #[test]
    fn property_access() {
        assert_eq!(expr("a.b.c"), "a.b.c");
        // Keywords are fine as property names.
        assert_eq!(expr("r.optional"), "r.optional");
        assert_eq!(expr("h.order"), "h.order");
        // Case is preserved.
        assert_eq!(expr("n.postalCode"), "n.postalCode");
    }

    #[test]
    fn function_calls() {
        assert_eq!(expr("count(*)"), "count(*)");
        assert_eq!(expr("COUNT(*)"), "count(*)");
        assert_eq!(expr("count(n)"), "count(n)");
        assert_eq!(expr("count(DISTINCT n)"), "count!(n)");
        assert_eq!(expr("coalesce(a, 1)"), "coalesce(a,1)");
        assert_eq!(expr("id(n)"), "id(n)");
        assert_eq!(expr("labels(n)"), "labels(n)");
        assert_eq!(expr("max(s.scheme)"), "max(s.scheme)");
        assert_eq!(expr("collect(n.name)"), "collect(n.name)");
        assert_eq!(expr("type(r)"), "type(r)");
    }

    #[test]
    fn function_errors() {
        let e = err("RETURN foo(1)");
        assert_eq!(e.kind, ParseErrorKind::UnknownFunction("foo".into()));
        assert!(e.hint.as_deref().unwrap().contains("supported functions"));

        // `*` is only valid in count(*).
        assert!(matches!(
            err("RETURN sum(*)").kind,
            ParseErrorKind::Expected { .. }
        ));
        assert!(matches!(
            err("RETURN count(DISTINCT *)").kind,
            ParseErrorKind::Expected { .. }
        ));
    }

    #[test]
    fn quantifiers() {
        assert_eq!(
            expr("ALL(x IN [1, 2] WHERE x > 0)"),
            "all(x in [1,2] where (> x 0))"
        );
        assert_eq!(
            expr("any(x IN xs WHERE x = 1)"),
            "any(x in xs where (= x 1))"
        );
        assert_eq!(
            expr("None(x IN xs WHERE x = 1)"),
            "none(x in xs where (= x 1))"
        );
        assert_eq!(
            expr("SINGLE(x IN xs WHERE x = 1)"),
            "single(x in xs where (= x 1))"
        );
        // Nested, and over a path function — the query from the design
        // discussion for detecting a simple (no repeated node) path.
        assert_eq!(
            expr("ALL(n IN nodes(p) WHERE SINGLE(m IN nodes(p) WHERE m = n))"),
            "all(n in nodes(p) where single(m in nodes(p) where (= m n)))"
        );
    }

    #[test]
    fn quantifier_errors() {
        assert!(matches!(
            err("RETURN ALL(x xs WHERE x > 0)").kind,
            ParseErrorKind::Expected { .. }
        ));
        assert!(matches!(
            err("RETURN ALL(x IN xs x > 0)").kind,
            ParseErrorKind::Expected { .. }
        ));
        assert!(matches!(
            err("RETURN ALL(x IN xs WHERE x > 0").kind,
            ParseErrorKind::Expected { .. }
        ));
        // Not followed by `(`: just a variable, same as any function name.
        assert_eq!(expr("all"), "all");
    }

    #[test]
    fn unsupported_expressions() {
        assert!(unsupported_msg(&err("RETURN {a: 1}")).contains("map literals"));
        assert!(unsupported_msg(&err("RETURN CASE WHEN a THEN 1 END")).contains("CASE"));
        assert!(unsupported_msg(&err("RETURN a[0]")).contains("subscripts"));
        assert!(unsupported_msg(&err("RETURN [x IN xs | x]")).contains("comprehensions"));
        assert!(unsupported_msg(&err("RETURN [x IN xs WHERE x]")).contains("comprehensions"));
    }

    #[test]
    fn reserved_words_are_not_variables() {
        assert_eq!(
            err("RETURN match").kind,
            ParseErrorKind::ReservedWord("match".into())
        );
        // ...but backticks make them fine, and they are never keywords.
        assert_eq!(expr("`match`"), "match");
    }

    #[test]
    fn expression_nesting_is_bounded() {
        let deep = format!("RETURN {}1{}", "(".repeat(200), ")".repeat(200));
        assert_eq!(err(&deep).kind, ParseErrorKind::TooDeep);
        let fine = format!("RETURN {}1{}", "(".repeat(20), ")".repeat(20));
        assert_eq!(expr(&fine[7..]), "1");
    }

    // ---- patterns -------------------------------------------------------

    #[test]
    fn node_patterns() {
        assert_eq!(patterns("MATCH (n)"), ["(n)"]);
        assert_eq!(patterns("MATCH ()"), ["()"]);
        assert_eq!(patterns("MATCH (n:Person)"), ["(n:Person)"]);
        assert_eq!(patterns("MATCH (:Person)"), ["(:Person)"]);
        assert_eq!(
            patterns("MATCH (n:Person {name: $n, age: 3})"),
            ["(n:Person {name=$n,age=3})"]
        );
        assert_eq!(patterns("CREATE (n:Person {})"), ["(n:Person)"]);
    }

    #[test]
    fn case_is_preserved_in_patterns() {
        assert_eq!(
            patterns("MATCH (Owner:SchemeEntity {withinScope: 1})"),
            ["(Owner:SchemeEntity {withinScope=1})"]
        );
    }

    #[test]
    fn keywords_work_as_property_keys_and_labels() {
        assert_eq!(
            patterns("MATCH (n:Match {optional: false, order: 0, match: 1})"),
            ["(n:Match {optional=false,order=0,match=1})"]
        );
    }

    #[test]
    fn backtick_names() {
        assert_eq!(
            patterns("MATCH (n:`Weird Label` {`odd key`: 1})"),
            ["(n:Weird Label {odd key=1})"]
        );
    }

    #[test]
    fn property_values_are_expressions() {
        assert_eq!(
            patterns("CREATE (b:B {name: a.name, n: 1 + 2})"),
            ["(b:B {name=a.name,n=(+ 1 2)})"]
        );
    }

    #[test]
    fn relationship_directions() {
        let st = ok("MATCH (a)-[:R]->(b), (a)<-[:R]-(b), (a)-[:R]-(b), (a)-->(b), (a)<--(b), (a)--(b), (a)<-->(b)");
        let Clause::Match(m) = &st.clauses[0] else {
            panic!()
        };
        let dirs: Vec<_> = m.patterns.iter().map(|p| p.hops[0].rel.dir).collect();
        use Direction::*;
        assert_eq!(
            dirs,
            [Outgoing, Incoming, Either, Outgoing, Incoming, Either, Either]
        );
    }

    #[test]
    fn multi_hop_chains() {
        assert_eq!(
            patterns("MATCH (a)-[:R]->(b)<-[:S]-(c)--(d)"),
            ["(a)-[:R]->(b)<-[:S]-(c)--(d)"]
        );
        assert_eq!(
            patterns("MATCH (p)-[:HAS_VALUE {name: 'events'}]->(r)-[:HAS_TARGET]->(e)"),
            ["(p)-[:HAS_VALUE {name=\"events\"}]->(r)-[:HAS_TARGET]->(e)"]
        );
    }

    #[test]
    fn comma_separated_patterns_keep_order() {
        assert_eq!(patterns("MATCH (a), (b)-[:R]->(c)"), ["(a)", "(b)-[:R]->(c)"]);
        assert_eq!(
            patterns("CREATE (a:A), (a)-[:R]->(b:B)"),
            ["(a:A)", "(a)-[:R]->(b:B)"]
        );
    }

    #[test]
    fn relationship_details() {
        assert_eq!(
            patterns("MATCH (a)-[r:HAS_VALUE {name: $n}]->(b)"),
            ["(a)-[r:HAS_VALUE {name=$n}]->(b)"]
        );
        assert_eq!(patterns("MATCH (a)-[r]->(b)"), ["(a)-[r]->(b)"]);
        // Type alternation, with and without repeated colons.
        assert_eq!(
            patterns("MATCH (n)-[:HAS_VALUE|IS_A|HAS_TARGET]->(m)"),
            ["(n)-[:HAS_VALUE|IS_A|HAS_TARGET]->(m)"]
        );
        assert_eq!(patterns("MATCH (n)-[:A|:B]->(m)"), ["(n)-[:A|B]->(m)"]);
    }

    #[test]
    fn variable_length_bounds_are_normalized() {
        let cases = [
            ("*", "*1.."),
            ("*3", "*3..3"),
            ("*..4", "*1..4"),
            ("*2..", "*2.."),
            ("*2..4", "*2..4"),
            ("*0..", "*0.."),
            ("*0..1", "*0..1"),
            ("*..", "*1.."),
        ];
        for (src, want) in cases {
            let got = patterns(&format!("MATCH (a)-[:R{src}]->(b)"));
            assert_eq!(got, [format!("(a)-[:R{want}]->(b)")], "for {src}");
        }
        assert_eq!(
            patterns("MATCH (a)-[r:R*1..3 {k: 1}]->(b)"),
            ["(a)-[r:R*1..3 {k=1}]->(b)"]
        );
        assert_eq!(patterns("MATCH (a)-[*]-(b)"), ["(a)-[*1..]-(b)"]);
    }

    #[test]
    fn invalid_ranges() {
        assert_eq!(
            err("MATCH (a)-[*3..1]->(b)").kind,
            ParseErrorKind::InvalidRange { min: 3, max: 1 }
        );
        assert_eq!(
            err("MATCH (a)-[*99999999999]->(b)").kind,
            ParseErrorKind::NumberTooLarge
        );
    }

    #[test]
    fn path_variables() {
        let src = "MATCH p = (a)-[:R*1..3]->(b) RETURN p";
        let st = ok(src);
        let Clause::Match(m) = &st.clauses[0] else {
            panic!()
        };
        assert_eq!(m.patterns[0].var.as_ref().unwrap().name, "p");
        assert_eq!(path(&m.patterns[0]), "p = (a)-[:R*1..3]->(b)");
        // The pattern's span starts at the path variable.
        assert_eq!(m.patterns[0].span.text(src), "p = (a)-[:R*1..3]->(b)");

        // Case is preserved; several per clause; mixed with plain patterns.
        assert_eq!(
            patterns("MATCH Pth = (a)--(b), (c), q = (d)-->(e) RETURN 1"),
            ["Pth = (a)--(b)", "(c)", "q = (d)-->(e)"]
        );
        // Also accepted by the other pattern clauses (resolve decides).
        assert_eq!(patterns("CREATE p = (a:A)-[:R]->(b:B)"), ["p = (a:A)-[:R]->(b:B)"]);

        // The empty property map is accepted (and constrains nothing).
        assert_eq!(patterns("MATCH p=()-[{}]-() RETURN p"), ["p = ()--()"]);
        // ...but a property map outside brackets is not valid Cypher.
        assert!(matches!(
            err("MATCH p=()-{}-() RETURN p").kind,
            ParseErrorKind::Expected { .. }
        ));
        assert_eq!(
            err("MATCH match = (a)--(b) RETURN 1").kind,
            ParseErrorKind::ReservedWord("match".into())
        );
    }

    #[test]
    fn path_functions_parse() {
        assert_eq!(expr("length(p)"), "length(p)");
        assert_eq!(expr("nodes(p)"), "nodes(p)");
        assert_eq!(expr("Relationships(p)"), "relationships(p)");
        assert_eq!(expr("size(nodes(p))"), "size(nodes(p))");
    }

    #[test]
    fn pattern_errors() {
        let st = ok("MATCH (n:A:`b c`)");
        let Clause::Match(m) = &st.clauses[0] else { panic!() };
        let labels: Vec<_> = m.patterns[0].start.labels.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(labels, ["A", "b c"]);
        let e = err("MATCH (n:A:)");
        assert!(e.to_string().contains("label"), "{e}");

        let e = err("MATCH p = shortestPath((a)-[*]-(b))");
        assert!(unsupported_msg(&e).contains("shortest-path"));

        let e = err("MATCH shortestPath((a)-[*]-(b))");
        assert!(unsupported_msg(&e).contains("shortest-path"));

        // `->` needs its leading dash.
        assert!(matches!(
            err("MATCH (a)->(b)").kind,
            ParseErrorKind::Expected { .. }
        ));
        // `<` and `-` (and `-` and `>`) must be adjacent.
        assert!(matches!(
            err("MATCH (a)< -(b)").kind,
            ParseErrorKind::Expected { .. }
        ));
        assert!(matches!(
            err("MATCH (a)-[:R]- >(b)").kind,
            ParseErrorKind::Expected { .. }
        ));
        // Two relationship types without `|`.
        assert!(matches!(
            err("MATCH (a)-[r:A:B]->(b)").kind,
            ParseErrorKind::Expected { .. }
        ));
        assert_eq!(
            err("MATCH (match)").kind,
            ParseErrorKind::ReservedWord("match".into())
        );
        assert!(matches!(
            err("MATCH (n").kind,
            ParseErrorKind::Expected { .. }
        ));
        // Trailing comma in a property map.
        assert!(matches!(
            err("MATCH (n {a: 1,})").kind,
            ParseErrorKind::Expected { .. }
        ));
        // Missing comma between entries (separators are mandatory).
        assert!(matches!(
            err("MATCH (n {a: 1 b: 2})").kind,
            ParseErrorKind::Expected { .. }
        ));
    }

    // ---- clauses --------------------------------------------------------

    #[test]
    fn a_typical_read_query() {
        let st = ok("MATCH (n:Person) WHERE n.age > 30 \
                     RETURN n.name AS name, n.age \
                     ORDER BY n.age DESC, n.name SKIP 5 LIMIT $l");
        assert_eq!(st.clauses.len(), 2);

        let Clause::Match(m) = &st.clauses[0] else {
            panic!()
        };
        assert!(!m.optional);
        assert_eq!(ex(m.predicate.as_ref().unwrap()), "(> n.age 30)");

        let r = proj(&st, 1);
        assert_eq!(r.items.len(), 2);
        assert_eq!(r.items[0].alias.as_ref().unwrap().name, "name");
        assert!(r.items[1].alias.is_none());
        assert_eq!(r.order_by.len(), 2);
        assert!(!r.order_by[0].ascending);
        assert!(r.order_by[1].ascending);
        assert_eq!(ex(r.skip.as_ref().unwrap()), "5");
        assert_eq!(ex(r.limit.as_ref().unwrap()), "$l");
        assert!(r.predicate.is_none());
    }

    #[test]
    fn optional_match_owns_its_where() {
        let st = ok("MATCH (a) OPTIONAL MATCH (a)-[:R]->(b) WHERE b.x = 1 RETURN a");
        assert_eq!(st.clauses.len(), 3);
        let Clause::Match(first) = &st.clauses[0] else {
            panic!()
        };
        let Clause::Match(second) = &st.clauses[1] else {
            panic!()
        };
        assert!(!first.optional && first.predicate.is_none());
        assert!(second.optional);
        assert_eq!(ex(second.predicate.as_ref().unwrap()), "(= b.x 1)");
    }

    #[test]
    fn with_clause_forms() {
        let st = ok("MATCH (n) WITH * RETURN n");
        let w = proj(&st, 1);
        assert!(w.star && w.items.is_empty() && !w.distinct);

        let st = ok("MATCH (n) WITH *, count(*) AS c RETURN c");
        let w = proj(&st, 1);
        assert!(w.star);
        assert_eq!(w.items.len(), 1);
        assert_eq!(ex(&w.items[0].expr), "count(*)");

        let st = ok("MATCH (n) WITH DISTINCT n ORDER BY n.x SKIP 1 LIMIT 2 WHERE n.y > 1 RETURN n");
        let w = proj(&st, 1);
        assert!(w.distinct && !w.star);
        assert_eq!(w.order_by.len(), 1);
        assert!(w.skip.is_some() && w.limit.is_some());
        assert_eq!(ex(w.predicate.as_ref().unwrap()), "(> n.y 1)");
    }

    #[test]
    fn return_forms() {
        let st = ok("MATCH (n) RETURN *");
        assert!(proj(&st, 1).star);
        let st = ok("MATCH (n) RETURN DISTINCT n.name");
        assert!(proj(&st, 1).distinct);
        // Keyword-looking aliases are fine.
        let st = ok("MATCH (r) RETURN r.optional AS optional, r.via AS via");
        let r = proj(&st, 1);
        assert_eq!(r.items[0].alias.as_ref().unwrap().name, "optional");
        assert_eq!(r.items[1].alias.as_ref().unwrap().name, "via");
    }

    #[test]
    fn where_on_return_is_rejected_with_a_hint() {
        let e = err("MATCH (n) RETURN n WHERE n.x = 1");
        assert!(matches!(e.kind, ParseErrorKind::Expected { .. }));
        assert!(e.hint.as_deref().unwrap().contains("WHERE"));
    }

    #[test]
    fn unwind() {
        let st = ok("UNWIND $ids AS x RETURN x");
        let Clause::Unwind(u) = &st.clauses[0] else {
            panic!()
        };
        assert_eq!(ex(&u.expr), "$ids");
        assert_eq!(u.var.name, "x");

        let st = ok("UNWIND [1, 2] AS x RETURN x");
        let Clause::Unwind(u) = &st.clauses[0] else {
            panic!()
        };
        assert_eq!(ex(&u.expr), "[1,2]");
    }

    #[test]
    fn create_and_set() {
        let st = ok("CREATE (n:Person {name: $p0}) SET n.scheme = $scheme, n.b = n.a + 1 RETURN n");
        let Clause::Set(s) = &st.clauses[1] else {
            panic!()
        };
        assert_eq!(s.items.len(), 2);
        assert_eq!(s.items[0].target.name, "n");
        assert_eq!(s.items[0].property.name, "scheme");
        assert_eq!(ex(&s.items[1].value), "(+ n.a 1)");
    }

    #[test]
    fn set_camel_case_property_is_preserved() {
        let st = ok("MATCH (n) SET n.postalCode = $v");
        let Clause::Set(s) = &st.clauses[1] else {
            panic!()
        };
        assert_eq!(s.items[0].property.name, "postalCode");
    }

    #[test]
    fn unsupported_set_forms() {
        assert!(unsupported_msg(&err("MATCH (n) SET n:Extra")).contains("label"));
        assert!(unsupported_msg(&err("MATCH (n) SET n += $m")).contains("property map"));
        assert!(unsupported_msg(&err("MATCH (n) SET n = $m")).contains("property map"));
    }

    #[test]
    fn merge_pattern_and_on_clauses() {
        let st = ok("MATCH (a),(b) MERGE (a)-[:HAS_VALUE {name: $n}]->(b)");
        let Clause::Merge(m) = &st.clauses[1] else {
            panic!()
        };
        assert_eq!(path(&m.pattern), "(a)-[:HAS_VALUE {name=$n}]->(b)");

        let e = err("MERGE (n:L {k: 1}) ON CREATE SET n.a = 1");
        assert!(unsupported_msg(&e).contains("ON CREATE"));
    }

    #[test]
    fn delete_forms() {
        let st = ok("MATCH (n) DETACH DELETE n");
        let Clause::Delete(d) = &st.clauses[1] else {
            panic!()
        };
        assert!(d.detach);
        assert_eq!(d.targets.len(), 1);

        let st = ok("MATCH (a)-[r]->(b) DELETE r, a");
        let Clause::Delete(d) = &st.clauses[1] else {
            panic!()
        };
        assert!(!d.detach);
        assert_eq!(
            d.targets.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            ["r", "a"]
        );
    }

    #[test]
    fn other_unsupported_clauses() {
        assert!(unsupported_msg(&err("MATCH (n) REMOVE n.x")).contains("REMOVE"));
        assert!(unsupported_msg(&err("MATCH (n) RETURN n UNION MATCH (m) RETURN m")).contains("UNION"));
        assert!(unsupported_msg(&err("CALL db.labels()")).contains("CALL"));
    }

    // ---- statements, spans, errors ----------------------------------------

    #[test]
    fn statement_termination() {
        ok("MATCH (n) RETURN n;");
        let e = err("MATCH (n) RETURN n; MATCH (m) RETURN m");
        assert!(unsupported_msg(&e).contains("multiple statements"));
    }

    #[test]
    fn empty_input_is_an_error() {
        for src in ["", "   ", "// just a comment", ";"] {
            match err(src).kind {
                ParseErrorKind::Expected { found, .. } => {
                    assert!(found == "end of input" || found == "`;`", "for {src:?}: {found}")
                }
                other => panic!("for {src:?}: {other:?}"),
            }
        }
    }

    #[test]
    fn empty_return_is_an_error() {
        assert!(matches!(err("RETURN").kind, ParseErrorKind::Expected { .. }));
        assert!(matches!(
            err("MATCH (n) RETURN n,").kind,
            ParseErrorKind::Expected { .. }
        ));
    }

    #[test]
    fn separators_are_mandatory() {
        // The old parser accepted all of these.
        assert!(parse("MATCH (n) RETURN n m").is_err());
        assert!(parse("MATCH (n) RETURN id(n n)").is_err());
        assert!(parse("MATCH (n) RETURN n.a n.b").is_err());
    }

    #[test]
    fn lex_errors_surface_as_parse_errors() {
        let e = err("MATCH (n) RETURN 'abc");
        assert_eq!(e.kind, ParseErrorKind::Lex(LexErrorKind::UnterminatedString));
    }

    #[test]
    fn spans_point_at_the_source() {
        let src = "MATCH (n:Person) RETURN n.name AS name";
        let st = ok(src);
        assert_eq!(st.span.text(src), src);
        let Clause::Match(m) = &st.clauses[0] else {
            panic!()
        };
        assert_eq!(m.span.text(src), "MATCH (n:Person)");
        assert_eq!(m.patterns[0].start.span.text(src), "(n:Person)");
        assert_eq!(m.patterns[0].start.labels[0].span.text(src), "Person");
        let r = proj(&st, 1);
        assert_eq!(r.span.text(src), "RETURN n.name AS name");
        assert_eq!(r.items[0].expr.span.text(src), "n.name");
        assert_eq!(r.items[0].span.text(src), "n.name AS name");
    }

    #[test]
    fn error_spans_and_rendering() {
        let src = "MATCH (n)\nRETURN foo(1)";
        let e = err(src);
        assert_eq!(e.span.text(src), "foo");
        let out = e.render(src);
        assert!(out.contains("2:8"), "{out}");
        assert!(out.contains("unknown function `foo`"));
        assert!(out.contains("hint: supported functions"));
    }

    // ---- real queries from schema.rs / objects.rs ---------------------------

    #[test]
    fn corpus_from_existing_code() {
        let queries = [
            // schema.rs
            "MATCH (s:SchemeEntity) RETURN max(s.scheme) AS v",
            "MATCH (e:SchemeEntity {name:$name, scheme:$scheme}) RETURN e",
            "MATCH (t:SchemeType {name:$name, scheme:$scheme}) RETURN t",
            "MATCH (e:SchemeEntity {name:$name, scheme:$scheme})-[:HAS_TARGET]->(t) \
             RETURN t.name AS name, t.scheme AS scheme",
            "MATCH (owner:SchemeEntity {name:$name, scheme:$scheme})-[r:HAS_FIELD]->(target) \
             RETURN r.name AS fieldName, r.cardinality AS cardinality, r.optional AS optional, \
                    r.via AS via, labels(target) AS targetLabels, target.name AS targetName, \
                    target.format AS targetFormat, target.scheme AS targetScheme",
            "MATCH (owner:SchemeEntity {name:$name, scheme:$scheme})-[r:INHERITS_FROM]->(target) \
             RETURN r.name AS fieldName, target.name AS targetName, target.scheme AS targetScheme",
            // `resolve`, with ANY(...) rewritten as `$entity IN labels(owner)`
            "MATCH (i:Identifier {value:$identifier})<-[:HAS_VALUE {name:'identifiers'}]-(carrier) \
             MATCH (owner)-[:IS_A*0..1]->(carrier) \
             WHERE $entity IN labels(owner) \
             RETURN owner",
            // objects.rs
            "CREATE (n:Person {name:$p0}) SET n.scheme = $scheme RETURN n",
            "CREATE (n:Person {}) SET n.scheme = $scheme RETURN n",
            "MATCH (a),(b) WHERE id(a)=$from AND id(b)=$to \
             MERGE (a)-[:HAS_VALUE {name:$name}]->(b)",
            "MATCH (a),(b) WHERE id(a)=$from AND id(b)=$to MERGE (a)-[:HAS_TARGET]->(b)",
            "MATCH (a)-[r:HAS_VALUE {name:$name}]->(b) WHERE id(a)=$from AND id(b)=$to DELETE r",
            "MATCH (n) WHERE id(n)=$id SET n.postalCode = $value",
            "MATCH (n) WHERE id(n)=$id RETURN n.tags AS tags",
            "MATCH (n) WHERE id(n)=$id RETURN n",
            "MATCH (n) WHERE id(n)=$id RETURN n.scheme AS scheme",
            "MATCH (n) WHERE id(n)=$id RETURN labels(n) AS labels",
            "MATCH (n)-[:HAS_VALUE {name:$field}]->(m) WHERE id(n)=$id RETURN m",
            "MATCH (n)-[:HAS_VALUE|IS_A|HAS_TARGET]->(m) WHERE id(n)=$id RETURN m",
            "MATCH (n)-[:HAS_VALUE {name:'identifiers'}]->(:Identifier) WHERE id(n)=$id RETURN n LIMIT 1",
            "MATCH (n) WHERE id(n)=$id DETACH DELETE n",
            "MATCH (p1),(p2) WHERE id(p1)=$p1 AND id(p2)=$p2 \
             MERGE (p1)-[:X_RELATIONSHIP {type:$variant}]->(p2)",
            "MATCH (a),(b) WHERE id(a)=$owner AND id(b)=$target \
             MERGE (a)-[:X_PARTICIPANT_IN {role:$variant}]->(b)",
            // queries proposed in the design discussion
            "MATCH (:SchemeType {scheme: $s, name: $root})-[:HAS_TYPE*]->(t:SchemeType) \
             RETURN DISTINCT t.name",
            "MATCH (:SchemeEntity {scheme: $s, name: $e})-[:HAS_DERIVED_PATH {name: $f}]->(:SchemeHop)\
             -[:NEXT*0..]->(h:SchemeHop) RETURN h.property, h.direction ORDER BY h.order",
            "MATCH (p)-[x:X_PARTICIPANT_IN]->(e) \
             MATCH (p)-[:HAS_VALUE {name:'events'}]->(r)-[:HAS_TARGET]->(e) \
             RETURN x.role, r",
            "MATCH (a) WHERE id(a) = $owner UNWIND $targets AS t MATCH (b) WHERE id(b) = t \
             MERGE (a)-[:HAS_VALUE {name: $field}]->(b)",
            "MATCH (o:SchemeEntity {name: $e})-[f:HAS_FIELD]->(t) \
             OPTIONAL MATCH (t)-[:HAS_TARGET]->(x) \
             RETURN f.name, f.cardinality, t, x",
            "MATCH (n:Person) WITH n, count(*) AS c WHERE c > 1 RETURN n, c",
        ];
        for q in queries {
            ok(q);
        }
    }
}