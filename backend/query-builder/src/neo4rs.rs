//! Neo4j backend (feature `neo4rs`): prints the query to Cypher, runs it
//! through the `neo4rs` driver, and maps the rows back into
//! [`values`](crate::values).
//!
//! # What this fixes relative to the previous backend
//!
//! * **Errors mid-stream are surfaced.** The old loop
//!   `while let Ok(Some(row)) = stream.next().await` silently ended on an
//!   error, returning a truncated result as if it were complete.
//! * **Nothing is silently turned into `Null`.** A value or property of a
//!   type we can't represent is a [`ErrorKind::Decode`] error naming the
//!   column, not missing data. (A real null, e.g. an `OPTIONAL MATCH` that
//!   found nothing, is still `Scalar(Null)`.)
//! * **Null parameters are bound as null.** They used to be skipped, so the
//!   server complained about a "missing parameter".
//! * **Parameters are checked before anything is sent**
//!   ([`Query::check_params`]).
//! * **Errors are classified** from the Neo4j status code (retryable,
//!   constraint violation, rejected, ...) and carry the Cypher that ran for
//!   logging; their `Display` deliberately does not include it.
//! * **Columns are read by their known kind** (`resolve::Analysis::result`)
//!   instead of trying every type in turn.
//!
//! # Assumptions about the `neo4rs` driver
//!
//! Everything reused from the previous backend already compiled. These are
//! new, and are the first place to look if this does not build or behave:
//!
//! 1. `Row::get::<Option<T>>(col)` yields `Ok(None)` for a null and `Err` for
//!    a type mismatch (used to tell "null" from "unreadable").
//! 2. `Query::param(name, Option::<String>::None)` binds a null.
//! 3. `neo4rs::Error` is `Display + Debug + Send + Sync + 'static`.
//! 4. The text of a server failure (its `Display` or `Debug`) contains the
//!    Neo4j status code, e.g. `Neo.ClientError.Statement.SyntaxError`. If a
//!    driver version stops including it, [`extract_code`] returns `None` and
//!    errors fall back to [`ErrorKind::Driver`] — nothing breaks, they are
//!    just less specific.

use crate::cypher::print;
use crate::query::{Query, QueryError};
use crate::resolve::{Column, VarKind};
use crate::values::{Node, Path, PropertyValue, QueryResult, Relation, Row, RowValue};
use ::neo4rs as driver;
use ::neo4rs::{Graph, Node as NeoNode, Path as NeoPath, Relation as NeoRelation, Row as NeoRow, Txn};
use crate::schema::SchemaOp;
use std::collections::{BTreeMap, HashMap};
use std::fmt;

// ====================================================================== //
// Errors
// ====================================================================== //

pub type BoxError = Box<dyn std::error::Error + Send + Sync + 'static>;

fn code_suffix(code: &Option<String>) -> String {
    match code {
        Some(c) => format!(" ({c})"),
        None => String::new(),
    }
}

/// What went wrong. `Display` is plain language that is safe to show to an
/// end user (no Cypher, no server message); the details are in the fields
/// and the `source` chain, for logs.
#[derive(Debug, thiserror::Error)]
pub enum ErrorKind {
    /// The query itself is invalid or its parameters don't match: a caller
    /// bug, detected before anything was sent.
    #[error(transparent)]
    Query(#[from] QueryError),

    /// Could not reach the database, or the connection dropped. Retryable.
    #[error("the database is unavailable")]
    Unavailable {
        #[source]
        source: BoxError,
    },

    /// Bad credentials or missing permissions.
    #[error("the database refused the request as unauthorized{}", code_suffix(.code))]
    Unauthorized {
        code: Option<String>,
        #[source]
        source: BoxError,
    },

    /// A temporary condition (deadlock, leader change, ...). Retryable.
    #[error("the database could not complete the request right now{}", code_suffix(.code))]
    Transient {
        code: Option<String>,
        #[source]
        source: BoxError,
    },

    /// The change would violate a database constraint (e.g. uniqueness).
    #[error("the change violates a database constraint{}", code_suffix(.code))]
    ConstraintViolation {
        code: Option<String>,
        #[source]
        source: BoxError,
    },

    /// The database rejected the request as invalid (syntax, types,
    /// missing parameter, ...). Almost always a bug in the generated query.
    #[error("the database rejected the request{}", code_suffix(.code))]
    Rejected {
        code: Option<String>,
        #[source]
        source: BoxError,
    },

    /// An internal error on the database side.
    #[error("the database reported an internal error{}", code_suffix(.code))]
    Database {
        code: Option<String>,
        #[source]
        source: BoxError,
    },

    /// A driver error we could not classify.
    #[error("the database driver reported an error")]
    Driver {
        #[source]
        source: BoxError,
    },

    /// The query ran, but a value in the result could not be read.
    #[error("could not read column `{column}` of the result: {detail}")]
    Decode { column: String, detail: String },
}

/// An execution failure, with the Cypher that was running (if it got that
/// far) available for logging via [`Error::cypher`].
#[derive(Debug)]
pub struct Error {
    kind: ErrorKind,
    cypher: Option<String>,
}

impl Error {
    pub fn new(kind: ErrorKind) -> Self {
        Self { kind, cypher: None }
    }

