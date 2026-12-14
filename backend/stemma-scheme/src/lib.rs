/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The schema language: `.scheme` text to a validated IR.
//!
//! This replaces the old `scheme!` generator in `stemma-data`, which turned
//! the schema straight into Cypher at compile time and panicked on any
//! mistake. Schemas are now data that plugins ship and the host installs,
//! so this crate:
//!
//! * [`parse`]s text into a [`Schema`] (the IR), reporting every mistake as
//!   a [`SchemeError`] with the byte span it concerns, rather than stopping
//!   at the first;
//! * [`validate`]s a schema against the schemas it depends on;
//! * [`check`] does both, attaching source spans to validation errors;
//! * computes a [`structural_hash`] that ignores descriptions and display
//!   labels, and [`diff`]s two schemas into structural or metadata-only
//!   changes (D41).
//!
//! The grammar is the old `scheme!` grammar plus qualified names
//! (`alias::Name`, `host::string`), `use` headers, `search` and
//! `container` declarations. See `plugins/stemma-default/schema.scheme` for a
//! full example.

pub mod ir;
mod lexer;
mod parser;
mod validate;
mod hash;

#[cfg(test)]
mod tests;

pub use hash::{diff, structural_hash, MetadataChange, SchemaDiff};
pub use ir::*;
pub use parser::to_camel_case;
pub use validate::{validate, Deps};

use std::collections::HashMap;
use std::fmt;

/// A half-open byte range into the schema text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    pub fn to(self, other: Span) -> Span {
        Span::new(self.start.min(other.start), self.end.max(other.end))
    }

    /// 1-based line and column of the start.
    pub fn line_col(&self, src: &str) -> (usize, usize) {
        let upto = &src[..self.start.min(src.len())];
        let line = upto.matches('\n').count() + 1;
        let col = upto.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
        (line, col)
    }
}

/// Which declaration (or part of one) something is about. Validation works
/// on the IR, which has no positions, so its errors carry a `Loc`; [`check`]
/// turns that into a span using the [`SourceMap`] the parser built.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Loc {
    Use(String),
    Scalar(String),
    Type(String),
    Variant(String, String),
    Entity(String),
    Field(String, String),
    Trigger(String),
    Search(String),
    SearchKey(String, String),
    Container(String),
    ContainerEntry(String, String),
    Extend(String),
}

#[derive(Debug, Clone, Default)]
pub struct SourceMap(HashMap<Loc, Span>);

impl SourceMap {
    pub fn insert(&mut self, loc: Loc, span: Span) {
        self.0.entry(loc).or_insert(span);
    }

    pub fn get(&self, loc: &Loc) -> Option<Span> {
        self.0.get(loc).copied()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SchemeError {
    pub message: String,
    pub span: Option<Span>,
    pub loc: Option<Loc>,
}

impl SchemeError {
    pub fn at(message: impl Into<String>, span: Span) -> Self {
        Self { message: message.into(), span: Some(span), loc: None }
    }

    pub fn about(message: impl Into<String>, loc: Loc) -> Self {
        Self { message: message.into(), span: None, loc: Some(loc) }
    }

    /// `line:col: message` when the span is known.
    pub fn render(&self, src: &str) -> String {
        match self.span {
            Some(s) => {
                let (l, c) = s.line_col(src);
                format!("{l}:{c}: {}", self.message)
            }
            None => self.message.clone(),
        }
    }
}

impl fmt::Display for SchemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SchemeError {}

/// Parses schema text. Checks syntax and the rules that concern a single
/// declaration; use [`check`] or [`validate`] for the rest.
pub fn parse(src: &str) -> Result<Schema, Vec<SchemeError>> {
    let (schema, _, errors) = parser::parse(src);
    if errors.is_empty() { Ok(schema) } else { Err(errors) }
}

/// Parses and validates, with every error pointing into `src`.
pub fn check(src: &str, deps: &Deps) -> Result<Schema, Vec<SchemeError>> {
    let (schema, map, mut errors) = parser::parse(src);
    if let Err(more) = validate(&schema, deps) {
        errors.extend(more.into_iter().map(|mut e| {
            if e.span.is_none() {
                e.span = e.loc.as_ref().and_then(|l| map.get(l));
            }
            e
        }));
    }
    errors.sort_by_key(|e| e.span.map(|s| s.start));
    errors.dedup();
    if errors.is_empty() { Ok(schema) } else { Err(errors) }
}