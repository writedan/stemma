//! A parsed, validated query with its bound parameters.

use crate::ast::Statement;
use crate::parser::{parse, ParseError};
use crate::resolve::{resolve, Analysis, ResolveError};
use crate::values::PropertyValue;
use std::collections::BTreeMap;
use thiserror::Error;

// ====================================================================== //
// Errors
// ====================================================================== //

fn render_parse(e: &ParseError, src: &str) -> String {
    e.render(src)
}

fn render_resolve(e: &ResolveError, src: &str) -> String {
    e.render(src)
}

fn describe_param_mismatch(missing: &[String], unused: &[String]) -> String {
    let list = |names: &[String]| {
        names
            .iter()
            .map(|n| format!("${n}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut parts = Vec::new();
    if !missing.is_empty() {
        parts.push(format!("missing parameter(s): {}", list(missing)));
    }
    if !unused.is_empty() {
        parts.push(format!(
            "parameter(s) bound but not used by the query: {}",
            list(unused)
        ));
    }
    parts.join("; ")
}

/// Everything that can be wrong with a query before it is sent anywhere.
/// All of these are caller bugs, not database conditions.
#[derive(Debug, Clone, Error)]
pub enum QueryError {
    /// The text is not valid in the supported dialect.
    #[error("invalid query:\n{}", render_parse(.error, .src))]
    Parse { error: ParseError, src: String },
    /// The text parses but breaks a semantic rule (undefined variable, a
    /// `CREATE` node with no label, ...).
    #[error("invalid query:\n{}", render_resolve(.error, .src))]
    Resolve { error: ResolveError, src: String },
    /// The bound parameters do not match the ones the query uses. Both
    /// directions are reported together, which makes typos obvious.
    #[error("{}", describe_param_mismatch(.missing, .unused))]
    Params {
        missing: Vec<String>,
        unused: Vec<String>,
    },
    /// A map parameter is used where its value would be stored as a
    /// property. Maps are for `UNWIND $rows AS row ... row.key` only.
    #[error("parameter ${0} is a {1}, which can't be stored as a property value")]
    NotStorable(String, &'static str),
}

// ====================================================================== //
// Query
// ====================================================================== //

#[derive(Debug, Clone)]
pub struct Query {
    src: String,
    statement: Statement,
    analysis: Analysis,
    params: BTreeMap<String, PropertyValue>,
}

impl Query {
    /// Parses and validates `src`.
    pub fn parse(src: &str) -> Result<Query, QueryError> {
        let statement = parse(src).map_err(|error| QueryError::Parse {
            error,
            src: src.to_string(),
        })?;
        let analysis = resolve(src, &statement).map_err(|error| QueryError::Resolve {
            error,
            src: src.to_string(),
        })?;
        Ok(Query {
            src: src.to_string(),
            statement,
            analysis,
            params: BTreeMap::new(),
        })
    }

    /// Binds `$name`. Binding the same name again replaces the value.
    pub fn param(mut self, name: &str, value: impl Into<PropertyValue>) -> Self {
        self.params.insert(name.to_string(), value.into());
        self
    }

    /// The text this query was parsed from.
    pub fn source(&self) -> &str {
        &self.src
    }

    pub fn statement(&self) -> &Statement {
        &self.statement
    }

    pub fn analysis(&self) -> &Analysis {
        &self.analysis
    }

    pub fn parameters(&self) -> &BTreeMap<String, PropertyValue> {
        &self.params
    }

    /// `true` if no clause writes.
    pub fn is_read_only(&self) -> bool {
        !self.analysis.writes
    }

    /// Verifies that exactly the parameters the query mentions are bound.
    /// Backends call this before executing.
    pub fn check_params(&self) -> Result<(), QueryError> {
        let missing: Vec<String> = self
            .analysis
            .params
            .iter()
            .filter(|p| !self.params.contains_key(*p))
            .cloned()
            .collect();
        let unused: Vec<String> = self
            .params
            .keys()
            .filter(|k| !self.analysis.params.contains(*k))
            .cloned()
            .collect();
        if !(missing.is_empty() && unused.is_empty()) {
            return Err(QueryError::Params { missing, unused });
        }
        for name in &self.analysis.stored_params {
            if let Some(v) = self.params.get(name) {
                if v.is_parameter_only() {
                    return Err(QueryError::NotStorable(name.clone(), v.type_name()));
                }
            }
        }
        Ok(())
    }
}

/// Parses a query, panicking with a rendered message if it is invalid.
/// Accepts a literal or any runtime string expression.
///
/// ```ignore
/// let q = query!("MATCH (n) WHERE id(n) = $id RETURN n").param("id", 7);
/// let q = query!(format!("MATCH (n:{}) RETURN n", quote_ident(label)));
/// ```
///
/// When the text is built at runtime, splice names with
/// [`quote_ident`](crate::parser::lexer::quote_ident) /
/// [`quote_name`](crate::parser::lexer::quote_name); never splice values,
/// bind them with `.param`. Use [`Query::parse`] if you need the error as a
/// value.
#[macro_export]
macro_rules! query {
    ($src:expr) => {
        $crate::Query::parse(&$src).unwrap_or_else(|e| panic!("{e}"))
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_analyzes() {
        let q = Query::parse("MATCH (n:Person {name: $n}) RETURN n").unwrap();
        assert_eq!(q.source(), "MATCH (n:Person {name: $n}) RETURN n");
        assert!(q.is_read_only());
        assert!(q.analysis().params.contains("n"));
        assert_eq!(q.statement().clauses.len(), 2);
    }

    #[test]
    fn invalid_queries_render_their_location() {
        let e = Query::parse("MATCH (n RETURN n").unwrap_err();
        assert!(matches!(e, QueryError::Parse { .. }));
        let msg = e.to_string();
        assert!(msg.starts_with("invalid query:"), "{msg}");
        assert!(msg.contains("1:"), "{msg}");

        let e = Query::parse("MATCH (n) RETURN m").unwrap_err();
        assert!(matches!(e, QueryError::Resolve { .. }));
        assert!(e.to_string().contains("variable `m` is not defined"));
    }

    #[test]
    fn write_queries_are_not_read_only() {
        assert!(!Query::parse("MATCH (n) SET n.x = 1").unwrap().is_read_only());
    }

    #[test]
    fn parameter_preflight() {
        let q = Query::parse("MATCH (a),(b) WHERE id(a) = $from AND id(b) = $to RETURN a").unwrap();
        assert!(q.check_params().is_err());

        // Missing.
        let e = q.clone().param("from", 1).check_params().unwrap_err();
        match &e {
            QueryError::Params { missing, unused } => {
                assert_eq!(missing, &["to"]);
                assert!(unused.is_empty());
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(e.to_string(), "missing parameter(s): $to");

        // A typo shows up as one missing and one unused.
        let e = q
            .clone()
            .param("form", 1)
            .param("to", 2)
            .check_params()
            .unwrap_err();
        assert_eq!(
            e.to_string(),
            "missing parameter(s): $from; parameter(s) bound but not used by the query: $form"
        );

        // Exactly right.
        q.param("from", 1).param("to", 2).check_params().unwrap();
    }

    #[test]
    fn param_accepts_anything_convertible_and_rebinding_replaces() {
        let q = Query::parse("MATCH (n) WHERE id(n) = $id RETURN n")
            .unwrap()
            .param("id", 1)
            .param("id", PropertyValue::Integer(2));
        assert_eq!(q.parameters()["id"], PropertyValue::Integer(2));
        q.check_params().unwrap();
    }

    #[test]
    fn map_parameters_unwind_and_are_never_stored() {
        use std::collections::BTreeMap;
        let mut row = BTreeMap::new();
        row.insert("name".to_string(), PropertyValue::from("Person"));
        let rows = PropertyValue::MapArray(vec![row.clone()]);

        let q = Query::parse(
            "UNWIND $rows AS row MERGE (n:SchemeEntity {name: row.name, plugin: $plugin}) SET n.display = row.display",
        )
        .unwrap()
        .param("rows", rows.clone())
        .param("plugin", "p");
        q.check_params().unwrap();

        let e = Query::parse("MATCH (n) SET n.x = $m")
            .unwrap()
            .param("m", PropertyValue::Map(row.clone()))
            .check_params()
            .unwrap_err();
        assert!(matches!(e, QueryError::NotStorable(..)), "{e}");

        let e = Query::parse("CREATE (n:L {x: $m})")
            .unwrap()
            .param("m", rows)
            .check_params()
            .unwrap_err();
        assert!(matches!(e, QueryError::NotStorable(..)), "{e}");

        Query::parse("MATCH (n:L {x: $m}) RETURN n")
            .unwrap()
            .param("m", PropertyValue::Map(row))
            .check_params()
            .unwrap();
    }

    #[test]
    fn null_parameters_count_as_bound() {
        Query::parse("MATCH (n) SET n.x = $v")
            .unwrap()
            .param("v", PropertyValue::Null)
            .check_params()
            .unwrap();
    }

    #[test]
    fn macro_accepts_literals_and_runtime_strings() {
        let a = query!("RETURN 1");
        assert_eq!(a.source(), "RETURN 1");
        let label = String::from("Person");
        let b = query!(format!("MATCH (n:{label}) RETURN n"));
        assert_eq!(b.source(), "MATCH (n:Person) RETURN n");
    }

    #[test]
    #[should_panic(expected = "invalid query")]
    fn macro_panics_with_a_rendered_message() {
        let _ = query!("MATCH (n");
    }
}