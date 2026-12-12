//! Semantic analysis of a parsed [`Statement`].
//!
//! The parser only checks syntax. This pass checks everything else that a
//! backend would otherwise have to re-check (or, worse, silently get wrong),
//! and derives the information backends need. It never modifies the tree:
//! the AST stays a faithful record of what the user wrote (which is what
//! lets the Cypher backend print it back verbatim). Derived information goes
//! in an [`Analysis`], a side table keyed by the span of the AST node it
//! describes — every `NodePattern`, `RelPattern`, `Projection` and `Expr` has
//! a unique span.
//!
//! # What is checked
//!
//! *Structure* — `RETURN` must be the last clause; a query must end with
//! `RETURN` or a write clause; a reading clause (`MATCH`, `OPTIONAL MATCH`,
//! `UNWIND`) may not directly follow a write clause (put a `WITH` between,
//! as Neo4j requires, so any accepted text is valid there as printed).
//!
//! *Scoping* — every variable must be defined before use. `WITH` resets the
//! scope to what it projects; `WITH ... WHERE` sees only projected names.
//! `ORDER BY` sees the projected names, plus the incoming ones unless the
//! projection is `DISTINCT` or aggregating.
//!
//! *Kinds* — each variable is a node, a relationship, a list of
//! relationships (a variable-length binding), a path or a plain value, and is used
//! accordingly (`SET`/`DELETE` need a node or relationship, `labels()` needs
//! a node, ...).
//!
//! *Writes* — a new node in `CREATE`/`MERGE` needs a label; an already-bound
//! node may not be given a label or properties again; a relationship needs
//! exactly one type and a direction and may not be variable-length. A
//! relationship variable may be bound only once and never reused in a
//! pattern (which keeps "bound relationship in a pattern" out of every
//! backend).
//!
//! *Aggregation* — an aggregate must be a whole `RETURN`/`WITH` item (the
//! other items are the grouping keys); it is rejected in `WHERE`, `SET`,
//! property maps, `UNWIND`, `ORDER BY`, and inside other aggregates.
//! `WITH` items need an alias unless they are a bare variable.
//!
//! *Misc* — function arity and `DISTINCT` placement; `SKIP`/`LIMIT` must be
//! a non-negative integer literal or a parameter; `UNWIND` takes a list
//! literal, a parameter or a variable; no nested lists; properties are read
//! only directly off a variable.

use crate::ast::{
    Clause, Direction, Expr, ExprKind, Func, Ident, Literal, NodePattern, PathPattern, Projection,
    ProjectionItem, RelPattern, Span, Statement,
};
use std::collections::{BTreeSet, HashMap, HashSet};
use thiserror::Error;