    pub fn with_cypher(mut self, cypher: impl Into<String>) -> Self {
        self.cypher = Some(cypher.into());
        self
    }

    pub fn kind(&self) -> &ErrorKind {
        &self.kind
    }

    pub fn into_kind(self) -> ErrorKind {
        self.kind
    }

    /// The Cypher text that was executing. For logs only.
    pub fn cypher(&self) -> Option<&str> {
        self.cypher.as_deref()
    }

    /// The Neo4j status code, when the server supplied one.
    pub fn code(&self) -> Option<&str> {
        match &self.kind {
            ErrorKind::Unauthorized { code, .. }
            | ErrorKind::Transient { code, .. }
            | ErrorKind::ConstraintViolation { code, .. }
            | ErrorKind::Rejected { code, .. }
            | ErrorKind::Database { code, .. } => code.as_deref(),
            _ => None,
        }
    }

    /// The class of the Neo4j status code, when there is one.
    pub fn status_class(&self) -> StatusClass {
        match self.code() {
            Some(code) => StatusClass::of(code),
            None => StatusClass::Unknown,
        }
    }

    /// For a constraint violation, which label and property it was on, as
    /// far as the server's message says.
    pub fn constraint(&self) -> Option<ConstraintInfo> {
        match &self.kind {
            ErrorKind::ConstraintViolation { source, .. } => {
                Some(ConstraintInfo::parse(&format!("{source} {source:?}")))
            }
            _ => None,
        }
    }

    /// `true` if running the same statement again may succeed.
    pub fn is_retryable(&self) -> bool {
        matches!(
            self.kind,
            ErrorKind::Unavailable { .. } | ErrorKind::Transient { .. }
        )
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.kind, f)
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        std::error::Error::source(&self.kind)
    }
}

impl From<QueryError> for Error {
    fn from(e: QueryError) -> Self {
        Error::new(ErrorKind::Query(e))
    }
}

impl From<ErrorKind> for Error {
    fn from(kind: ErrorKind) -> Self {
        Error::new(kind)
    }
}

fn decode(column: &str, detail: impl Into<String>) -> Error {
    Error::new(ErrorKind::Decode {
        column: column.to_string(),
        detail: detail.into(),
    })
}

/// The classification part of a Neo4j status code
/// (`Neo.<Classification>.<Category>.<Title>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusClass {
    ClientError,
    ClientNotification,
    TransientError,
    DatabaseError,
    Unknown,
}

impl StatusClass {
    pub fn of(code: &str) -> StatusClass {
        match code.split('.').nth(1) {
            Some("ClientError") => StatusClass::ClientError,
            Some("ClientNotification") => StatusClass::ClientNotification,
            Some("TransientError") => StatusClass::TransientError,
            Some("DatabaseError") => StatusClass::DatabaseError,
            _ => StatusClass::Unknown,
        }
    }
}

/// What a uniqueness violation was about. Neo4j only reports this in the
/// message text (`Node(5) already exists with label `IdentKey` and property
/// `k` = 'x'`), so either part may be missing if the wording changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConstraintInfo {
    pub label: Option<String>,
    pub property: Option<String>,
}

