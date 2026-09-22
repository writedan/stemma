//! Text -> AST (`crate::ast`).
//!
//! * `lexer`   — tokens with spans; owns `LexError`.
//! * `grammar` — recursive descent; owns `parse()`
//!
//! `ParseError` is the only error type callers of `parse` see: lexing
//! failures are wrapped into it via `From<LexError>`. Semantic validation
//! (scopes, variable kinds, dialect rules) is a separate `resolve` pass with
//! its own error type; this module only checks syntax.

pub mod grammar;
pub mod lexer;

pub use grammar::parse;

use crate::ast::Span;
use lexer::{LexError, LexErrorKind};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ParseErrorKind {
    #[error(transparent)]
    Lex(LexErrorKind),
    #[error("expected {expected}, found {found}")]
    Expected { expected: String, found: String },
    /// A recognizable Cypher feature outside the supported dialect, e.g.
    /// `"path variables"` or `"multiple labels on a node"`.
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("`{0}` is a reserved word and cannot be used as a name")]
    ReservedWord(String),
    #[error("unknown function `{0}`")]
    UnknownFunction(String),
    #[error("invalid range `*{min}..{max}`: the minimum exceeds the maximum")]
    InvalidRange { min: u32, max: u32 },
    #[error("number is too large here")]
    NumberTooLarge,
    #[error("expression is nested too deeply")]
    TooDeep,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{kind} (at bytes {}..{})", .span.start, .span.end)]
pub struct ParseError {
    pub kind: ParseErrorKind,
    pub span: Span,
    pub hint: Option<String>,
}

impl ParseError {
    pub fn new(kind: ParseErrorKind, span: Span) -> Self {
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

impl From<LexError> for ParseError {
    fn from(e: LexError) -> Self {
        ParseError {
            kind: ParseErrorKind::Lex(e.kind),
            span: e.span,
            hint: e.hint,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lex_errors_convert_and_keep_their_message() {
        let lex = lexer::tokenize("RETURN @").unwrap_err();
        let parse: ParseError = lex.clone().into();
        assert_eq!(parse.span, lex.span);
        assert_eq!(parse.kind, ParseErrorKind::Lex(LexErrorKind::UnexpectedChar('@')));
        assert_eq!(parse.to_string(), lex.to_string());
    }

    #[test]
    fn display_and_render() {
        let e = ParseError::new(
            ParseErrorKind::Expected {
                expected: "a pattern".into(),
                found: "end of input".into(),
            },
            Span::new(5, 5),
        );
        assert_eq!(
            e.to_string(),
            "expected a pattern, found end of input (at bytes 5..5)"
        );
        assert!(e.render("MATCH").contains("1:6"));
    }
}