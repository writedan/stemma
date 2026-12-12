/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Tokens with byte spans. `///` comments are kept, as they become
//! descriptions; `//` comments are dropped.

use crate::{SchemeError, Span};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tok {
    /// An identifier, with any `r#` prefix removed.
    Ident(String),
    Str(String),
    Num(String),
    Doc(String),
    Punct(char),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub tok: Tok,
    pub span: Span,
}

const PUNCT: &str = "[](){},:=.;^<>~*!|-+#?";

pub fn tokenize(src: &str) -> (Vec<Token>, Vec<SchemeError>) {
    let bytes = src.as_bytes();
    let mut tokens = Vec::new();
    let mut errors = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = src[i..].chars().next().unwrap();
        if c.is_whitespace() {
            i += c.len_utf8();
            continue;
        }
        if src[i..].starts_with("///") && !src[i..].starts_with("////") {
            let end = src[i..].find('\n').map_or(src.len(), |n| i + n);
            let text = src[i + 3..end].trim().to_string();
            tokens.push(Token { tok: Tok::Doc(text), span: Span::new(i, end) });
            i = end;
            continue;
        }
        if src[i..].starts_with("//") {
            i = src[i..].find('\n').map_or(src.len(), |n| i + n);
            continue;
        }
        if c == '"' {
            let start = i;
            let mut out = String::new();
            i += 1;
            let mut closed = false;
            while i < bytes.len() {
                let ch = src[i..].chars().next().unwrap();
                if ch == '\\' {
                    let next = src[i + 1..].chars().next();
                    match next {
                        Some('n') => out.push('\n'),
                        Some('t') => out.push('\t'),
                        Some(other) => out.push(other),
                        None => break,
                    }
                    i += 1 + next.map_or(0, char::len_utf8);
                    continue;
                }
                if ch == '"' {
                    i += 1;
                    closed = true;
                    break;
                }
                out.push(ch);
                i += ch.len_utf8();
            }
            if !closed {
                errors.push(SchemeError::at("this text is missing its closing `\"`", Span::new(start, i)));
            }
            tokens.push(Token { tok: Tok::Str(out), span: Span::new(start, i) });
            continue;
        }
        if c == 'r' && src[i..].starts_with("r#") && src[i + 2..].chars().next().is_some_and(is_ident_start) {
            let start = i;
            i += 2;
            let name_start = i;
            while i < bytes.len() && src[i..].chars().next().is_some_and(is_ident_continue) {
                i += src[i..].chars().next().unwrap().len_utf8();
            }
            tokens.push(Token { tok: Tok::Ident(src[name_start..i].to_string()), span: Span::new(start, i) });
            continue;
        }
        if is_ident_start(c) {
            let start = i;
            while i < bytes.len() && src[i..].chars().next().is_some_and(is_ident_continue) {
                i += src[i..].chars().next().unwrap().len_utf8();
            }
            tokens.push(Token { tok: Tok::Ident(src[start..i].to_string()), span: Span::new(start, i) });
            continue;
        }
        if c.is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            tokens.push(Token { tok: Tok::Num(src[start..i].to_string()), span: Span::new(start, i) });
            continue;
        }
        if PUNCT.contains(c) {
            tokens.push(Token { tok: Tok::Punct(c), span: Span::new(i, i + 1) });
            i += 1;
            continue;
        }
        errors.push(SchemeError::at(format!("unexpected character `{c}`"), Span::new(i, i + c.len_utf8())));
        i += c.len_utf8();
    }
    (tokens, errors)
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_ident_continue(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}