impl ConstraintInfo {
    pub(crate) fn parse(text: &str) -> ConstraintInfo {
        fn after(text: &str, marker: &str) -> Option<String> {
            let start = text.find(marker)? + marker.len();
            let rest = &text[start..];
            let end = rest.find('`')?;
            Some(rest[..end].to_string())
        }
        ConstraintInfo {
            label: after(text, "label `"),
            property: after(text, "property `"),
        }
    }
}

// ---- classification ----------------------------------------------------------

/// The Neo4j status code (`Neo.<Classification>.<Category>.<Title>`) inside
/// an error's text, if there is one.
pub(crate) fn extract_code(text: &str) -> Option<&str> {
    let start = text.find("Neo.")?;
    let rest = &text[start..];
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '.'))
        .unwrap_or(rest.len());
    let code = rest[..end].trim_end_matches('.');
    (code.split('.').count() >= 3).then_some(code)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum CodeClass {
    Transient,
    Constraint,
    Security,
    Rejected,
    Database,
    Unknown,
}

pub(crate) fn classify_code(code: &str) -> CodeClass {
    let mut parts = code.split('.');
    let _neo = parts.next();
    let class = parts.next();
    let category = parts.next();
    let title = parts.next();
    match (class, category, title) {
        (Some("TransientError"), _, _) => CodeClass::Transient,
        (Some("ClientError"), Some("Schema"), Some(t)) if t.starts_with("Constraint") => {
            CodeClass::Constraint
        }
        (Some("ClientError"), Some("Security"), _) => CodeClass::Security,
        (Some("ClientError"), _, _) => CodeClass::Rejected,
        (Some("DatabaseError"), _, _) => CodeClass::Database,
        _ => CodeClass::Unknown,
    }
}

/// Driver errors that carry no status code but mean "cannot talk to the
/// server", recognized by the variant name at the start of their `Debug`.
pub(crate) fn looks_like_connection(debug: &str) -> bool {
    ["ConnectionError", "IOError"]
        .iter()
        .any(|p| debug.starts_with(p))
}

pub(crate) fn looks_like_auth(debug: &str) -> bool {
    debug.starts_with("AuthenticationError")
}

/// Classifies an error the driver returned outside [`execute`], such as
/// from a transaction's commit.
pub fn classify_driver_error(e: driver::Error) -> Error {
    classify(e)
}

fn classify(e: driver::Error) -> Error {
    let text = e.to_string();
    let debug = format!("{e:?}");
    let code = extract_code(&text)
        .or_else(|| extract_code(&debug))
        .map(str::to_string);
    let source: BoxError = Box::new(e);

    let kind = match code.as_deref().map(classify_code) {
        Some(CodeClass::Transient) => ErrorKind::Transient { code, source },
        Some(CodeClass::Constraint) => ErrorKind::ConstraintViolation { code, source },
        Some(CodeClass::Security) => ErrorKind::Unauthorized { code, source },
        Some(CodeClass::Rejected) => ErrorKind::Rejected { code, source },
        Some(CodeClass::Database) => ErrorKind::Database { code, source },
        Some(CodeClass::Unknown) | None => {
            if looks_like_connection(&debug) {
                ErrorKind::Unavailable { source }
            } else if looks_like_auth(&debug) {
                ErrorKind::Unauthorized { code, source }
            } else {
                ErrorKind::Driver { source }
            }
        }
    };
    Error::new(kind)
}

// ====================================================================== //
// Execution
// ====================================================================== //

/// Runs `query` against Neo4j and collects its rows.
///
/// Fails before sending anything if the bound parameters don't match the
/// ones the query uses.
pub async fn execute(graph: &Graph, query: &Query) -> Result<QueryResult, Error> {
    query.check_params()?;
    let cypher = print(query.statement());
    let columns = query.analysis().result.clone().unwrap_or_default();
    let result = run(graph, &cypher, query, &columns).await;
    result.map_err(|e| e.with_cypher(cypher))
}

/// Runs `query` inside an open transaction and collects its rows. Nothing
/// is committed; the caller commits or rolls back `txn`.
pub async fn execute_in(txn: &mut Txn, query: &Query) -> Result<QueryResult, Error> {
    query.check_params()?;
    let cypher = print(query.statement());
    let columns = query.analysis().result.clone().unwrap_or_default();
    let result = run_in(txn, &cypher, query, &columns).await;
    result.map_err(|e| e.with_cypher(cypher))
}

