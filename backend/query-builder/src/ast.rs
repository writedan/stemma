//! The syntax tree for the supported Cypher dialect.
//!
//! This tree is deliberately *both* the parse result and the IR handed to
//! backends: there is no separate builder API and no lowering step. It keeps
//! exactly what the user wrote (identifier case included, anonymous nodes as
//! `None`); the `resolve` pass later validates it and fills in derived
//! information (variable kinds, generated names for anonymous nodes).
//!
//! # Dialect
//!
//! Clauses: `MATCH`, `OPTIONAL MATCH ... WHERE`, `UNWIND`, `WITH`, `RETURN`,
//! `CREATE`, `MERGE`, `SET`, `DELETE`, `DETACH DELETE`, and `LOCK` (a
//! write lock on bound nodes; see [`LockClause`]).
//!
//! Expressions include `EXISTS { pattern [WHERE predicate] }`.
//!
//! Deliberately absent (the parser rejects them with a clear message):
//! `shortestPath`, `REMOVE`, label mutation, `ON CREATE`/`ON MATCH`,
//! `UNION`, `CASE`, map literals, subscripts, list comprehensions, `CALL`,
//! `+=`.

// ====================================================================== //
// Source locations
// ====================================================================== //

/// A half-open byte range `start..end` into the original query text.
///
/// Offsets are bytes, not chars, so `&src[span.start..span.end]` is always
/// valid as long as the span came from the lexer (which only ever splits on
/// char boundaries). Lives here, not in the lexer, because every AST node
/// carries one and the dependency must point parser -> ast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    pub const fn len(&self) -> usize {
        self.end - self.start
    }

    pub const fn is_empty(&self) -> bool {
        self.end == self.start
    }

    /// The smallest span covering both `self` and `other`.
    pub fn to(self, other: Span) -> Span {
        Span {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }

    /// True when `next` begins exactly where `self` ends, with no whitespace
    /// or comment in between. The pattern parser uses this to glue the
    /// separately-lexed `<` `-` into a left arrow, and `-` `>` into a right
    /// arrow, while still rejecting `< -`.
    pub fn is_adjacent_to(self, next: Span) -> bool {
        self.end == next.start
    }

    /// The slice of `src` this span covers.
    pub fn text<'a>(&self, src: &'a str) -> &'a str {
        &src[self.start..self.end]
    }

    /// 1-based `(line, column)` of the start of the span. Columns count
    /// chars, not bytes.
    pub fn line_col(&self, src: &str) -> (usize, usize) {
        let offset = self.start.min(src.len());
        let mut line = 1;
        let mut col = 1;
        for (i, ch) in src.char_indices() {
            if i >= offset {
                break;
            }
            if ch == '\n' {
                line += 1;
                col = 1;
            } else {
                col += 1;
            }
        }
        (line, col)
    }

    /// Renders `message` against `src` with a caret underline. Every
    /// stage's error type (lex, parse, resolve, ...) delegates here so they
    /// all print the same way:
    ///
    /// ```text
    /// error: unexpected character `@`
    ///  --> 1:8
    ///   |
    /// 1 | RETURN @
    ///   |        ^
    ///   = hint: ...
    /// ```
    pub fn render(&self, src: &str, message: &str, hint: Option<&str>) -> String {
        let (line_no, col) = self.line_col(src);
        let offset = self.start.min(src.len());
        let line_start = src[..offset].rfind('\n').map_or(0, |i| i + 1);
        let line_end = src[offset..].find('\n').map_or(src.len(), |i| offset + i);
        let line_text = &src[line_start..line_end];
        let underline_end = self.end.min(line_end).max(offset);
        let width = src[offset..underline_end].chars().count().max(1);

        let gutter = line_no.to_string();
        let pad = " ".repeat(gutter.len());
        let mut out = String::new();
        out.push_str(&format!("error: {message}\n"));
        out.push_str(&format!("{pad}--> {line_no}:{col}\n"));
        out.push_str(&format!("{pad} |\n"));
        out.push_str(&format!("{gutter} | {line_text}\n"));
        out.push_str(&format!(
            "{pad} | {}{}\n",
            " ".repeat(col - 1),
            "^".repeat(width)
        ));
        if let Some(hint) = hint {
            out.push_str(&format!("{pad} = hint: {hint}\n"));
        }
        out
    }
}