// ====================================================================== //
// Errors
// ====================================================================== //

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ResolveErrorKind {
    #[error("variable `{0}` is not defined")]
    UndefinedVariable(String),
    #[error("variable `{0}` is already defined")]
    DuplicateVariable(String),
    #[error("`{name}` is {found}, but {expected} is required here")]
    WrongKind {
        name: String,
        expected: &'static str,
        found: &'static str,
    },
    #[error("a new node in {clause} needs a label")]
    MissingLabel { clause: &'static str },
    #[error("`{0}` is already defined, so it cannot be given a label or properties here")]
    RedeclaredNode(String),
    #[error("a relationship in {clause} needs exactly one type")]
    RelNeedsOneType { clause: &'static str },
    #[error("a relationship in {clause} needs a direction (`->` or `<-`)")]
    RelNeedsDirection { clause: &'static str },
    #[error("{clause} cannot use a variable-length relationship")]
    VarLengthInWrite { clause: &'static str },
    #[error("relationship variable `{0}` is already defined and cannot appear in a pattern again")]
    ReusedRelationship(String),
    #[error("{clause} cannot bind a path variable")]
    PathVariableInWrite { clause: &'static str },
    #[error("{read} cannot directly follow {write}")]
    ReadAfterWrite {
        read: &'static str,
        write: &'static str,
    },
    #[error("RETURN must be the last clause")]
    ReturnNotLast,
    #[error("a query cannot end with {last}; it must end with RETURN or a write clause")]
    MissingReturn { last: &'static str },
    #[error("aggregate `{func}` is not allowed in {place}")]
    AggregateNotAllowed {
        func: &'static str,
        place: &'static str,
    },
    #[error("aggregate `{0}` must be a whole RETURN/WITH item, not part of a larger expression")]
    AggregateNotWholeItem(&'static str),
    #[error("aggregate `{0}` cannot be used inside another aggregate")]
    NestedAggregate(&'static str),
    #[error("an expression in WITH must be given a name with AS")]
    UnaliasedWithItem,
    #[error("multiple result columns are named `{0}`")]
    DuplicateColumn(String),
    #[error("`*` is not allowed when there are no variables in scope")]
    StarWithNoVariables,
    #[error("`{func}` takes {expected} argument(s), but {got} were given")]
    WrongArgCount {
        func: &'static str,
        expected: String,
        got: usize,
    },
    #[error("DISTINCT is only allowed inside aggregate functions, not `{0}`")]
    DistinctOnScalar(&'static str),
    #[error("`{0}` needs a plain variable as its argument")]
    FunctionNeedsVariable(&'static str),
    #[error("{0} must be a non-negative integer literal or a parameter")]
    BadPagination(&'static str),
    #[error("UNWIND needs a list literal, a list parameter, or a variable holding a list")]
    BadUnwind,
    #[error("nested lists are not supported")]
    NestedList,
    #[error("properties can only be read directly from a variable, like `n.name`")]
    PropertyOnExpr,
    #[error("`{0}` is already defined; a quantifier's variable cannot reuse an existing name")]
    QuantifierShadowsVariable(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{kind} (at bytes {}..{})", .span.start, .span.end)]
pub struct ResolveError {
    pub kind: ResolveErrorKind,
    pub span: Span,
    pub hint: Option<String>,
}

impl ResolveError {
    pub fn new(kind: ResolveErrorKind, span: Span) -> Self {
        Self {
            kind,
            span,
            hint: None,
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn render(&self, src: &str) -> String {
        self.span
            .render(src, &self.kind.to_string(), self.hint.as_deref())
    }
}

// ====================================================================== //
// Output
// ====================================================================== //

/// What a variable holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VarKind {
    Node,
    Rel,
    /// A variable-length relationship binding (`[r*1..3]`): a list of
    /// relationships in path order.
    RelList,
    /// A path, bound by `MATCH p = (...)`.
    Path,
    /// Anything else: a scalar, a list of scalars, `null`, a collected list.
    Value,
}

impl VarKind {
    pub fn describe(self) -> &'static str {
        match self {
            VarKind::Node => "a node",
            VarKind::Rel => "a relationship",
            VarKind::RelList => "a list of relationships",
            VarKind::Path => "a path",
            VarKind::Value => "a value",
        }
    }
}

/// How one node pattern relates to the variables in scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeBinding {
    /// The variable's name: as written, or a generated unique name for an
    /// anonymous node (never equal to any name the user declared).
    pub name: String,
    /// `true` if this occurrence introduces the variable; `false` if it
    /// refers to one that is already bound (`MATCH (a) MATCH (a)-...`).
    pub declares: bool,
    /// `true` if `name` was generated because the node was anonymous.
    pub generated: bool,
}

/// A relationship pattern's binding. A relationship always declares its
/// variable (reuse is rejected).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelBinding {
    pub name: String,
    pub generated: bool,
    /// `true` for `[r*...]`; the variable then holds a list.
    pub var_length: bool,
}

/// A path variable bound by a pattern (`p = (a)-->(b)`). The pattern's own
/// node and relationship bindings (anonymous ones included) say what the
/// path is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathBinding {
    pub name: String,
}

/// One output column of a `WITH`/`RETURN`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    /// The alias, the variable's name, or (for an un-aliased `RETURN` item)
    /// the expression's source text, as Neo4j names it.
    pub name: String,
    pub kind: VarKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectionInfo {
    /// In order: any `*` variables first, then the items.
    pub columns: Vec<Column>,
    /// `true` if any item is an aggregate.
    pub aggregating: bool,
    /// Indices into `columns` of the non-aggregate columns. In an
    /// aggregating projection these are the grouping keys; with none, the
    /// projection yields exactly one row even on empty input.
    pub keys: Vec<usize>,
}

/// Everything derived from a valid statement. Look entries up with the
/// accessor methods, passing the AST node itself.
#[derive(Debug, Clone, Default)]
pub struct Analysis {
    pub nodes: HashMap<Span, NodeBinding>,
    pub rels: HashMap<Span, RelBinding>,
    /// Keyed by the `PathPattern`'s span; only patterns with a path
    /// variable have an entry.
    pub paths: HashMap<Span, PathBinding>,
    /// Kind of each variable *use*, keyed by the span of the variable
    /// expression (or, for `SET`/`DELETE` targets, the target identifier).
    pub var_kinds: HashMap<Span, VarKind>,
    pub projections: HashMap<Span, ProjectionInfo>,
    /// Columns of the final `RETURN`; `None` for a query with no `RETURN`.
    pub result: Option<Vec<Column>>,
    /// Every `$parameter` the query mentions, so a missing binding can be
    /// reported before anything runs.
    pub params: BTreeSet<String>,
    /// Parameters used directly as a value that gets stored (`SET n.x =
    /// $p`, `CREATE (n:L {x: $p})`). These must not be bound to a map.
    pub stored_params: BTreeSet<String>,
    /// `true` if any clause writes; `false` means the query is read-only.
    pub writes: bool,
}

impl Analysis {
    pub fn node(&self, n: &NodePattern) -> Option<&NodeBinding> {
        self.nodes.get(&n.span)
    }

    pub fn rel(&self, r: &RelPattern) -> Option<&RelBinding> {
        self.rels.get(&r.span)
    }

    /// The path variable bound by `p`, if it has one.
    pub fn path(&self, p: &PathPattern) -> Option<&PathBinding> {
        self.paths.get(&p.span)
    }

    /// The kind of a variable expression, or `None` if `e` is not a
    /// variable use.
    pub fn var_kind(&self, e: &Expr) -> Option<VarKind> {
        self.var_kinds.get(&e.span).copied()
    }

    pub fn projection(&self, p: &Projection) -> Option<&ProjectionInfo> {
        self.projections.get(&p.span)
    }
}

// ====================================================================== //
// Entry point
// ====================================================================== //

/// Validates `stmt` (parsed from `src`) and derives its [`Analysis`].
pub fn resolve(src: &str, stmt: &Statement) -> Result<Analysis, ResolveError> {
    check_structure(stmt)?;
    let mut r = Resolver {
        src,
        analysis: Analysis::default(),
        taken: declared_names(stmt),
        anon: 0,
    };
    let mut scope = Scope::default();
    for clause in &stmt.clauses {
        scope = r.clause(clause, scope)?;
    }
    Ok(r.analysis)
}

// ====================================================================== //
// Structure
// ====================================================================== //

fn clause_name(c: &Clause) -> &'static str {
    match c {
        Clause::Match(m) if m.optional => "OPTIONAL MATCH",
        Clause::Match(_) => "MATCH",
        Clause::Unwind(_) => "UNWIND",
        Clause::With(_) => "WITH",
        Clause::Return(_) => "RETURN",
        Clause::Create(_) => "CREATE",
        Clause::Merge(_) => "MERGE",
        Clause::Set(_) => "SET",
        Clause::Delete(d) if d.detach => "DETACH DELETE",
        Clause::Delete(_) => "DELETE",
        Clause::Lock(_) => "LOCK",
    }
}

fn check_structure(stmt: &Statement) -> Result<(), ResolveError> {
    let n = stmt.clauses.len();
    for (i, c) in stmt.clauses.iter().enumerate() {
        if matches!(c, Clause::Return(_)) && i + 1 != n {
            return Err(ResolveError::new(ResolveErrorKind::ReturnNotLast, c.span()));
        }
        if i > 0 && c.is_read() && stmt.clauses[i - 1].is_write() {
            return Err(ResolveError::new(
                ResolveErrorKind::ReadAfterWrite {
                    read: clause_name(c),
                    write: clause_name(&stmt.clauses[i - 1]),
                },
                c.span(),
            )
            .with_hint("start the next part of the query with WITH, e.g. `... WITH n MATCH ...`"));
        }
    }
    if let Some(last) = stmt.clauses.last() {
        if !matches!(last, Clause::Return(_)) && !last.is_write() {
            return Err(ResolveError::new(
                ResolveErrorKind::MissingReturn {
                    last: clause_name(last),
                },
                last.span(),
            )
            .with_hint("add a RETURN clause"));
        }
    }
    Ok(())
}

/// Every name the user declares (pattern variables, `UNWIND` variables,
/// aliases), so generated names for anonymous nodes can avoid them.
fn declared_names(stmt: &Statement) -> HashSet<String> {
    fn pattern(p: &PathPattern, out: &mut HashSet<String>) {
        if let Some(v) = &p.var {
            out.insert(v.name.clone());
        }
        if let Some(v) = &p.start.var {
            out.insert(v.name.clone());
        }
        for entry in &p.start.props {
            expr(&entry.value, out);
        }
        for h in &p.hops {
            if let Some(v) = &h.rel.var {
                out.insert(v.name.clone());
            }
            for entry in &h.rel.props {
                expr(&entry.value, out);
            }
            if let Some(v) = &h.node.var {
                out.insert(v.name.clone());
            }
            for entry in &h.node.props {
                expr(&entry.value, out);
            }
        }
    }
    /// Quantifier variables are the only expression-level binding form, so
    /// this only needs to look for [`ExprKind::Quantify`], recursing into
    /// every sub-expression to find nested ones.
    fn expr(e: &Expr, out: &mut HashSet<String>) {
        match &e.kind {
            ExprKind::Quantify {
                variable,
                collection,
                predicate,
                ..
            } => {
                out.insert(variable.name.clone());
                expr(collection, out);
                expr(predicate, out);
            }
            ExprKind::Property(base, _) => expr(base, out),
            ExprKind::List(items) => items.iter().for_each(|i| expr(i, out)),
            ExprKind::Unary { operand, .. } => expr(operand, out),
            ExprKind::Binary { lhs, rhs, .. } => {
                expr(lhs, out);
                expr(rhs, out);
            }
            ExprKind::IsNull { operand, .. } => expr(operand, out),
            ExprKind::Call { args, .. } => args.iter().for_each(|a| expr(a, out)),
            ExprKind::Exists {
                patterns,
                predicate,
            } => {
                patterns.iter().for_each(|p| pattern(p, out));
                if let Some(p) = predicate {
                    expr(p, out);
                }
            }
            ExprKind::Literal(_) | ExprKind::Param(_) | ExprKind::Variable(_) | ExprKind::CountStar => {}
        }
    }
    let mut out = HashSet::new();
    for c in &stmt.clauses {
        match c {
            Clause::Match(m) => {
                m.patterns.iter().for_each(|p| pattern(p, &mut out));
                if let Some(pred) = &m.predicate {
                    expr(pred, &mut out);
                }
            }
            Clause::Create(cr) => cr.patterns.iter().for_each(|p| pattern(p, &mut out)),
            Clause::Merge(m) => pattern(&m.pattern, &mut out),
            Clause::Unwind(u) => {
                out.insert(u.var.name.clone());
                expr(&u.expr, &mut out);
            }
            Clause::With(p) | Clause::Return(p) => {
                for it in &p.items {
                    if let Some(a) = &it.alias {
                        out.insert(a.name.clone());
                    }
                    expr(&it.expr, &mut out);
                }
                for s in &p.order_by {
                    expr(&s.expr, &mut out);
                }
                if let Some(e) = &p.skip {
                    expr(e, &mut out);
                }
                if let Some(e) = &p.limit {
                    expr(e, &mut out);
                }
                if let Some(e) = &p.predicate {
                    expr(e, &mut out);
                }
            }
            Clause::Set(s) => {
                for item in &s.items {
                    expr(&item.value, &mut out);
                }
            }
            Clause::Delete(_) | Clause::Lock(_) => {}
        }
    }
    out
}

// ====================================================================== //
// Scope
// ====================================================================== //

/// Variables in scope, in declaration order (which is the order `*`
/// expands in).
#[derive(Debug, Clone, Default)]
struct Scope {
    vars: Vec<(String, VarKind)>,
}

impl Scope {
    fn get(&self, name: &str) -> Option<VarKind> {
        self.vars
            .iter()
            .find(|(n, _)| n.as_str() == name)
            .map(|(_, k)| *k)
    }

    fn set(&mut self, name: &str, kind: VarKind) {
        match self.vars.iter_mut().find(|(n, _)| n.as_str() == name) {
            Some(slot) => slot.1 = kind,
            None => self.vars.push((name.to_string(), kind)),
        }
    }
}

fn lookup(scope: &Scope, name: &str, span: Span) -> Result<VarKind, ResolveError> {
    match scope.get(name) {
        Some(k) => Ok(k),
        None => {
            let mut e = ResolveError::new(
                ResolveErrorKind::UndefinedVariable(name.to_string()),
                span,
            );
            if let Some((similar, _)) = scope
                .vars
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(name))
            {
                e = e.with_hint(format!(
                    "variable names are case-sensitive; did you mean `{similar}`?"
                ));
            }
            Err(e)
        }
    }
}

fn wrong_kind(name: &str, expected: &'static str, found: VarKind, span: Span) -> ResolveError {
    ResolveError::new(
        ResolveErrorKind::WrongKind {
            name: name.to_string(),
            expected,
            found: found.describe(),
        },
        span,
    )
}

// ====================================================================== //
// The resolver
// ====================================================================== //

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Match,
    Create,
    Merge,
}

impl Mode {
    fn clause(self) -> &'static str {
        match self {
            Mode::Match => "MATCH",
            Mode::Create => "CREATE",
            Mode::Merge => "MERGE",
        }
    }
}

/// Where an aggregate function may appear while checking an expression.
#[derive(Clone, Copy)]
enum AggPolicy {
    /// Never (`WHERE`, `SET`, property maps, ...); the string names the place.
    Forbidden(&'static str),
    /// Inside a `RETURN`/`WITH` item that is not itself a lone aggregate.
    NotWholeItem,
    /// Inside the arguments of an aggregate.
    InsideAggregate,
}

fn agg_error(func: &'static str, policy: AggPolicy, span: Span) -> ResolveError {
    let kind = match policy {
        AggPolicy::Forbidden(place) => ResolveErrorKind::AggregateNotAllowed { func, place },
        AggPolicy::NotWholeItem => ResolveErrorKind::AggregateNotWholeItem(func),
        AggPolicy::InsideAggregate => ResolveErrorKind::NestedAggregate(func),
    };
    let e = ResolveError::new(kind, span);
    match policy {
        AggPolicy::NotWholeItem => e.with_hint(
            "compute the aggregate in its own item (`count(*) AS c`), then combine in a later WITH/RETURN",
        ),
        AggPolicy::Forbidden(_) => e.with_hint(
            "compute the aggregate in a WITH (`WITH count(*) AS c`) and use the alias here",
        ),
        AggPolicy::InsideAggregate => e,
    }
}

struct Resolver<'a> {
    src: &'a str,
    analysis: Analysis,
    /// Names that generated names must avoid.
    taken: HashSet<String>,
    anon: usize,
}

impl<'a> Resolver<'a> {
    fn fresh(&mut self) -> String {
        loop {
            let name = format!("_anon{}", self.anon);
            self.anon += 1;
            if !self.taken.contains(&name) {
                self.taken.insert(name.clone());
                return name;
            }
        }
    }

    // ---- clauses ---------------------------------------------------------

    fn clause(&mut self, c: &Clause, scope: Scope) -> Result<Scope, ResolveError> {
        let mut scope = scope;
        match c {
            Clause::Match(m) => {
                for p in &m.patterns {
                    self.pattern(p, &mut scope, Mode::Match)?;
                }
                if let Some(pred) = &m.predicate {
                    self.check_expr(pred, &scope, AggPolicy::Forbidden("WHERE"))?;
                }
            }
            Clause::Unwind(u) => {
                let element = self.unwind_source(&u.expr, &scope)?;
                if scope.get(&u.var.name).is_some() {
                    return Err(ResolveError::new(
                        ResolveErrorKind::DuplicateVariable(u.var.name.clone()),
                        u.var.span,
                    ));
                }
                scope.set(&u.var.name, element);
            }
            Clause::With(p) => {
                scope = self.projection(p, true, &scope)?;
            }
            Clause::Return(p) => {
                self.projection(p, false, &scope)?;
            }
            Clause::Create(cr) => {
                self.analysis.writes = true;
                for p in &cr.patterns {
                    self.pattern(p, &mut scope, Mode::Create)?;
                }
            }
            Clause::Merge(m) => {
                self.analysis.writes = true;
                self.pattern(&m.pattern, &mut scope, Mode::Merge)?;
            }
            Clause::Set(s) => {
                self.analysis.writes = true;
                for item in &s.items {
                    self.write_target(&item.target.name, item.target.span, &scope)?;
                    self.check_expr(&item.value, &scope, AggPolicy::Forbidden("SET"))?;
                    self.note_stored(&item.value);
                }
            }
            Clause::Delete(d) => {
                self.analysis.writes = true;
                for t in &d.targets {
                    self.write_target(&t.name, t.span, &scope)?;
                }
            }
            Clause::Lock(l) => {
                self.analysis.writes = true;
                for t in &l.targets {
                    let kind = lookup(&scope, &t.name, t.span)?;
                    self.analysis.var_kinds.insert(t.span, kind);
                    if kind != VarKind::Node {
                        return Err(wrong_kind(&t.name, "a node", kind, t.span));
                    }
                }
            }
        }
        Ok(scope)
    }

    /// The target of `SET` / `DELETE`: must be a node or relationship.
    fn write_target(&mut self, name: &str, span: Span, scope: &Scope) -> Result<(), ResolveError> {
        let kind = lookup(scope, name, span)?;
        self.analysis.var_kinds.insert(span, kind);
        match kind {
            VarKind::Node | VarKind::Rel => Ok(()),
            other => Err(wrong_kind(name, "a node or relationship", other, span)),
        }
    }

    /// Checks the source of an `UNWIND` and returns the kind of the variable
    /// it binds: a node or relationship when unwinding `nodes(p)` /
    /// `relationships(p)`, otherwise a plain value.
    fn unwind_source(&mut self, e: &Expr, scope: &Scope) -> Result<VarKind, ResolveError> {
        let policy = AggPolicy::Forbidden("UNWIND");
        match &e.kind {
            ExprKind::List(items) => {
                for it in items {
                    if matches!(it.kind, ExprKind::List(_)) {
                        return Err(ResolveError::new(ResolveErrorKind::NestedList, it.span));
                    }
                    self.check_expr(it, scope, policy)?;
                }
                Ok(VarKind::Value)
            }
            ExprKind::Param(_) => {
                self.check_expr(e, scope, policy)?;
                Ok(VarKind::Value)
            }
            ExprKind::Variable(name) => {
                self.check_expr(e, scope, policy)?;
                match scope.get(name) {
                    Some(VarKind::Value) | None => Ok(VarKind::Value),
                    Some(other) => Err(wrong_kind(name, "a value holding a list", other, e.span)),
                }
            }
            ExprKind::Call {
                func: Func::Nodes, ..
            } => {
                self.check_expr(e, scope, policy)?;
                Ok(VarKind::Node)
            }
            ExprKind::Call {
                func: Func::Relationships,
                ..
            } => {
                self.check_expr(e, scope, policy)?;
                Ok(VarKind::Rel)
            }
            _ => Err(ResolveError::new(ResolveErrorKind::BadUnwind, e.span).with_hint(
                "e.g. `UNWIND [1, 2] AS x`, `UNWIND $ids AS x`, UNWIND a name from `collect(...)`, or `UNWIND nodes(p) AS n`",
            )),
        }
    }

    // ---- patterns --------------------------------------------------------

    fn pattern(&mut self, p: &PathPattern, scope: &mut Scope, mode: Mode) -> Result<(), ResolveError> {
        if let Some(v) = &p.var {
            if mode != Mode::Match {
                return Err(ResolveError::new(
                    ResolveErrorKind::PathVariableInWrite {
                        clause: mode.clause(),
                    },
                    v.span,
                )
                .with_hint("bind a path in a MATCH, then use it"));
            }
        }
        self.node(&p.start, scope, mode)?;
        for hop in &p.hops {
            self.rel(&hop.rel, scope, mode)?;
            self.node(&hop.node, scope, mode)?;
        }
        // The path variable is visible after the pattern it names.
        if let Some(v) = &p.var {
            if scope.get(&v.name).is_some() {
                return Err(ResolveError::new(
                    ResolveErrorKind::DuplicateVariable(v.name.clone()),
                    v.span,
                ));
            }
            scope.set(&v.name, VarKind::Path);
            self.analysis.paths.insert(
                p.span,
                PathBinding {
                    name: v.name.clone(),
                },
            );
        }
        Ok(())
    }

    fn note_stored(&mut self, e: &Expr) {
        if let ExprKind::Param(p) = &e.kind {
            self.analysis.stored_params.insert(p.clone());
        }
    }

    fn node(&mut self, n: &NodePattern, scope: &mut Scope, mode: Mode) -> Result<(), ResolveError> {
        // Property values are checked before this node's own variable is
        // declared, so a node cannot mention itself.
        for entry in &n.props {
            self.check_expr(&entry.value, scope, AggPolicy::Forbidden("a property map"))?;
            if mode != Mode::Match {
                self.note_stored(&entry.value);
            }
        }

        let (name, declares, generated) = match &n.var {
            Some(v) => match scope.get(&v.name) {
                Some(VarKind::Node) => {
                    if mode != Mode::Match && (!n.labels.is_empty() || !n.props.is_empty()) {
                        return Err(ResolveError::new(
                            ResolveErrorKind::RedeclaredNode(v.name.clone()),
                            n.span,
                        )
                        .with_hint(format!(
                            "refer to it as just `({})`; set properties with SET",
                            v.name
                        )));
                    }
                    (v.name.clone(), false, false)
                }
                Some(other) => return Err(wrong_kind(&v.name, "a node", other, v.span)),
                None => {
                    scope.set(&v.name, VarKind::Node);
                    (v.name.clone(), true, false)
                }
            },
            None => (self.fresh(), true, true),
        };

        if declares && mode != Mode::Match && n.labels.is_empty() {
            return Err(ResolveError::new(
                ResolveErrorKind::MissingLabel {
                    clause: mode.clause(),
                },
                n.span,
            )
            .with_hint("give the node a label, e.g. `(n:Person)`"));
        }

        self.analysis.nodes.insert(
            n.span,
            NodeBinding {
                name,
                declares,
                generated,
            },
        );
        Ok(())
    }

    fn rel(&mut self, r: &RelPattern, scope: &mut Scope, mode: Mode) -> Result<(), ResolveError> {
        for entry in &r.props {
            self.check_expr(&entry.value, scope, AggPolicy::Forbidden("a property map"))?;
            if mode != Mode::Match {
                self.note_stored(&entry.value);
            }
        }

        if mode != Mode::Match {
            let clause = mode.clause();
            if r.types.len() != 1 {
                return Err(ResolveError::new(
                    ResolveErrorKind::RelNeedsOneType { clause },
                    r.span,
                ));
            }
            if r.dir == Direction::Either {
                return Err(ResolveError::new(
                    ResolveErrorKind::RelNeedsDirection { clause },
                    r.span,
                ));
            }
            if r.len.is_some() {
                return Err(ResolveError::new(
                    ResolveErrorKind::VarLengthInWrite { clause },
                    r.span,
                ));
            }
        }

        let var_length = r.len.is_some();
        let (name, generated) = match &r.var {
            Some(v) => {
                if scope.get(&v.name).is_some() {
                    return Err(ResolveError::new(
                        ResolveErrorKind::ReusedRelationship(v.name.clone()),
                        v.span,
                    )
                    .with_hint("use a different name (or none) for this relationship"));
                }
                scope.set(
                    &v.name,
                    if var_length {
                        VarKind::RelList
                    } else {
                        VarKind::Rel
                    },
                );
                (v.name.clone(), false)
            }
            None => (self.fresh(), true),
        };

        self.analysis.rels.insert(
            r.span,
            RelBinding {
                name,
                generated,
                var_length,
            },
        );
        Ok(())
    }

    // ---- WITH / RETURN ---------------------------------------------------

    /// Checks a projection against `input` and returns the scope it
    /// produces (what a following clause sees).
    fn projection(&mut self, p: &Projection, is_with: bool, input: &Scope) -> Result<Scope, ResolveError> {
        let mut columns: Vec<Column> = Vec::new();
        let mut keys: Vec<usize> = Vec::new();
        let mut aggregating = false;

        if p.star {
            if input.vars.is_empty() {
                return Err(ResolveError::new(
                    ResolveErrorKind::StarWithNoVariables,
                    p.span,
                ));
            }
            for (name, kind) in &input.vars {
                keys.push(columns.len());
                columns.push(Column {
                    name: name.clone(),
                    kind: *kind,
                });
            }
        }

        for item in &p.items {
            let (is_agg, kind) = self.projection_item(item, input)?;
            let name = if let Some(a) = &item.alias {
                a.name.clone()
            } else if let ExprKind::Variable(v) = &item.expr.kind {
                v.clone()
            } else if is_with {
                return Err(ResolveError::new(
                    ResolveErrorKind::UnaliasedWithItem,
                    item.span,
                )
                .with_hint("e.g. `WITH n.name AS name`"));
            } else {
                item.expr.span.text(self.src).trim().to_string()
            };
            if columns.iter().any(|c| c.name == name) {
                return Err(ResolveError::new(
                    ResolveErrorKind::DuplicateColumn(name),
                    item.span,
                )
                .with_hint("give one of them a different name with AS"));
            }
            if is_agg {
                aggregating = true;
            } else {
                keys.push(columns.len());
            }
            columns.push(Column { name, kind });
        }

        // The scope a following clause sees (and that WHERE sees).
        let mut output = Scope::default();
        for c in &columns {
            output.set(&c.name, c.kind);
        }

        // ORDER BY sees the projected names, plus the incoming ones unless
        // the projection is DISTINCT or aggregating.
        let restricted = aggregating || p.distinct;
        let mut order_scope = if restricted {
            Scope::default()
        } else {
            input.clone()
        };
        for c in &columns {
            order_scope.set(&c.name, c.kind);
        }
        for s in &p.order_by {
            self.check_expr(&s.expr, &order_scope, AggPolicy::Forbidden("ORDER BY"))
                .map_err(|e| {
                    if restricted && matches!(e.kind, ResolveErrorKind::UndefinedVariable(_)) {
                        e.with_hint(
                            "after DISTINCT or an aggregate, ORDER BY can only use names that are projected",
                        )
                    } else {
                        e
                    }
                })?;
        }

        self.pagination(p.skip.as_ref(), "SKIP")?;
        self.pagination(p.limit.as_ref(), "LIMIT")?;

        if let Some(pred) = &p.predicate {
            self.check_expr(pred, &output, AggPolicy::Forbidden("WHERE"))?;
        }

        let info = ProjectionInfo {
            columns: columns.clone(),
            aggregating,
            keys,
        };
        self.analysis.projections.insert(p.span, info);
        if !is_with {
            self.analysis.result = Some(columns);
        }
        Ok(output)
    }

    /// Checks one item; returns `(is_aggregate, kind_of_the_column)`.
    fn projection_item(&mut self, item: &ProjectionItem, input: &Scope) -> Result<(bool, VarKind), ResolveError> {
        match &item.expr.kind {
            ExprKind::CountStar => Ok((true, VarKind::Value)),
            ExprKind::Call {
                func,
                distinct,
                args,
            } if func.is_aggregate() => {
                self.check_call(&item.expr, *func, *distinct, args, input, AggPolicy::InsideAggregate)?;
                Ok((true, VarKind::Value))
            }
            other => {
                self.check_expr(&item.expr, input, AggPolicy::NotWholeItem)?;
                let kind = match other {
                    // A bare variable keeps its kind (`WITH n AS m` -> node).
                    ExprKind::Variable(v) => input.get(v).unwrap_or(VarKind::Value),
                    _ => VarKind::Value,
                };
                Ok((false, kind))
            }
        }
    }

    fn pagination(&mut self, e: Option<&Expr>, what: &'static str) -> Result<(), ResolveError> {
        let Some(e) = e else { return Ok(()) };
        match &e.kind {
            ExprKind::Literal(Literal::Int(n)) if *n >= 0 => Ok(()),
            ExprKind::Param(p) => {
                self.analysis.params.insert(p.clone());
                Ok(())
            }
            _ => Err(ResolveError::new(ResolveErrorKind::BadPagination(what), e.span)),
        }
    }

    // ---- expressions -----------------------------------------------------

    fn check_expr(&mut self, e: &Expr, scope: &Scope, agg: AggPolicy) -> Result<(), ResolveError> {
        match &e.kind {
            ExprKind::Literal(_) => Ok(()),
            ExprKind::Param(p) => {
                self.analysis.params.insert(p.clone());
                Ok(())
            }
            ExprKind::Variable(name) => {
                let kind = lookup(scope, name, e.span)?;
                self.analysis.var_kinds.insert(e.span, kind);
                Ok(())
            }
            ExprKind::Property(base, _) => {
                let ExprKind::Variable(name) = &base.kind else {
                    return Err(ResolveError::new(ResolveErrorKind::PropertyOnExpr, e.span)
                        .with_hint("bind the value to a variable first (WITH ... AS x), then read `x.name`"));
                };
                let kind = lookup(scope, name, base.span)?;
                if matches!(kind, VarKind::RelList | VarKind::Path) {
                    return Err(wrong_kind(name, "a node, relationship or value", kind, base.span));
                }
                self.analysis.var_kinds.insert(base.span, kind);
                Ok(())
            }
            ExprKind::List(items) => {
                for it in items {
                    if matches!(it.kind, ExprKind::List(_)) {
                        return Err(ResolveError::new(ResolveErrorKind::NestedList, it.span));
                    }
                    self.check_expr(it, scope, agg)?;
                }
                Ok(())
            }
            ExprKind::Unary { operand, .. } => self.check_expr(operand, scope, agg),
            ExprKind::Binary { lhs, rhs, .. } => {
                self.check_expr(lhs, scope, agg)?;
                self.check_expr(rhs, scope, agg)
            }
            ExprKind::IsNull { operand, .. } => self.check_expr(operand, scope, agg),
            ExprKind::CountStar => Err(agg_error("count", agg, e.span)),
            ExprKind::Call {
                func,
                distinct,
                args,
            } => {
                if func.is_aggregate() {
                    return Err(agg_error(func.name(), agg, e.span));
                }
                self.check_call(e, *func, *distinct, args, scope, agg)
            }
            ExprKind::Quantify {
                variable,
                collection,
                predicate,
                ..
            } => self.check_quantifier(variable, collection, predicate, scope),
            ExprKind::Exists {
                patterns,
                predicate,
            } => {
                let forbidden = AggPolicy::Forbidden("EXISTS");
                let mut inner = scope.clone();
                for p in patterns {
                    self.pattern(p, &mut inner, Mode::Match)?;
                }
                match predicate {
                    Some(p) => self.check_expr(p, &inner, forbidden),
                    None => Ok(()),
                }
            }
        }
    }

    /// `ALL`/`ANY`/`NONE`/`SINGLE(variable IN collection WHERE predicate)`.
    /// `variable` is visible only inside `predicate`; it must not reuse an
    /// existing name (no shadowing, same rule as `UNWIND`). Its kind is
    /// `Node`/`Rel` when `collection` is `nodes(p)`/`relationships(p)`, so
    /// that e.g. `ALL(n IN nodes(p) WHERE labels(n) = ...)` type-checks;
    /// otherwise it is `Value`, which matches Cypher's actual behavior since
    /// the collection's element type is not always known statically. An
    /// aggregate is never allowed inside either part, regardless of where
    /// the quantifier itself appears (`WHERE ALL(x IN xs WHERE count(*) > 1)`
    /// makes no sense whichever clause it is written in).
    fn check_quantifier(
        &mut self,
        variable: &Ident,
        collection: &Expr,
        predicate: &Expr,
        scope: &Scope,
    ) -> Result<(), ResolveError> {
        let forbidden = AggPolicy::Forbidden("a quantifier");
        self.check_expr(collection, scope, forbidden)?;
        if scope.get(&variable.name).is_some() {
            return Err(ResolveError::new(
                ResolveErrorKind::QuantifierShadowsVariable(variable.name.clone()),
                variable.span,
            ));
        }
        let element_kind = match &collection.kind {
            ExprKind::Call {
                func: Func::Nodes, ..
            } => VarKind::Node,
            ExprKind::Call {
                func: Func::Relationships,
                ..
            } => VarKind::Rel,
            _ => VarKind::Value,
        };
        let mut inner = scope.clone();
        inner.set(&variable.name, element_kind);
        self.check_expr(predicate, &inner, forbidden)
    }

    /// Arity, `DISTINCT` and argument-kind checks for a function call.
    /// `arg_policy` is the aggregate policy for the arguments.
    fn check_call(
        &mut self,
        e: &Expr,
        func: Func,
        distinct: bool,
        args: &[Expr],
        scope: &Scope,
        arg_policy: AggPolicy,
    ) -> Result<(), ResolveError> {
        let (min, max) = func.arity();
        if args.len() < min || max.is_some_and(|m| args.len() > m) {
            let expected = match max {
                Some(m) if m == min => format!("{min}"),
                Some(m) => format!("{min} to {m}"),
                None => format!("at least {min}"),
            };
            return Err(ResolveError::new(
                ResolveErrorKind::WrongArgCount {
                    func: func.name(),
                    expected,
                    got: args.len(),
                },
                e.span,
            ));
        }
        if distinct && !func.is_aggregate() {
            return Err(ResolveError::new(
                ResolveErrorKind::DistinctOnScalar(func.name()),
                e.span,
            ));
        }

        if matches!(func, Func::Nodes | Func::Relationships | Func::Length) {
            let arg = &args[0];
            let ExprKind::Variable(name) = &arg.kind else {
                return Err(ResolveError::new(
                    ResolveErrorKind::FunctionNeedsVariable(func.name()),
                    arg.span,
                ));
            };
            let kind = lookup(scope, name, arg.span)?;
            self.analysis.var_kinds.insert(arg.span, kind);
            return if kind == VarKind::Path {
                Ok(())
            } else {
                Err(wrong_kind(name, "a path", kind, arg.span))
            };
        }

        if matches!(func, Func::Id | Func::Labels | Func::Type) {
            let arg = &args[0];
            let ExprKind::Variable(name) = &arg.kind else {
                return Err(ResolveError::new(
                    ResolveErrorKind::FunctionNeedsVariable(func.name()),
                    arg.span,
                ));
            };
            let kind = lookup(scope, name, arg.span)?;
            self.analysis.var_kinds.insert(arg.span, kind);
            let (ok, expected) = match func {
                Func::Id => (
                    matches!(kind, VarKind::Node | VarKind::Rel),
                    "a node or relationship",
                ),
                Func::Labels => (kind == VarKind::Node, "a node"),
                _ => (kind == VarKind::Rel, "a relationship"),
            };
            return if ok {
                Ok(())
            } else {
                Err(wrong_kind(name, expected, kind, arg.span))
            };
        }

        for a in args {
            self.check_expr(a, scope, arg_policy)?;
        }
        Ok(())
    }
}

// ====================================================================== //
// Tests
// ====================================================================== //

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse;
    use ResolveErrorKind as K;

    fn analyze(src: &str) -> (Statement, Result<Analysis, ResolveError>) {
        let st = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}:\n{}", e.render(src)));
        let res = resolve(src, &st);
        (st, res)
    }

    fn ok(src: &str) -> Analysis {
        match analyze(src).1 {
            Ok(a) => a,
            Err(e) => panic!("resolve failed for {src:?}:\n{}", e.render(src)),
        }
    }

    fn err(src: &str) -> ResolveError {
        analyze(src)
            .1
            .expect_err(&format!("expected {src:?} to fail"))
    }

    fn kind(src: &str) -> ResolveErrorKind {
        err(src).kind
    }

    fn wk(name: &str, expected: &'static str, found: &'static str) -> ResolveErrorKind {
        K::WrongKind {
            name: name.into(),
            expected,
            found,
        }
    }

    fn cols(a: &Analysis) -> Vec<(&str, VarKind)> {
        a.result
            .as_ref()
            .expect("query has a RETURN")
            .iter()
            .map(|c| (c.name.as_str(), c.kind))
            .collect()
    }

    // ---- valid queries -----------------------------------------------------

    #[test]
    fn corpus_from_existing_code_resolves() {
        let queries = [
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
            "MATCH (a),(b) WHERE id(a)=$from AND id(b)=$to \
             MERGE (a)-[:HAS_VALUE {name:$name}]->(b)",
            "MATCH (a)-[r:HAS_VALUE {name:$name}]->(b) WHERE id(a)=$from AND id(b)=$to DELETE r",
            "MATCH (n) WHERE id(n)=$id SET n.postalCode = $value",
            "MATCH (n) WHERE id(n)=$id RETURN n.scheme AS scheme",
            "MATCH (n) WHERE id(n)=$id RETURN labels(n) AS labels",
            "MATCH (n)-[:HAS_VALUE|IS_A|HAS_TARGET]->(m) WHERE id(n)=$id RETURN m",
            "MATCH (n)-[:HAS_VALUE {name:'identifiers'}]->(:Identifier) WHERE id(n)=$id RETURN n LIMIT 1",
            "MATCH (n) WHERE id(n)=$id DETACH DELETE n",
            "MATCH (p1),(p2) WHERE id(p1)=$p1 AND id(p2)=$p2 \
             MERGE (p1)-[:X_RELATIONSHIP {type:$variant}]->(p2)",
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
            "RETURN 1",
            "UNWIND [1, 2] AS x RETURN x",
        ];
        for q in queries {
            ok(q);
        }
    }

    #[test]
    fn lock_rules() {
        let a = ok("MATCH (n) WHERE n._id = $id LOCK n RETURN n._rev AS rev");
        assert!(a.writes);
        assert!(matches!(kind("LOCK n"), ResolveErrorKind::UndefinedVariable(_)));
        assert_eq!(
            kind("MATCH (a)-[r]->(b) LOCK r"),
            wk("r", "a node", "a relationship")
        );
        assert_eq!(kind("UNWIND $xs AS x LOCK x"), wk("x", "a node", "a value"));
        assert!(matches!(
            kind("MATCH (n) LOCK n MATCH (m) RETURN m"),
            ResolveErrorKind::ReadAfterWrite { .. }
        ));
        ok("MATCH (n) LOCK n WITH n MATCH (n)-->(m) RETURN m");
    }

    #[test]
    fn exists_scoping() {
        ok("MATCH (n) WHERE EXISTS { MATCH (n)-[:R]->(m) WHERE m.x = n.x } RETURN n");
        assert!(matches!(
            kind("MATCH (n) WHERE EXISTS { MATCH (n)-->(m) } RETURN m"),
            ResolveErrorKind::UndefinedVariable(_)
        ));
        assert!(matches!(
            kind("MATCH (n) WHERE EXISTS { MATCH (n)-->(m) WHERE count(*) > 1 } RETURN n"),
            ResolveErrorKind::AggregateNotAllowed { .. }
        ));
        ok("MATCH (n) WHERE EXISTS { MATCH (n)-->(m) } AND EXISTS { MATCH (n)<--(m) } RETURN n");
        let a = ok("MATCH (n) WHERE EXISTS { MATCH (n)-->(:L) } RETURN n");
        let anon: Vec<_> = a.nodes.values().filter(|b| b.generated).collect();
        assert_eq!(anon.len(), 1);
        ok("MATCH (n) WHERE EXISTS { MATCH (n)-->(x) } WITH n MATCH (n)<--(x) RETURN x");
    }

    #[test]
    fn multiple_labels() {
        ok("CREATE (n:Obj:`p::Person` {_id: $id})");
        ok("MATCH (n:Obj:Person) RETURN n");
        assert!(matches!(
            kind("MATCH (n) MERGE (n:Obj)"),
            ResolveErrorKind::RedeclaredNode(_)
        ));
    }

    #[test]
    fn unwound_maps_allow_property_access() {
        ok("UNWIND $rows AS row MERGE (n:SchemeEntity {name: row.name}) SET n.display = row.display");
        ok("UNWIND $rows AS row MATCH (a:X {name: row.from}), (b:X {name: row.to}) MERGE (a)-[:R {name: row.field}]->(b)");
    }

    #[test]
    fn create_forms() {
        ok("CREATE (a:A {k: 1})-[:R]->(b:B)");
        ok("CREATE (a:A), (a)-[:R]->(b:B)");
        ok("MATCH (a),(b) CREATE (a)<-[:R]-(b)");
        ok("MATCH (a),(b) CREATE (a)-[r:R {k: 1}]->(b) RETURN r");
        // A bound node may be re-matched with a label in MATCH.
        ok("MATCH (a) MATCH (a:P {x: 1}) RETURN a");
    }

    #[test]
    fn write_then_read_with_a_with_between() {
        ok("CREATE (n:L) WITH n MATCH (m) RETURN m");
        ok("MATCH (n) SET n.x = 1 WITH n MATCH (m) RETURN m");
    }

    // ---- structure ---------------------------------------------------------

    #[test]
    fn read_after_write_is_rejected() {
        let e = err("CREATE (n:L) MATCH (m) RETURN m");
        assert_eq!(
            e.kind,
            K::ReadAfterWrite {
                read: "MATCH",
                write: "CREATE"
            }
        );
        assert!(e.hint.as_deref().unwrap().contains("WITH"));
        assert_eq!(
            kind("CREATE (n:L) UNWIND [1] AS x RETURN x"),
            K::ReadAfterWrite {
                read: "UNWIND",
                write: "CREATE"
            }
        );
        assert_eq!(
            kind("MATCH (n) SET n.x = 1 MATCH (m) RETURN m"),
            K::ReadAfterWrite {
                read: "MATCH",
                write: "SET"
            }
        );
        assert_eq!(
            kind("MATCH (n) DETACH DELETE n OPTIONAL MATCH (m) RETURN m"),
            K::ReadAfterWrite {
                read: "OPTIONAL MATCH",
                write: "DETACH DELETE"
            }
        );
    }

    #[test]
    fn return_placement() {
        assert_eq!(kind("MATCH (n) RETURN n MATCH (m)"), K::ReturnNotLast);
        assert_eq!(kind("MATCH (n)"), K::MissingReturn { last: "MATCH" });
        assert_eq!(
            kind("MATCH (n) WITH n"),
            K::MissingReturn { last: "WITH" }
        );
        assert_eq!(
            kind("UNWIND [1] AS x"),
            K::MissingReturn { last: "UNWIND" }
        );
        assert_eq!(
            kind("MATCH (n) OPTIONAL MATCH (n)-[:R]->(m)"),
            K::MissingReturn {
                last: "OPTIONAL MATCH"
            }
        );
    }

    // ---- scoping -----------------------------------------------------------

    #[test]
    fn undefined_variables() {
        let e = err("MATCH (n) RETURN m");
        assert_eq!(e.kind, K::UndefinedVariable("m".into()));
        assert_eq!(e.span.text("MATCH (n) RETURN m"), "m");
        assert_eq!(kind("MATCH (n) DETACH DELETE m"), K::UndefinedVariable("m".into()));
        assert_eq!(kind("MATCH (n) SET m.x = 1"), K::UndefinedVariable("m".into()));
        assert_eq!(kind("MATCH (n) WHERE m.x = 1 RETURN n"), K::UndefinedVariable("m".into()));
    }

    #[test]
    fn case_mismatch_gets_a_hint() {
        let e = err("MATCH (N) RETURN n");
        assert_eq!(e.kind, K::UndefinedVariable("n".into()));
        assert!(e.hint.as_deref().unwrap().contains("`N`"));
    }

    #[test]
    fn with_resets_scope() {
        assert_eq!(
            kind("MATCH (n),(m) WITH n RETURN m"),
            K::UndefinedVariable("m".into())
        );
        assert_eq!(
            kind("MATCH (n) WITH n.name AS name WHERE n.age > 1 RETURN name"),
            K::UndefinedVariable("n".into())
        );
        ok("MATCH (n) WITH * MATCH (n)-[:R]->(m) RETURN m");
    }

    #[test]
    fn with_items_need_aliases() {
        assert_eq!(kind("MATCH (n) WITH n.name RETURN 1"), K::UnaliasedWithItem);
        assert_eq!(kind("MATCH (n) WITH count(*) RETURN 1"), K::UnaliasedWithItem);
        ok("MATCH (n) WITH n.name AS name RETURN name");
        ok("MATCH (n) WITH n RETURN n");
    }

    #[test]
    fn order_by_scope() {
        ok("MATCH (n) RETURN n.name AS x ORDER BY n.age");
        ok("MATCH (n) RETURN n.name AS x ORDER BY x");

        let e = err("MATCH (n) RETURN DISTINCT n.name AS x ORDER BY n.age");
        assert_eq!(e.kind, K::UndefinedVariable("n".into()));
        assert!(e.hint.as_deref().unwrap().contains("projected"));

        assert_eq!(
            kind("MATCH (n) RETURN count(*) AS c ORDER BY n.name"),
            K::UndefinedVariable("n".into())
        );
        assert_eq!(
            kind("MATCH (n) RETURN n ORDER BY count(*)"),
            K::AggregateNotAllowed {
                func: "count",
                place: "ORDER BY"
            }
        );
    }

    // ---- kinds -------------------------------------------------------------

    #[test]
    fn function_argument_kinds() {
        assert_eq!(
            kind("MATCH (a)-[r]->(b) RETURN labels(r)"),
            wk("r", "a node", "a relationship")
        );
        assert_eq!(
            kind("MATCH (a) RETURN type(a)"),
            wk("a", "a relationship", "a node")
        );
        assert_eq!(
            kind("UNWIND [1] AS x RETURN id(x)"),
            wk("x", "a node or relationship", "a value")
        );
        assert_eq!(
            kind("MATCH (a) RETURN id(a.x)"),
            K::FunctionNeedsVariable("id")
        );
        ok("MATCH (a)-[r]->(b) RETURN id(a), id(r), labels(a), type(r)");
    }

    #[test]
    fn variables_keep_their_kind_across_uses() {
        assert_eq!(
            kind("MATCH (a)-[r]->(b) MATCH (r) RETURN a"),
            wk("r", "a node", "a relationship")
        );
        assert_eq!(
            kind("UNWIND [1] AS x MATCH (x) RETURN x"),
            wk("x", "a node", "a value")
        );
    }

    #[test]
    fn set_and_delete_targets() {
        assert_eq!(
            kind("UNWIND [1] AS x SET x.a = 1"),
            wk("x", "a node or relationship", "a value")
        );
        assert_eq!(
            kind("MATCH (a)-[r*1..2]->(b) DELETE r"),
            wk("r", "a node or relationship", "a list of relationships")
        );
        ok("MATCH (a)-[r]->(b) SET r.x = 1");
        ok("MATCH (a)-[r]->(b) DELETE r, a");
    }

    #[test]
    fn property_access_rules() {
        assert_eq!(kind("MATCH (n) RETURN n.a.b"), K::PropertyOnExpr);
        assert_eq!(kind("RETURN $p.x"), K::PropertyOnExpr);
        assert_eq!(
            kind("MATCH (a)-[r*1..2]->(b) RETURN r.x"),
            wk("r", "a node, relationship or value", "a list of relationships")
        );
    }

    // ---- writes ------------------------------------------------------------

    #[test]
    fn new_nodes_need_labels() {
        assert_eq!(kind("CREATE (n)"), K::MissingLabel { clause: "CREATE" });
        assert_eq!(kind("CREATE (:L)-[:R]->()"), K::MissingLabel { clause: "CREATE" });
        assert_eq!(
            kind("MERGE (n {k: 1})"),
            K::MissingLabel { clause: "MERGE" }
        );
    }

    #[test]
    fn bound_nodes_cannot_be_redeclared() {
        assert_eq!(
            kind("MATCH (a) CREATE (a:Other)"),
            K::RedeclaredNode("a".into())
        );
        assert_eq!(
            kind("MATCH (a) CREATE (a {x: 1})"),
            K::RedeclaredNode("a".into())
        );
        assert_eq!(
            kind("MATCH (a) MERGE (a:Other)"),
            K::RedeclaredNode("a".into())
        );
    }

    #[test]
    fn relationships_in_writes() {
        assert_eq!(
            kind("MATCH (a),(b) CREATE (a)-[:A|B]->(b)"),
            K::RelNeedsOneType { clause: "CREATE" }
        );
        assert_eq!(
            kind("MATCH (a),(b) CREATE (a)-[]->(b)"),
            K::RelNeedsOneType { clause: "CREATE" }
        );
        assert_eq!(
            kind("MATCH (a),(b) CREATE (a)-[:R]-(b)"),
            K::RelNeedsDirection { clause: "CREATE" }
        );
        assert_eq!(
            kind("MATCH (a),(b) MERGE (a)-[:R*1..2]->(b)"),
            K::VarLengthInWrite { clause: "MERGE" }
        );
    }

    #[test]
    fn relationship_variables_cannot_be_reused() {
        assert_eq!(
            kind("MATCH (a)-[r]->(b), (c)-[r]->(d) RETURN a"),
            K::ReusedRelationship("r".into())
        );
        assert_eq!(
            kind("MATCH (a)-[r]->(b) MATCH (c)-[r]->(d) RETURN a"),
            K::ReusedRelationship("r".into())
        );
    }

    // ---- aggregation -------------------------------------------------------

    #[test]
    fn aggregate_placement() {
        assert_eq!(
            kind("MATCH (n) RETURN count(*) + 1"),
            K::AggregateNotWholeItem("count")
        );
        assert_eq!(
            kind("MATCH (n) WHERE count(*) > 1 RETURN n"),
            K::AggregateNotAllowed {
                func: "count",
                place: "WHERE"
            }
        );
        assert_eq!(
            kind("MATCH (n) SET n.x = max(n.y)"),
            K::AggregateNotAllowed {
                func: "max",
                place: "SET"
            }
        );
        assert_eq!(
            kind("MATCH (n {x: count(*)}) RETURN n"),
            K::AggregateNotAllowed {
                func: "count",
                place: "a property map"
            }
        );
        assert_eq!(
            kind("MATCH (n) RETURN sum(count(n))"),
            K::NestedAggregate("count")
        );
        assert_eq!(
            kind("MATCH (n) UNWIND collect(n) AS x RETURN x"),
            K::BadUnwind
        );
    }

    #[test]
    fn valid_aggregates() {
        ok("MATCH (n) RETURN count(*) AS c");
        ok("MATCH (n) RETURN count(DISTINCT n.name) AS c, n.kind AS k");
        ok("MATCH (n) RETURN collect(n.name) AS names, sum(n.x) AS s, avg(n.x) AS a, min(n.x) AS lo, max(n.x) AS hi");
        ok("MATCH (n) WITH n.kind AS k, count(*) AS c WHERE c > 1 RETURN k, c");
    }

    #[test]
    fn projection_info_for_grouping() {
        let src = "MATCH (n:P) RETURN n, n.name AS name, count(*) AS c";
        let (st, res) = analyze(src);
        let a = res.unwrap();
        let Clause::Return(p) = &st.clauses[1] else {
            panic!()
        };
        let info = a.projection(p).unwrap();
        assert!(info.aggregating);
        assert_eq!(info.keys, [0, 1]);
        assert_eq!(
            cols(&a),
            [
                ("n", VarKind::Node),
                ("name", VarKind::Value),
                ("c", VarKind::Value)
            ]
        );

        let a = ok("MATCH (n) RETURN n");
        let (st, _) = analyze("MATCH (n) RETURN n");
        let Clause::Return(p) = &st.clauses[1] else {
            panic!()
        };
        assert!(!a.projection(p).unwrap().aggregating);
    }

    // ---- columns -----------------------------------------------------------

    #[test]
    fn column_names() {
        let a = ok("MATCH (n) RETURN n.name, id(n), n, n.x AS y");
        assert_eq!(
            cols(&a),
            [
                ("n.name", VarKind::Value),
                ("id(n)", VarKind::Value),
                ("n", VarKind::Node),
                ("y", VarKind::Value)
            ]
        );
    }

    #[test]
    fn duplicate_columns() {
        assert_eq!(
            kind("MATCH (n) RETURN n.a, n.a"),
            K::DuplicateColumn("n.a".into())
        );
        assert_eq!(
            kind("MATCH (n) RETURN n AS x, n.a AS x"),
            K::DuplicateColumn("x".into())
        );
        assert_eq!(
            kind("MATCH (n) WITH *, n RETURN n"),
            K::DuplicateColumn("n".into())
        );
    }

    #[test]
    fn star_expansion() {
        assert_eq!(kind("RETURN *"), K::StarWithNoVariables);
        // Anonymous nodes and relationships are not returned by `*`.
        let a = ok("MATCH (n)-[:R]->() RETURN *");
        assert_eq!(cols(&a), [("n", VarKind::Node)]);
        let a = ok("MATCH (a)-[r]->(b) RETURN *");
        assert_eq!(
            cols(&a),
            [
                ("a", VarKind::Node),
                ("r", VarKind::Rel),
                ("b", VarKind::Node)
            ]
        );
    }

    #[test]
    fn aliases_carry_kinds() {
        let a = ok("MATCH (n) WITH n AS m RETURN m");
        assert_eq!(cols(&a), [("m", VarKind::Node)]);
        ok("MATCH (n) WITH n AS m SET m.x = 1");
        let a = ok("MATCH (a)-[r*1..2]->(b) RETURN r");
        assert_eq!(cols(&a), [("r", VarKind::RelList)]);
    }

    // ---- pagination, unwind, functions -----------------------------------------

    #[test]
    fn pagination_rules() {
        ok("MATCH (n) RETURN n SKIP 5 LIMIT 10");
        ok("MATCH (n) RETURN n SKIP $s LIMIT $l");
        assert_eq!(kind("MATCH (n) RETURN n LIMIT -1"), K::BadPagination("LIMIT"));
        assert_eq!(kind("MATCH (n) RETURN n LIMIT 1 + 1"), K::BadPagination("LIMIT"));
        assert_eq!(kind("MATCH (n) RETURN n SKIP n.x"), K::BadPagination("SKIP"));
        assert_eq!(kind("MATCH (n) RETURN n LIMIT 1.5"), K::BadPagination("LIMIT"));
    }

    #[test]
    fn unwind_rules() {
        ok("UNWIND $ids AS x RETURN x");
        ok("MATCH (n) WITH collect(n.name) AS names UNWIND names AS x RETURN x");
        assert_eq!(kind("UNWIND 1 AS x RETURN x"), K::BadUnwind);
        assert_eq!(kind("MATCH (n) UNWIND labels(n) AS l RETURN l"), K::BadUnwind);
        assert_eq!(kind("UNWIND [[1]] AS x RETURN x"), K::NestedList);
        assert_eq!(
            kind("MATCH (n) UNWIND n AS x RETURN x"),
            wk("n", "a value holding a list", "a node")
        );
        assert_eq!(
            kind("MATCH (n) UNWIND [1] AS n RETURN n"),
            K::DuplicateVariable("n".into())
        );
    }

    #[test]
    fn function_arity_and_distinct() {
        assert_eq!(
            kind("MATCH (n) RETURN id(n, n)"),
            K::WrongArgCount {
                func: "id",
                expected: "1".into(),
                got: 2
            }
        );
        assert_eq!(
            kind("RETURN coalesce()"),
            K::WrongArgCount {
                func: "coalesce",
                expected: "at least 1".into(),
                got: 0
            }
        );
        assert_eq!(
            kind("MATCH (n) RETURN count()"),
            K::WrongArgCount {
                func: "count",
                expected: "1".into(),
                got: 0
            }
        );
        assert_eq!(
            kind("MATCH (n) RETURN id(DISTINCT n)"),
            K::DistinctOnScalar("id")
        );
        ok("MATCH (n) RETURN coalesce(n.a, n.b, 0) AS v");
    }

    #[test]
    fn nested_lists_are_rejected() {
        assert_eq!(kind("RETURN [[1], [2]]"), K::NestedList);
        ok("RETURN [1, 2, 3]");
    }

    // ---- derived information -------------------------------------------------

    #[test]
    fn node_bindings_distinguish_declare_from_reference() {
        let (st, res) = analyze("MATCH (a) MATCH (a)-[:R]->(b) RETURN b");
        let a = res.unwrap();
        let Clause::Match(m0) = &st.clauses[0] else {
            panic!()
        };
        let Clause::Match(m1) = &st.clauses[1] else {
            panic!()
        };
        let first = a.node(&m0.patterns[0].start).unwrap();
        assert_eq!((first.name.as_str(), first.declares, first.generated), ("a", true, false));
        let again = a.node(&m1.patterns[0].start).unwrap();
        assert_eq!((again.name.as_str(), again.declares), ("a", false));
        let b = a.node(&m1.patterns[0].hops[0].node).unwrap();
        assert_eq!((b.name.as_str(), b.declares), ("b", true));
    }

    #[test]
    fn anonymous_names_are_generated_and_unique() {
        let (st, res) = analyze("MATCH (a)-[:R]->()-[:S]->() RETURN a");
        let a = res.unwrap();
        let Clause::Match(m) = &st.clauses[0] else {
            panic!()
        };
        let p = &m.patterns[0];
        let mut names = Vec::new();
        for h in &p.hops {
            let r = a.rel(&h.rel).unwrap();
            assert!(r.generated && !r.var_length);
            names.push(r.name.clone());
            let n = a.node(&h.node).unwrap();
            assert!(n.generated && n.declares);
            names.push(n.name.clone());
        }
        let unique: HashSet<_> = names.iter().collect();
        assert_eq!(unique.len(), names.len());
    }

    #[test]
    fn generated_names_avoid_user_names() {
        let (st, res) = analyze("MATCH (_anon0)-[:R]->() RETURN _anon0");
        let a = res.unwrap();
        let Clause::Match(m) = &st.clauses[0] else {
            panic!()
        };
        let h = &m.patterns[0].hops[0];
        assert_ne!(a.rel(&h.rel).unwrap().name, "_anon0");
        assert_ne!(a.node(&h.node).unwrap().name, "_anon0");
        assert_eq!(a.node(&m.patterns[0].start).unwrap().name, "_anon0");
    }

    #[test]
    fn variable_kinds_are_recorded_per_use() {
        let src = "MATCH (a)-[r]->(b) RETURN r.x, a.y";
        let (st, res) = analyze(src);
        let a = res.unwrap();
        let Clause::Return(p) = &st.clauses[1] else {
            panic!()
        };
        let ExprKind::Property(base, _) = &p.items[0].expr.kind else {
            panic!()
        };
        assert_eq!(a.var_kind(base), Some(VarKind::Rel));
        let ExprKind::Property(base, _) = &p.items[1].expr.kind else {
            panic!()
        };
        assert_eq!(a.var_kind(base), Some(VarKind::Node));
    }

    #[test]
    fn variable_length_binding() {
        let (st, res) = analyze("MATCH (a)-[r:R*1..2]->(b) RETURN r");
        let a = res.unwrap();
        let Clause::Match(m) = &st.clauses[0] else {
            panic!()
        };
        let rb = a.rel(&m.patterns[0].hops[0].rel).unwrap();
        assert_eq!(rb.name, "r");
        assert!(rb.var_length && !rb.generated);
    }

    #[test]
    fn params_are_collected() {
        let a = ok("MATCH (n {a: $a}) WHERE n.b = $b UNWIND $ids AS x \
                    RETURN n, x SKIP $s LIMIT $l");
        let got: Vec<_> = a.params.iter().map(String::as_str).collect();
        assert_eq!(got, ["a", "b", "ids", "l", "s"]);
    }

    #[test]
    fn writes_flag() {
        assert!(!ok("MATCH (n) RETURN n").writes);
        assert!(ok("MATCH (n) SET n.x = 1").writes);
        assert!(ok("CREATE (n:L) RETURN n").writes);
        assert!(ok("MATCH (n) DETACH DELETE n").writes);
    }

    #[test]
    fn error_rendering_points_at_the_problem() {
        let src = "MATCH (n)\nRETURN m";
        let out = err(src).render(src);
        assert!(out.contains("2:8"), "{out}");
        assert!(out.contains("variable `m` is not defined"));
    }

    // ---- quantifiers ---------------------------------------------------------

    #[test]
    fn the_simple_path_query() {
        // The motivating example: find all simple (no repeated node) paths
        // between two people and return the shortest first.
        let a = ok(
            "MATCH (start:Person {name: $start}) \
             MATCH (end:Person {name: $end}) \
             MATCH p = (start)-[*]-(end) \
             WHERE ALL(n IN nodes(p) WHERE SINGLE(m IN nodes(p) WHERE m = n)) \
             RETURN p, length(p) AS pathLength \
             ORDER BY pathLength",
        );
        assert_eq!(
            cols(&a),
            [("p", VarKind::Path), ("pathLength", VarKind::Value)]
        );
        let got: Vec<_> = a.params.iter().map(String::as_str).collect();
        assert_eq!(got, ["end", "start"]);
    }

    #[test]
    fn quantifier_element_kinds() {
        // Over nodes(p)/relationships(p), the loop variable is a node or
        // relationship, so functions like labels()/type() work on it.
        ok("MATCH p = (a)-->(b) RETURN ALL(n IN nodes(p) WHERE 'X' IN labels(n))");
        ok("MATCH p = (a)-->(b) RETURN ALL(r IN relationships(p) WHERE type(r) = 'R')");
        assert_eq!(
            kind("MATCH p = (a)-->(b) RETURN ALL(n IN nodes(p) WHERE id(n.x) = 1)"),
            K::FunctionNeedsVariable("id")
        );
        // Over anything else, it is a plain value.
        ok("RETURN ALL(x IN [1, 2, 3] WHERE x > 0)");
        ok("MATCH (n) RETURN ALL(x IN n.tags WHERE x = 'a')");
        ok("RETURN ALL(x IN $xs WHERE x > 0)");
    }

    #[test]
    fn quantifiers_see_outer_scope_and_forbid_aggregates() {
        ok("MATCH (n) RETURN ALL(x IN n.tags WHERE x = n.name)");
        assert_eq!(
            kind("MATCH (n) RETURN ALL(x IN n.tags WHERE count(*) > 1)"),
            K::AggregateNotAllowed {
                func: "count",
                place: "a quantifier"
            }
        );
        assert_eq!(
            kind("RETURN ALL(x IN [count(*)] WHERE x > 1)"),
            K::AggregateNotAllowed {
                func: "count",
                place: "a quantifier"
            }
        );
    }

    #[test]
    fn quantifier_variable_scoping() {
        // The loop variable is not visible outside the quantifier.
        assert_eq!(
            kind("RETURN ALL(x IN [1] WHERE x > 0), x"),
            K::UndefinedVariable("x".into())
        );
        // It cannot shadow an existing name.
        assert_eq!(
            kind("MATCH (n) RETURN ALL(n IN [1] WHERE n > 0)"),
            K::QuantifierShadowsVariable("n".into())
        );
        // Nested quantifiers with the same variable name are shadowing too.
        assert_eq!(
            kind("RETURN ALL(x IN [1] WHERE ANY(x IN [2] WHERE x > 0))"),
            K::QuantifierShadowsVariable("x".into())
        );
        // ...but siblings may reuse a name freely.
        ok("RETURN ALL(x IN [1] WHERE x > 0) AND ANY(x IN [2] WHERE x > 0)");
    }

    #[test]
    fn generated_names_avoid_quantifier_variable_names() {
        let (st, res) = analyze("MATCH _anon0 = ()-[]->() WHERE ALL(x IN nodes(_anon0) WHERE x = x) RETURN 1");
        let a = res.unwrap();
        let Clause::Match(m) = &st.clauses[0] else {
            panic!()
        };
        assert_ne!(a.node(&m.patterns[0].start).unwrap().name, "_anon0");
    }

    // ---- paths -------------------------------------------------------------

    #[test]
    fn path_variables() {
        let a = ok("MATCH p = (a)-[:R*1..3]->(b) RETURN p");
        assert_eq!(cols(&a), [("p", VarKind::Path)]);

        let (st, res) = analyze("MATCH p = (a)-->(b), q = (b)-->(c) RETURN p, q");
        let a = res.unwrap();
        let Clause::Match(m) = &st.clauses[0] else {
            panic!()
        };
        assert_eq!(a.path(&m.patterns[0]).unwrap().name, "p");
        assert_eq!(a.path(&m.patterns[1]).unwrap().name, "q");
        assert_eq!(cols(&a), [("p", VarKind::Path), ("q", VarKind::Path)]);

        // A pattern with no path variable has no path binding.
        let (st, res) = analyze("MATCH (a)-->(b) RETURN a");
        let a = res.unwrap();
        let Clause::Match(m) = &st.clauses[0] else {
            panic!()
        };
        assert!(a.path(&m.patterns[0]).is_none());

        // Anonymous parts of a path still get names, so a backend can
        // assemble the path.
        let (st, res) = analyze("MATCH p = ()-[]->() RETURN p");
        let a = res.unwrap();
        let Clause::Match(m) = &st.clauses[0] else {
            panic!()
        };
        let pat = &m.patterns[0];
        assert!(a.node(&pat.start).unwrap().generated);
        assert!(a.rel(&pat.hops[0].rel).unwrap().generated);
        assert!(a.node(&pat.hops[0].node).unwrap().generated);

        // Paths survive OPTIONAL MATCH and WITH, and `*` includes them.
        ok("MATCH (a) OPTIONAL MATCH p = (a)-->(b) RETURN p");
        let a = ok("MATCH p = (a)-->(b) WITH p AS q RETURN q");
        assert_eq!(cols(&a), [("q", VarKind::Path)]);
        let a = ok("MATCH p = (a)-->(b) RETURN *");
        assert_eq!(
            cols(&a),
            [
                ("a", VarKind::Node),
                ("b", VarKind::Node),
                ("p", VarKind::Path)
            ]
        );
    }

    #[test]
    fn path_functions() {
        ok("MATCH p = (a)-->(b) RETURN length(p) AS len, nodes(p) AS ns, relationships(p) AS rs");
        assert_eq!(
            kind("MATCH (a) RETURN length(a)"),
            wk("a", "a path", "a node")
        );
        assert_eq!(
            kind("MATCH p = (a)-->(b) RETURN nodes(a)"),
            wk("a", "a path", "a node")
        );
        assert_eq!(
            kind("MATCH p = (a)-->(b) RETURN length(p.x)"),
            K::FunctionNeedsVariable("length")
        );
        assert_eq!(
            kind("MATCH p = (a)-->(b) RETURN length(p, p)"),
            K::WrongArgCount {
                func: "length",
                expected: "1".into(),
                got: 2
            }
        );
        // Unwinding them yields nodes / relationships, not plain values.
        let a = ok("MATCH p = (a)-->(b) UNWIND nodes(p) AS n RETURN n");
        assert_eq!(cols(&a), [("n", VarKind::Node)]);
        let a = ok("MATCH p = (a)-->(b) UNWIND relationships(p) AS r RETURN r");
        assert_eq!(cols(&a), [("r", VarKind::Rel)]);
        ok("MATCH p = (a)-->(b) UNWIND relationships(p) AS r SET r.seen = true");
    }

    #[test]
    fn path_variable_rules() {
        assert_eq!(
            kind("MATCH p = (a)-->(b) RETURN p.x"),
            wk("p", "a node, relationship or value", "a path")
        );
        assert_eq!(
            kind("MATCH p = (a)-->(b) MATCH p = (a)-->(c) RETURN p"),
            K::DuplicateVariable("p".into())
        );
        assert_eq!(
            kind("MATCH (p) MATCH p = (a)-->(b) RETURN p"),
            K::DuplicateVariable("p".into())
        );
        assert_eq!(
            kind("MATCH a = (a)-->(b) RETURN a"),
            K::DuplicateVariable("a".into())
        );
        assert_eq!(
            kind("CREATE p = (a:A)-[:R]->(b:B)"),
            K::PathVariableInWrite { clause: "CREATE" }
        );
        assert_eq!(
            kind("MATCH (a),(b) MERGE p = (a)-[:R]->(b)"),
            K::PathVariableInWrite { clause: "MERGE" }
        );
        assert_eq!(
            kind("MATCH p = (a)-->(b) DELETE p"),
            wk("p", "a node or relationship", "a path")
        );
        assert_eq!(
            kind("MATCH p = (a)-->(b) UNWIND p AS x RETURN x"),
            wk("p", "a value holding a list", "a path")
        );
    }

    #[test]
    fn generated_names_avoid_path_variable_names() {
        let (st, res) = analyze("MATCH _anon0 = ()-[]->() RETURN _anon0");
        let a = res.unwrap();
        let Clause::Match(m) = &st.clauses[0] else {
            panic!()
        };
        let pat = &m.patterns[0];
        assert_ne!(a.node(&pat.start).unwrap().name, "_anon0");
        assert_ne!(a.rel(&pat.hops[0].rel).unwrap().name, "_anon0");
    }
}