fn driver_query(cypher: &str, query: &Query) -> driver::Query {
    let mut q = driver::query(cypher);
    for (name, value) in query.parameters() {
        q = q.param(name, to_bolt(value));
    }
    q
}

async fn run(
    graph: &Graph,
    cypher: &str,
    query: &Query,
    columns: &[Column],
) -> Result<QueryResult, Error> {
    let mut stream = graph.execute(driver_query(cypher, query)).await.map_err(classify)?;
    let mut rows = Vec::new();
    loop {
        match stream.next().await {
            Ok(Some(neo_row)) => rows.push(map_row(&neo_row, columns)?),
            Ok(None) => break,
            // The old code ended the loop here, silently truncating.
            Err(e) => return Err(classify(e)),
        }
    }
    Ok(QueryResult { rows })
}

async fn run_in(txn: &mut Txn, cypher: &str, query: &Query, columns: &[Column]) -> Result<QueryResult, Error> {
    let mut stream = txn.execute(driver_query(cypher, query)).await.map_err(classify)?;
    let mut rows = Vec::new();
    loop {
        match stream.next(txn.handle()).await {
            Ok(Some(neo_row)) => rows.push(map_row(&neo_row, columns)?),
            Ok(None) => break,
            Err(e) => return Err(classify(e)),
        }
    }
    Ok(QueryResult { rows })
}

fn to_bolt(value: &PropertyValue) -> driver::BoltType {
    fn map(m: &BTreeMap<String, PropertyValue>) -> driver::BoltType {
        m.iter()
            .map(|(k, v)| (k.clone(), to_bolt(v)))
            .collect::<HashMap<String, driver::BoltType>>()
            .into()
    }
    match value {
        PropertyValue::String(s) => s.clone().into(),
        PropertyValue::Integer(i) => (*i).into(),
        PropertyValue::Float(f) => (*f).into(),
        PropertyValue::Boolean(b) => (*b).into(),
        PropertyValue::StringArray(v) => v.clone().into(),
        PropertyValue::IntegerArray(v) => v.clone().into(),
        PropertyValue::FloatArray(v) => v.clone().into(),
        PropertyValue::BooleanArray(v) => v.clone().into(),
        // An explicit null, not an omitted parameter.
        PropertyValue::Null => Option::<String>::None.into(),
        PropertyValue::Map(m) => map(m),
        PropertyValue::MapArray(ms) => ms.iter().map(map).collect::<Vec<_>>().into(),
    }
}

// ====================================================================== //
// Schema management
// ====================================================================== //

/// Creates every constraint and index in `ops` that doesn't exist yet.
/// Idempotent: each one is named deterministically and created with
/// `IF NOT EXISTS`. Schema statements can't share a transaction with data
/// writes in Neo4j, so each runs on its own.
pub async fn ensure(graph: &Graph, ops: &[SchemaOp]) -> Result<(), Error> {
    for op in ops {
        let cypher = op.to_cypher();
        graph
            .run(driver::query(&cypher))
            .await
            .map_err(|e| classify(e).with_cypher(cypher.clone()))?;
    }
    Ok(())
}

// ====================================================================== //
// Row mapping
// ====================================================================== //

fn null() -> RowValue {
    RowValue::Scalar(PropertyValue::Null)
}

fn map_row(row: &NeoRow, columns: &[Column]) -> Result<Row, Error> {
    let mut map = HashMap::with_capacity(columns.len());
    for col in columns {
        map.insert(col.name.clone(), read_column(row, col)?);
    }
    Ok(Row { columns: map })
}

/// Reads one column according to the kind the resolver assigned it.
fn read_column(row: &NeoRow, col: &Column) -> Result<RowValue, Error> {
    let name = col.name.as_str();
    match col.kind {
        VarKind::Node => match row.get::<Option<NeoNode>>(name) {
            Ok(Some(n)) => Ok(RowValue::Node(map_node(&n, name)?)),
            Ok(None) => Ok(null()),
            Err(e) => Err(decode(name, format!("expected a node ({e})"))),
        },
        VarKind::Rel => match row.get::<Option<NeoRelation>>(name) {
            Ok(Some(r)) => Ok(RowValue::Relation(map_relation(&r, name)?)),
            Ok(None) => Ok(null()),
            Err(e) => Err(decode(name, format!("expected a relationship ({e})"))),
        },
        VarKind::RelList => match row.get::<Option<Vec<NeoRelation>>>(name) {
            Ok(Some(rels)) => {
                let mut out = Vec::with_capacity(rels.len());
                for r in &rels {
                    out.push(RowValue::Relation(map_relation(r, name)?));
                }
                Ok(RowValue::List(out))
            }
            Ok(None) => Ok(null()),
            Err(e) => Err(decode(
                name,
                format!("expected a list of relationships ({e})"),
            )),
        },
        VarKind::Path => match row.get::<Option<NeoPath>>(name) {
            Ok(Some(p)) => Ok(RowValue::Path(map_path(&p, name)?)),
            Ok(None) => Ok(null()),
            Err(e) => Err(decode(name, format!("expected a path ({e})"))),
        },
        VarKind::Value => read_value(row, name),
    }
}