// ====================================================================== //
// Root
// ====================================================================== //

/// One query: an ordered list of clauses. (Named `Statement` rather than
/// `Query` to leave `Query` free for the runtime type that carries bound
/// parameters.)
#[derive(Debug, Clone, PartialEq)]
pub struct Statement {
    pub clauses: Vec<Clause>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Clause {
    Match(MatchClause),
    Unwind(UnwindClause),
    With(Projection),
    Return(Projection),
    Create(CreateClause),
    Merge(MergeClause),
    Set(SetClause),
    Delete(DeleteClause),
    Lock(LockClause),
}

impl Clause {
    pub fn span(&self) -> Span {
        match self {
            Clause::Match(c) => c.span,
            Clause::Unwind(c) => c.span,
            Clause::With(c) | Clause::Return(c) => c.span,
            Clause::Create(c) => c.span,
            Clause::Merge(c) => c.span,
            Clause::Set(c) => c.span,
            Clause::Delete(c) => c.span,
            Clause::Lock(c) => c.span,
        }
    }

    /// True for clauses that modify the graph. Neo4j requires a `WITH`
    /// between a write clause and a following reading clause; `resolve`
    /// enforces that so any accepted text is valid on every backend.
    /// `LOCK` counts as a write: on Neo4j it is lowered to a `SET`.
    pub fn is_write(&self) -> bool {
        matches!(
            self,
            Clause::Create(_) | Clause::Merge(_) | Clause::Set(_) | Clause::Delete(_) | Clause::Lock(_)
        )
    }

    /// True for `MATCH`, `OPTIONAL MATCH` and `UNWIND`.
    pub fn is_read(&self) -> bool {
        matches!(self, Clause::Match(_) | Clause::Unwind(_))
    }
}

// ====================================================================== //
// Names
// ====================================================================== //

/// An identifier exactly as written. Case is always preserved: variables,
/// labels, relationship types and property keys are all case-sensitive.
/// Backtick quoting is resolved by the lexer, so `name` never contains the
/// surrounding backticks.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Ident {
    pub name: String,
    pub span: Span,
}

impl Ident {
    pub fn new(name: impl Into<String>, span: Span) -> Self {
        Self {
            name: name.into(),
            span,
        }
    }
}

// ====================================================================== //
// Clauses
// ====================================================================== //

/// `[OPTIONAL] MATCH pattern, pattern ... [WHERE predicate]`
///
/// For `OPTIONAL MATCH`, `predicate` belongs to the match itself: rows where
/// it fails produce nulls for the newly bound variables rather than being
/// dropped.
#[derive(Debug, Clone, PartialEq)]
pub struct MatchClause {
    pub optional: bool,
    pub patterns: Vec<PathPattern>,
    pub predicate: Option<Expr>,
    pub span: Span,
}

/// `UNWIND expr AS var`. The expression must evaluate to a list of scalars
/// (a list literal, a list parameter, or a `collect(...)` alias); `resolve`
/// enforces this.
#[derive(Debug, Clone, PartialEq)]
pub struct UnwindClause {
    pub expr: Expr,
    pub var: Ident,
    pub span: Span,
}