/// A column the resolver could only call a "value": a scalar, a list of
/// scalars, a collected list of nodes, or null. Types are tried in a fixed
/// order (integer before float, so a whole number is never widened); a
/// value that fits none is an error, never a silent `Null`.
fn read_value(row: &NeoRow, name: &str) -> Result<RowValue, Error> {
    macro_rules! attempt {
        ($t:ty, $wrap:expr) => {
            if let Ok(v) = row.get::<Option<$t>>(name) {
                return Ok(match v {
                    Some(v) => RowValue::Scalar($wrap(v)),
                    None => null(),
                });
            }
        };
    }
    attempt!(i64, PropertyValue::Integer);
    attempt!(f64, PropertyValue::Float);
    attempt!(bool, PropertyValue::Boolean);
    attempt!(String, PropertyValue::String);
    attempt!(Vec<i64>, PropertyValue::IntegerArray);
    attempt!(Vec<f64>, PropertyValue::FloatArray);
    attempt!(Vec<bool>, PropertyValue::BooleanArray);
    attempt!(Vec<String>, PropertyValue::StringArray);

    // `collect(n)` over nodes.
    if let Ok(v) = row.get::<Option<Vec<NeoNode>>>(name) {
        return match v {
            None => Ok(null()),
            Some(nodes) => {
                let mut out = Vec::with_capacity(nodes.len());
                for n in &nodes {
                    out.push(RowValue::Node(map_node(n, name)?));
                }
                Ok(RowValue::List(out))
            }
        };
    }
    // `relationships(p)`, or `collect(r)` over relationships.
    if let Ok(v) = row.get::<Option<Vec<NeoRelation>>>(name) {
        return match v {
            None => Ok(null()),
            Some(rels) => {
                let mut out = Vec::with_capacity(rels.len());
                for r in &rels {
                    out.push(RowValue::Relation(map_relation(r, name)?));
                }
                Ok(RowValue::List(out))
            }
        };
    }
    // `collect(p)` over paths.
    if let Ok(v) = row.get::<Option<Vec<NeoPath>>>(name) {
        return match v {
            None => Ok(null()),
            Some(paths) => {
                let mut out = Vec::with_capacity(paths.len());
                for p in &paths {
                    out.push(RowValue::Path(map_path(p, name)?));
                }
                Ok(RowValue::List(out))
            }
        };
    }
    Err(decode(name, "the value has a type that is not supported"))
}

/// Reads a property of a node or relationship. Integer before float, so a
/// whole number stays an integer.
macro_rules! typed_property {
    ($obj:expr, $key:expr) => {{
        let (o, k) = (&$obj, $key);
        if let Ok(v) = o.get::<i64>(k) {
            Some(PropertyValue::Integer(v))
        } else if let Ok(v) = o.get::<f64>(k) {
            Some(PropertyValue::Float(v))
        } else if let Ok(v) = o.get::<bool>(k) {
            Some(PropertyValue::Boolean(v))
        } else if let Ok(v) = o.get::<String>(k) {
            Some(PropertyValue::String(v))
        } else if let Ok(v) = o.get::<Vec<i64>>(k) {
            Some(PropertyValue::IntegerArray(v))
        } else if let Ok(v) = o.get::<Vec<f64>>(k) {
            Some(PropertyValue::FloatArray(v))
        } else if let Ok(v) = o.get::<Vec<bool>>(k) {
            Some(PropertyValue::BooleanArray(v))
        } else if let Ok(v) = o.get::<Vec<String>>(k) {
            Some(PropertyValue::StringArray(v))
        } else {
            None
        }
    }};
}

fn map_node(n: &NeoNode, column: &str) -> Result<Node, Error> {
    let mut properties = HashMap::new();
    for key in n.keys() {
        let value = typed_property!(n, key).ok_or_else(|| {
            decode(
                column,
                format!("property `{key}` of a node has a type that is not supported"),
            )
        })?;
        properties.insert(key.to_string(), value);
    }
    Ok(Node {
        id: n.id(),
        label: n.labels().into_iter().next().unwrap_or("").to_string(),
        labels: n.labels().into_iter().map(str::to_string).collect(),
        properties,
    })
}

fn map_relation(r: &NeoRelation, column: &str) -> Result<Relation, Error> {
    let mut properties = HashMap::new();
    for key in r.keys() {
        let value = typed_property!(r, key).ok_or_else(|| {
            decode(
                column,
                format!("property `{key}` of a relationship has a type that is not supported"),
            )
        })?;
        properties.insert(key.to_string(), value);
    }
    Ok(Relation {
        id: r.id(),
        label: r.typ().to_string(),
        from: r.start_node_id(),
        to: r.end_node_id(),
        properties,
    })
}

/// A path comes back as its nodes and its relationships in path order. The
/// driver reports a path's relationships without their stored direction, so
/// each relation's `from`/`to` are set to its neighbours in the path.
fn map_path(p: &NeoPath, column: &str) -> Result<Path, Error> {
    let neo_nodes = p.nodes();
    let neo_rels = p.rels();

    let mut nodes = Vec::with_capacity(neo_nodes.len());
    for n in &neo_nodes {
        nodes.push(map_node(n, column)?);
    }
    if nodes.len() != neo_rels.len() + 1 {
        return Err(decode(
            column,
            "a path has an inconsistent number of nodes and relationships",
        ));
    }

    let mut relations = Vec::with_capacity(neo_rels.len());
    for (i, r) in neo_rels.iter().enumerate() {
        let mut properties = HashMap::new();
        for key in r.keys() {
            let value = typed_property!(r, key).ok_or_else(|| {
                decode(
                    column,
                    format!("property `{key}` of a relationship has a type that is not supported"),
                )
            })?;
            properties.insert(key.to_string(), value);
        }
        relations.push(Relation {
            id: r.id(),
            label: r.typ().to_string(),
            from: nodes[i].id,
            to: nodes[i + 1].id,
            properties,
        });
    }
    Ok(Path { nodes, relations })
}