/// Shared shape of `WITH` and `RETURN`.
///
/// `predicate` (`WITH ... WHERE`) is only ever `Some` for `WITH`; the parser
/// rejects it on `RETURN`.
#[derive(Debug, Clone, PartialEq)]
pub struct Projection {
    pub distinct: bool,
    /// `WITH *` / `RETURN *` — carry every variable currently in scope.
    /// May be combined with extra `items` (`WITH *, count(*) AS c`).
    pub star: bool,
    pub items: Vec<ProjectionItem>,
    pub order_by: Vec<SortItem>,
    /// `SKIP`/`LIMIT` take an integer literal or a parameter (checked in
    /// `resolve`).
    pub skip: Option<Expr>,
    pub limit: Option<Expr>,
    pub predicate: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectionItem {
    pub expr: Expr,
    pub alias: Option<Ident>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SortItem {
    pub expr: Expr,
    pub ascending: bool,
    pub span: Span,
}

/// `CREATE pattern, pattern ...`
#[derive(Debug, Clone, PartialEq)]
pub struct CreateClause {
    pub patterns: Vec<PathPattern>,
    pub span: Span,
}

/// `MERGE pattern`. Matches or creates the *whole* pattern, per row.
#[derive(Debug, Clone, PartialEq)]
pub struct MergeClause {
    pub pattern: PathPattern,
    pub span: Span,
}

/// `SET var.prop = expr, ...`. Assigning `null` removes the property.
#[derive(Debug, Clone, PartialEq)]
pub struct SetClause {
    pub items: Vec<SetItem>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SetItem {
    pub target: Ident,
    pub property: Ident,
    pub value: Expr,
    pub span: Span,
}

/// `[DETACH] DELETE var, var ...`. Plain `DELETE` of a node that still has
/// relationships is an error; `DETACH DELETE` removes them first.
#[derive(Debug, Clone, PartialEq)]
pub struct DeleteClause {
    pub detach: bool,
    pub targets: Vec<Ident>,
    pub span: Span,
}

/// `LOCK var, var ...`: take a write lock on each bound node until the
/// transaction ends. Neo4j has no explicit lock statement, so the backend
/// writes a throwaway property (`SET var._lk = 0`), which takes the node's
/// write lock. A SQL backend lowers it to `SELECT ... FOR UPDATE`.
#[derive(Debug, Clone, PartialEq)]
pub struct LockClause {
    pub targets: Vec<Ident>,
    pub span: Span,
}

// ====================================================================== //
// Patterns
// ====================================================================== //

/// A chain `(a)-[r]->(b)<-[s]-(c)...`, optionally bound to a path variable
/// (`p = (a)-[r]->(b)`). A bare node `(a)` is the zero-hop case, so there is
/// no separate "node pattern vs path pattern" split and source ordering is
/// preserved. `span` covers the path variable when there is one.
#[derive(Debug, Clone, PartialEq)]
pub struct PathPattern {
    /// `p` in `p = (a)-->(b)`. Only `MATCH`/`OPTIONAL MATCH` may bind one
    /// (checked in `resolve`).
    pub var: Option<Ident>,
    pub start: NodePattern,
    pub hops: Vec<Hop>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hop {
    pub rel: RelPattern,
    pub node: NodePattern,
}

/// `(var:Label1:Label2 {key: expr, ...})`, every part optional.
///
/// A *new* node in `CREATE`/`MERGE` must have at least one label; a
/// reference to an already bound variable, like `(a)`, need not. In a
/// pattern, every listed label must be present on the node. `props`
/// preserves source order and values are full expressions
/// (`{name: a.name}`, `{scheme: $s}`).
#[derive(Debug, Clone, PartialEq)]
pub struct NodePattern {
    pub var: Option<Ident>,
    pub labels: Vec<Ident>,
    pub props: Vec<PropEntry>,
    pub span: Span,
}

/// `-[var:TYPE1|TYPE2 *len {props}]->`. Brackets are optional in the source
/// (`-->`, `--`); in that case everything here is empty/`None`.
#[derive(Debug, Clone, PartialEq)]
pub struct RelPattern {
    pub var: Option<Ident>,
    /// Alternatives; empty means "any type". `CREATE`/`MERGE` require exactly
    /// one (checked in `resolve`).
    pub types: Vec<Ident>,
    pub props: Vec<PropEntry>,
    pub dir: Direction,
    pub len: Option<Len>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PropEntry {
    pub key: Ident,
    pub value: Expr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// `-[]->`
    Outgoing,
    /// `<-[]-`
    Incoming,
    /// `-[]-`
    Either,
}

/// Variable-length bounds, already normalized by the parser:
///
/// | source   | min | max     |
/// |----------|-----|---------|
/// | `*`      | 1   | `None`  |
/// | `*3`     | 3   | `Some(3)` |
/// | `*..4`   | 1   | `Some(4)` |
/// | `*2..`   | 2   | `None`  |
/// | `*2..4`  | 2   | `Some(4)` |
/// | `*0..`   | 0   | `None`  |
///
/// A `Len` of `1..=1` written as `*1` is still `Some(Len)`, distinct from a
/// plain hop with `len: None`, so a backend can tell them apart if it wants;
/// they have the same result shape except that `[r*1]` binds a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Len {
    pub min: u32,
    pub max: Option<u32>,
}

impl Len {
    pub const fn unbounded() -> Self {
        Self { min: 1, max: None }
    }

    pub const fn exactly(n: u32) -> Self {
        Self {
            min: n,
            max: Some(n),
        }
    }
}

// ====================================================================== //
// Expressions
// ====================================================================== //

#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

impl Expr {
    pub fn new(kind: ExprKind, span: Span) -> Self {
        Self { kind, span }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    Literal(Literal),
    /// `$name`. Never interpolated: values are bound at execution time.
    Param(String),
    Variable(String),
    /// `base.key`. `base` is usually a variable, but the tree allows any
    /// expression so `n.a.b` parses (and `resolve` decides what is legal).
    Property(Box<Expr>, Ident),
    /// `[a, b, c]`. Element type restrictions are enforced in `resolve`.
    List(Vec<Expr>),
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    /// `x IS NULL` / `x IS NOT NULL`
    IsNull {
        operand: Box<Expr>,
        negated: bool,
    },
    /// A call to one of the whitelisted functions. `distinct` is only
    /// meaningful (and only accepted) for aggregates: `count(DISTINCT x)`.
    Call {
        func: Func,
        distinct: bool,
        args: Vec<Expr>,
    },
    /// `count(*)`
    CountStar,
    /// `EXISTS { pattern, ... [WHERE predicate] }`: true if the patterns
    /// match at least once. Variables already in scope are visible inside;
    /// variables the patterns introduce are local to the braces.
    Exists {
        patterns: Vec<PathPattern>,
        predicate: Option<Box<Expr>>,
    },
    /// `ALL(x IN collection WHERE predicate)`, and the `ANY`/`NONE`/`SINGLE`
    /// forms. `variable` is scoped to `predicate` only (and, unlike a
    /// pattern or `UNWIND` variable, never outlives the quantifier).
    Quantify {
        quantifier: Quantifier,
        variable: Ident,
        collection: Box<Expr>,
        predicate: Box<Expr>,
    },
}

/// `ALL` / `ANY` / `NONE` / `SINGLE`. The `NONE` variant is named
/// `NoMatch` (not `None`) so it can never be confused with `Option::None`
/// at a call site — the ambiguity we specifically avoided when designing
/// `Expression::None` out of the original prototype parser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quantifier {
    All,
    Any,
    NoMatch,
    Single,
}

impl Quantifier {
    /// Case-insensitive, as Cypher keywords are.
    pub fn from_name(name: &str) -> Option<Quantifier> {
        Some(match name.to_ascii_uppercase().as_str() {
            "ALL" => Quantifier::All,
            "ANY" => Quantifier::Any,
            "NONE" => Quantifier::NoMatch,
            "SINGLE" => Quantifier::Single,
            _ => return None,
        })
    }

    /// The Cypher keyword.
    pub fn keyword(self) -> &'static str {
        match self {
            Quantifier::All => "ALL",
            Quantifier::Any => "ANY",
            Quantifier::NoMatch => "NONE",
            Quantifier::Single => "SINGLE",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Literal {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    String(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Not,
    /// Unary `-`
    Neg,
    /// Unary `+`
    Pos,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    // Logical
    Or,
    Xor,
    And,
    // Comparison
    Eq,
    Neq,
    Lt,
    Lte,
    Gt,
    Gte,
    // Membership / string predicates
    In,
    StartsWith,
    EndsWith,
    Contains,
    // Arithmetic
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
}

/// The closed set of callable functions. Unknown names are a parse error, so
/// a backend never has to handle an arbitrary function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Func {
    Id,
    Labels,
    Type,
    Coalesce,
    Size,
    /// Path functions: the argument must be a path variable.
    Nodes,
    Relationships,
    Length,
    // Aggregates
    Count,
    Sum,
    Min,
    Max,
    Avg,
    Collect,
}

impl Func {
    /// Function names are case-insensitive in Cypher.
    pub fn from_name(name: &str) -> Option<Func> {
        Some(match name.to_ascii_lowercase().as_str() {
            "id" => Func::Id,
            "labels" => Func::Labels,
            "type" => Func::Type,
            "coalesce" => Func::Coalesce,
            "size" => Func::Size,
            "nodes" => Func::Nodes,
            "relationships" => Func::Relationships,
            "length" => Func::Length,
            "count" => Func::Count,
            "sum" => Func::Sum,
            "min" => Func::Min,
            "max" => Func::Max,
            "avg" => Func::Avg,
            "collect" => Func::Collect,
            _ => return None,
        })
    }

    /// Canonical lowercase name, for printing and error messages.
    pub fn name(self) -> &'static str {
        match self {
            Func::Id => "id",
            Func::Labels => "labels",
            Func::Type => "type",
            Func::Coalesce => "coalesce",
            Func::Size => "size",
            Func::Nodes => "nodes",
            Func::Relationships => "relationships",
            Func::Length => "length",
            Func::Count => "count",
            Func::Sum => "sum",
            Func::Min => "min",
            Func::Max => "max",
            Func::Avg => "avg",
            Func::Collect => "collect",
        }
    }

    pub fn is_aggregate(self) -> bool {
        matches!(
            self,
            Func::Count | Func::Sum | Func::Min | Func::Max | Func::Avg | Func::Collect
        )
    }

    /// `(min_args, max_args)`; `None` means unbounded.
    pub fn arity(self) -> (usize, Option<usize>) {
        match self {
            Func::Coalesce => (1, None),
            _ => (1, Some(1)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_col_counts_lines_and_chars() {
        let src = "MATCH (n)\nRETURN @";
        assert_eq!(Span::new(17, 18).line_col(src), (2, 8));
    }

    #[test]
    fn render_underlines_the_span() {
        let out = Span::new(7, 8).render("RETURN @", "unexpected character `@`", Some("nope"));
        assert!(out.contains("error: unexpected character `@`"));
        assert!(out.contains("1:8"));
        assert!(out.contains("RETURN @"));
        assert!(out.contains("       ^"));
        assert!(out.contains("hint: nope"));
    }

    #[test]
    fn render_handles_end_of_input() {
        let out = Span::new(5, 5).render("MATCH", "expected a pattern", None);
        assert!(out.contains("1:6"));
        assert!(!out.contains("hint"));
    }

    #[test]
    fn adjacency_and_merge() {
        let a = Span::new(0, 1);
        let b = Span::new(1, 2);
        let c = Span::new(3, 4);
        assert!(a.is_adjacent_to(b));
        assert!(!b.is_adjacent_to(c));
        assert_eq!(a.to(c), Span::new(0, 4));
    }
}