// ====================================================================== //
// Tests (the pure parts; nothing here talks to a database)
// ====================================================================== //

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_status_codes_from_error_text() {
        assert_eq!(
            extract_code(
                "unexpected response: Failure { code: \"Neo.ClientError.Statement.SyntaxError\", message: \"x\" }"
            ),
            Some("Neo.ClientError.Statement.SyntaxError")
        );
        assert_eq!(
            extract_code("Neo.TransientError.Transaction.DeadlockDetected: deadlock"),
            Some("Neo.TransientError.Transaction.DeadlockDetected")
        );
        assert_eq!(extract_code("connection reset by peer"), None);
        assert_eq!(extract_code("Neo.4j is a graph database"), None);
        assert_eq!(extract_code(""), None);
    }

    #[test]
    fn classifies_status_codes() {
        use CodeClass::*;
        for (code, want) in [
            ("Neo.TransientError.Transaction.DeadlockDetected", Transient),
            ("Neo.TransientError.General.DatabaseUnavailable", Transient),
            ("Neo.ClientError.Schema.ConstraintValidationFailed", Constraint),
            ("Neo.ClientError.Schema.ConstraintViolation", Constraint),
            ("Neo.ClientError.Security.Unauthorized", Security),
            ("Neo.ClientError.Security.Forbidden", Security),
            ("Neo.ClientError.Statement.SyntaxError", Rejected),
            ("Neo.ClientError.Statement.ParameterMissing", Rejected),
            ("Neo.ClientError.Schema.IndexNotFound", Rejected),
            ("Neo.DatabaseError.General.UnknownError", Database),
            ("Neo.Whatever", Unknown),
        ] {
            assert_eq!(classify_code(code), want, "for {code}");
        }
    }

    #[test]
    fn recognizes_connection_and_auth_errors_by_variant_name() {
        assert!(looks_like_connection("ConnectionError"));
        assert!(looks_like_connection("IOError { detail: \"broken pipe\" }"));
        assert!(!looks_like_connection("ConversionError"));
        assert!(looks_like_auth("AuthenticationError(\"bad credentials\")"));
        assert!(!looks_like_auth("ConnectionError"));
    }

    fn boxed(msg: &str) -> BoxError {
        msg.to_string().into()
    }

    #[test]
    fn status_classes() {
        assert_eq!(StatusClass::of("Neo.ClientError.Schema.ConstraintValidationFailed"), StatusClass::ClientError);
        assert_eq!(StatusClass::of("Neo.TransientError.Transaction.DeadlockDetected"), StatusClass::TransientError);
        assert_eq!(StatusClass::of("Neo.DatabaseError.General.UnknownError"), StatusClass::DatabaseError);
        assert_eq!(StatusClass::of("nonsense"), StatusClass::Unknown);
        let e = Error::new(ErrorKind::Transient {
            code: Some("Neo.TransientError.Transaction.LockClientStopped".into()),
            source: boxed("x"),
        });
        assert_eq!(e.status_class(), StatusClass::TransientError);
    }

    #[test]
    fn constraint_details_come_from_the_message() {
        let e = Error::new(ErrorKind::ConstraintViolation {
            code: Some("Neo.ClientError.Schema.ConstraintValidationFailed".into()),
            source: boxed("Node(5) already exists with label `IdentKey` and property `k` = 'a|b|c'"),
        });
        assert_eq!(
            e.constraint(),
            Some(ConstraintInfo {
                label: Some("IdentKey".into()),
                property: Some("k".into()),
            })
        );
        assert_eq!(decode("n", "x").constraint(), None);
    }

    #[test]
    fn map_parameters_convert_to_bolt_maps() {
        let mut row = BTreeMap::new();
        row.insert("name".to_string(), PropertyValue::from("Person"));
        row.insert("n".to_string(), PropertyValue::Integer(2));
        match to_bolt(&PropertyValue::MapArray(vec![row])) {
            driver::BoltType::List(l) => {
                assert_eq!(l.len(), 1);
                assert!(matches!(l.value[0], driver::BoltType::Map(_)));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn retryability_and_codes() {
        let transient = Error::new(ErrorKind::Transient {
            code: Some("Neo.TransientError.Transaction.DeadlockDetected".into()),
            source: boxed("deadlock"),
        });
        assert!(transient.is_retryable());
        assert_eq!(
            transient.code(),
            Some("Neo.TransientError.Transaction.DeadlockDetected")
        );

        let unavailable = Error::new(ErrorKind::Unavailable {
            source: boxed("refused"),
        });
        assert!(unavailable.is_retryable());
        assert_eq!(unavailable.code(), None);

        let constraint = Error::new(ErrorKind::ConstraintViolation {
            code: None,
            source: boxed("dup"),
        });
        assert!(!constraint.is_retryable());
        assert!(!decode("n", "x").is_retryable());
    }

    #[test]
    fn display_is_plain_language_without_cypher_or_server_messages() {
        let e = Error::new(ErrorKind::Rejected {
            code: Some("Neo.ClientError.Statement.SyntaxError".into()),
            source: boxed("Invalid input 'MATCH (n' at line 1"),
        })
        .with_cypher("MATCH (n");
        let shown = e.to_string();
        assert_eq!(
            shown,
            "the database rejected the request (Neo.ClientError.Statement.SyntaxError)"
        );
        assert!(!shown.contains("MATCH"));
        // ...but the details are still reachable for logs.
        assert_eq!(e.cypher(), Some("MATCH (n"));
        let source = std::error::Error::source(&e).expect("has a source");
        assert!(source.to_string().contains("Invalid input"));

        assert_eq!(
            decode("v", "expected a node").to_string(),
            "could not read column `v` of the result: expected a node"
        );
    }

    #[test]
    fn query_errors_convert_and_keep_their_message() {
        let qe = Query::parse("MATCH (n RETURN n").unwrap_err();
        let msg = qe.to_string();
        let e: Error = qe.into();
        assert_eq!(e.to_string(), msg);
        assert!(!e.is_retryable());
        assert!(e.cypher().is_none());
    }
}