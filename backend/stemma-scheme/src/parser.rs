/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Text to IR. Checks syntax and the rules that only need one declaration
//! at a time; everything that needs the whole schema (or its dependencies)
//! is in `validate`.
//!
//! A mistake in one declaration doesn't stop the rest from being read: the
//! parser records the error and skips to the next top-level keyword, so a
//! file with several problems reports all of them at once.

use crate::ir::*;
use crate::lexer::{tokenize, Tok, Token};
use crate::{Loc, SchemeError, SourceMap, Span};

const TOP_LEVEL: &[&str] = &["use", "scalar", "type", "entity", "edge", "trigger", "search", "container"];

pub fn parse(src: &str) -> (Schema, SourceMap, Vec<SchemeError>) {
    let (tokens, mut errors) = tokenize(src);
    let mut p = Parser {
        src,
        tokens,
        pos: 0,
        schema: Schema::default(),
        map: SourceMap::default(),
        errors: Vec::new(),
    };
    p.run();
    errors.append(&mut p.errors);
    errors.sort_by_key(|e| e.span.map(|s| s.start));
    (p.schema, p.map, errors)
}

type PResult<T> = Result<T, SchemeError>;

struct Parser<'s> {
    src: &'s str,
    tokens: Vec<Token>,
    pos: usize,
    schema: Schema,
    map: SourceMap,
    errors: Vec<SchemeError>,
}

/// `snake_case` (and `r#`-stripped) to the camelCase wire form. A name
/// with no underscore is taken as already being in wire form.
pub fn to_camel_case(s: &str) -> String {
    let base = s.strip_prefix("r#").unwrap_or(s);
    if !base.contains('_') {
        return base.to_string();
    }
    let mut out = String::with_capacity(base.len());
    for (i, part) in base.split('_').enumerate() {
        if part.is_empty() {
            continue;
        }
        if i == 0 {
            out.push_str(&part.to_lowercase());
        } else {
            let mut chars = part.chars();
            if let Some(first) = chars.next() {
                out.extend(first.to_uppercase());
                out.push_str(chars.as_str());
            }
        }
    }
    out
}

impl<'s> Parser<'s> {
    // ---- token helpers ---------------------------------------------------

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn peek_at(&self, n: usize) -> Option<&Token> {
        self.tokens.get(self.pos + n)
    }

    fn here(&self) -> Span {
        match self.peek() {
            Some(t) => t.span,
            None => Span::new(self.src.len(), self.src.len()),
        }
    }

    fn prev_end(&self) -> usize {
        self.pos.checked_sub(1).and_then(|i| self.tokens.get(i)).map_or(0, |t| t.span.end)
    }

    fn at_punct(&self, c: char) -> bool {
        matches!(self.peek(), Some(Token { tok: Tok::Punct(p), .. }) if *p == c)
    }

    fn at_word(&self, w: &str) -> bool {
        matches!(self.peek(), Some(Token { tok: Tok::Ident(i), .. }) if i == w)
    }

    fn eat_punct(&mut self, c: char) -> bool {
        if self.at_punct(c) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn eat_word(&mut self, w: &str) -> bool {
        if self.at_word(w) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn found(&self) -> String {
        match self.peek() {
            None => "the end of the file".to_string(),
            Some(t) => match &t.tok {
                Tok::Ident(i) => format!("`{i}`"),
                Tok::Str(s) => format!("\"{s}\""),
                Tok::Num(n) => format!("`{n}`"),
                Tok::Doc(_) => "a `///` comment".to_string(),
                Tok::Punct(c) => format!("`{c}`"),
            },
        }
    }

    fn error(&self, message: impl Into<String>) -> SchemeError {
        SchemeError::at(message, self.here())
    }

    fn expect_punct(&mut self, c: char, what: &str) -> PResult<Span> {
        if self.at_punct(c) {
            let s = self.here();
            self.pos += 1;
            Ok(s)
        } else {
            Err(self.error(format!("{what}, but found {}", self.found())))
        }
    }

    fn ident(&mut self, what: &str) -> PResult<(String, Span)> {
        match self.peek().cloned() {
            Some(Token { tok: Tok::Ident(i), span }) => {
                self.pos += 1;
                Ok((i, span))
            }
            _ => Err(self.error(format!("expected {what}, but found {}", self.found()))),
        }
    }

    fn string(&mut self, what: &str) -> PResult<String> {
        match self.peek().cloned() {
            Some(Token { tok: Tok::Str(s), .. }) => {
                self.pos += 1;
                Ok(s)
            }
            _ => Err(self.error(format!("expected {what}, but found {}", self.found()))),
        }
    }

    fn docs(&mut self) -> Option<String> {
        let mut lines = Vec::new();
        while let Some(Token { tok: Tok::Doc(d), .. }) = self.peek().cloned() {
            lines.push(d);
            self.pos += 1;
        }
        if lines.is_empty() { None } else { Some(lines.join("\n")) }
    }

    /// `Name` or `ns::Name`.
    fn qualified(&mut self, what: &str) -> PResult<(QualifiedName, Span)> {
        let (first, span) = self.ident(what)?;
        if self.at_punct(':') && matches!(self.peek_at(1), Some(Token { tok: Tok::Punct(':'), .. })) {
            let colon = self.here();
            if colon.start != span.end {
                return Err(SchemeError::at("write `::` straight after the namespace, with no space", colon));
            }
            self.pos += 2;
            let (name, end) = self.ident("a name after `::`")?;
            return Ok((QualifiedName::qualified(first, name), span.to(end)));
        }
        Ok((QualifiedName::local(first), span))
    }

    /// Skips to the next top-level keyword outside any brackets.
    fn recover(&mut self) {
        let mut depth = 0i32;
        while let Some(t) = self.peek() {
            match &t.tok {
                Tok::Punct('{' | '[' | '(') => depth += 1,
                Tok::Punct('}' | ']' | ')') => depth -= 1,
                Tok::Ident(w) if depth <= 0 && TOP_LEVEL.contains(&w.as_str()) => {
                    if depth < 0 {
                        depth = 0;
                    }
                    let prev_is_colon = self.pos > 0
                        && matches!(self.tokens[self.pos - 1].tok, Tok::Punct(':'));
                    if !prev_is_colon {
                        return;
                    }
                }
                _ => {}
            }
            self.pos += 1;
        }
    }

    /// `(key = value, flag, ...)`, already at `(`.
    fn meta(&mut self) -> PResult<Vec<(String, String, Span)>> {
        self.expect_punct('(', "expected `(`")?;
        let mut out = Vec::new();
        loop {
            if self.eat_punct(')') {
                return Ok(out);
            }
            let (key, span) = self.ident("a setting name such as `display`")?;
            let value = if self.eat_punct('=') {
                match self.peek().cloned() {
                    Some(Token { tok: Tok::Str(s), .. }) => {
                        self.pos += 1;
                        s
                    }
                    Some(Token { tok: Tok::Ident(_), .. }) => self.qualified("a value")?.0.to_string(),
                    _ => return Err(self.error(format!("expected a value for `{key}`, but found {}", self.found()))),
                }
            } else {
                "true".to_string()
            };
            out.push((key, value, span));
            if !self.eat_punct(',') {
                self.expect_punct(')', "expected `,` or `)` in the settings")?;
                return Ok(out);
            }
        }
    }

    // ---- top level -------------------------------------------------------

    fn run(&mut self) {
        while self.peek().is_some() {
            if self.eat_punct(';') || self.eat_punct(',') {
                continue;
            }
            let doc = self.docs();
            if self.peek().is_none() {
                break;
            }
            let start = self.pos;
            if let Err(e) = self.declaration(doc) {
                self.errors.push(e);
                if self.pos == start {
                    self.pos += 1;
                }
                self.recover();
            }
        }
    }

    fn declaration(&mut self, doc: Option<String>) -> PResult<()> {
        let (kw, kw_span) = match self.peek().cloned() {
            Some(Token { tok: Tok::Ident(w), span }) => (w, span),
            _ => {
                return Err(self.error(format!(
                    "expected `use`, `scalar`, `entity`, `edge`, `type`, `trigger`, `search`, `container` or `extend`, but found {}",
                    self.found()
                )))
            }
        };
        match kw.as_str() {
            "use" => self.use_decl(),
            "scalar" => self.scalar(doc),
            "type" => self.type_decl(doc),
            "entity" | "edge" => self.entity(doc, kw == "edge"),
            "trigger" => self.trigger(),
            "search" => self.search(),
            "container" => self.container(doc),
            "extend" => self.extend(),
            other => Err(SchemeError::at(
                format!(
                    "expected `use`, `scalar`, `entity`, `edge`, `type`, `trigger`, `search`, `container` or `extend`, but found `{other}`"
                ),
                kw_span,
            )),
        }
    }

    fn use_decl(&mut self) -> PResult<()> {
        let start = self.here();
        self.pos += 1;
        let (alias, alias_span) = self.ident("an alias after `use`")?;
        if alias == HOST_NS {
            return Err(SchemeError::at("`host` is reserved for the host's own scalars", alias_span));
        }
        self.expect_punct('=', "expected `=` after the alias")?;
        let plugin = self.string("the plugin's ID in quotes")?;
        let range_start = self.prev_end();
        while self.peek().is_some() && !self.at_punct(';') {
            self.pos += 1;
        }
        let range_end = self.here().start;
        let range = self.src[range_start..range_end].trim().to_string();
        self.expect_punct(';', "expected `;` to end the `use`")?;
        let span = start.to(Span::new(range_end, range_end));
        if range.is_empty() {
            return Err(SchemeError::at(
                format!("`use {alias}` needs a version range after the plugin ID, such as ^1"),
                span,
            ));
        }
        if semver::VersionReq::parse(&range).is_err() {
            return Err(SchemeError::at(format!("`{range}` isn't a valid version range"), Span::new(range_start, range_end)));
        }
        if plugin.starts_with("local:") {
            return Err(SchemeError::at("a plugin may not depend on a `local:` plugin", span));
        }
        self.map.insert(Loc::Use(alias.clone()), span);
        self.schema.uses.push(Use { alias, plugin, range });
        Ok(())
    }

    fn scalar(&mut self, doc: Option<String>) -> PResult<()> {
        let start = self.here();
        self.pos += 1;
        let (name, _) = self.ident("the scalar's name")?;
        if !self.eat_punct('=') {
            return Err(self.error(format!("scalar `{name}` needs `= \"format\"`")));
        }
        let format = match self.peek().cloned() {
            Some(Token { tok: Tok::Str(s), .. }) => {
                self.pos += 1;
                s
            }
            _ => return Err(self.error(format!("scalar `{name}` is missing its format string"))),
        };
        let mut decl = ScalarDecl { name: name.clone(), format, display: None, description: doc };
        if self.at_punct('(') {
            for (k, v, span) in self.meta()? {
                match k.as_str() {
                    "display" => decl.display = Some(v),
                    "description" => decl.description = Some(v),
                    other => return Err(SchemeError::at(format!("scalar `{name}` has an unknown setting `{other}`"), span)),
                }
            }
        }
        self.map.insert(Loc::Scalar(name), start.to(self.here()));
        self.schema.scalars.push(decl);
        Ok(())
    }

    // ---- types -----------------------------------------------------------

    fn type_decl(&mut self, doc: Option<String>) -> PResult<()> {
        let start = self.here();
        self.pos += 1;
        let (name, _) = self.ident("the type's name")?;
        let mut decl = TypeDecl {
            name: format!("{name}Type"),
            display: None,
            description: doc,
            exhaustive: false,
            variants: Vec::new(),
        };
        if self.at_punct('(') {
            let meta = self.meta()?;
            self.apply_type_meta(&mut decl, &meta)?;
        }
        if self.at_punct('{') {
            decl.variants = self.variant_list(&decl.name)?;
        }
        self.map.insert(Loc::Type(decl.name.clone()), start.to(Span::new(self.prev_end(), self.prev_end())));
        self.schema.types.push(decl);
        Ok(())
    }

    fn apply_type_meta(&mut self, decl: &mut TypeDecl, meta: &[(String, String, Span)]) -> PResult<()> {
        for (k, v, span) in meta {
            match k.as_str() {
                "display" => decl.display = Some(v.clone()),
                "description" => decl.description = Some(v.clone()),
                "exhaustive" => decl.exhaustive = v == "true",
                other => {
                    return Err(SchemeError::at(format!("type `{}` has an unknown setting `{other}`", decl.name), *span))
                }
            }
        }
        Ok(())
    }

    /// `{ Variant, Variant = [..], Group { .. }, ... }`, at `{`.
    fn variant_list(&mut self, parent: &str) -> PResult<Vec<VariantDecl>> {
        self.expect_punct('{', "expected `{`")?;
        let mut variants: Vec<VariantDecl> = Vec::new();
        let mut defaults: Vec<(String, Span)> = Vec::new();
        loop {
            if self.eat_punct(',') {
                continue;
            }
            let doc = self.docs();
            if self.eat_punct('}') {
                break;
            }
            let (name, name_span) = self.ident("a variant name or `}`")?;
            let mut v = VariantDecl {
                name: name.clone(),
                display: None,
                description: doc,
                default: false,
                payload: VariantPayload::Unit,
                spellings: Vec::new(),
            };
            let mut meta = Vec::new();
            if self.at_punct('(') {
                meta.extend(self.meta()?);
            }
            if self.at_punct('{') {
                let mut group = TypeDecl {
                    name: format!("{name}Type"),
                    display: None,
                    description: None,
                    exhaustive: false,
                    variants: Vec::new(),
                };
                group.variants = self.variant_list(&group.name)?;
                v.payload = VariantPayload::Group { group: Box::new(group) };
            } else if self.eat_punct('=') {
                v.payload = self.variant_fields(&name)?;
                if self.at_punct('(') {
                    meta.extend(self.meta()?);
                }
            }
            for (k, val, span) in &meta {
                match k.as_str() {
                    "display" => v.display = Some(val.clone()),
                    "description" => v.description = Some(val.clone()),
                    "default" => v.default = val == "true",
                    "spellings" => v.spellings = val.split('|').map(str::trim).filter(|x| !x.is_empty()).map(str::to_string).collect(),
                    "exhaustive" => match &mut v.payload {
                        VariantPayload::Group { group } => group.exhaustive = val == "true",
                        _ => {
                            return Err(SchemeError::at(
                                format!("`exhaustive` only applies to a group of variants, not `{name}`"),
                                *span,
                            ))
                        }
                    },
                    other => {
                        return Err(SchemeError::at(format!("variant `{name}` has an unknown setting `{other}`"), *span))
                    }
                }
            }
            if let VariantPayload::Group { group } = &mut v.payload {
                group.display = v.display.clone();
                group.description = v.description.clone();
            }
            if v.default {
                defaults.push((name.clone(), name_span));
            }
            self.map.insert(Loc::Variant(parent.to_string(), name.clone()), name_span);
            variants.push(v);
            if !self.eat_punct(',') {
                self.expect_punct('}', "expected `,` or `}` after a variant")?;
                break;
            }
        }
        if defaults.len() > 1 {
            let names: Vec<&str> = defaults.iter().map(|(n, _)| n.as_str()).collect();
            return Err(SchemeError::at(
                format!(
                    "{} are all marked `default` in `{parent}`; at most one variant of a type may be the default",
                    names.join(", ")
                ),
                defaults[1].1,
            ));
        }
        Ok(variants)
    }

    /// `[field: Type [ref], ...]` or `[Type [ref], ...]`, at `[`.
    fn variant_fields(&mut self, variant: &str) -> PResult<VariantPayload> {
        let open = self.expect_punct('[', &format!("variant `{variant}` needs its fields in `[...]` after `=`"))?;
        let mut named = Vec::new();
        let mut positional = Vec::new();
        loop {
            if self.eat_punct(']') {
                break;
            }
            let is_named = matches!(self.peek_at(1), Some(Token { tok: Tok::Punct(':'), .. }))
                && !matches!(self.peek_at(2), Some(Token { tok: Tok::Punct(':'), .. }));
            if is_named {
                let (fname, _) = self.ident("a field name")?;
                self.pos += 1;
                let (target, _) = self.qualified("the field's type")?;
                let is_ref = self.eat_word("ref");
                let optional = self.eat_word("opt");
                named.push(VariantField { name: to_camel_case(&fname), target, is_ref, optional });
            } else {
                let (target, _) = self.qualified("a type").map_err(|_| {
                    self.error(format!(
                        "variant `{variant}` has a malformed field; expected `name: Type`, `name: Type ref`, `Type` or `Type ref`, each optionally followed by `opt`"
                    ))
                })?;
                let is_ref = self.eat_word("ref");
                let optional = self.eat_word("opt");
                positional.push(VariantField { name: positional.len().to_string(), target, is_ref, optional });
            }
            if !self.eat_punct(',') {
                if !self.at_punct(']') {
                    return Err(self.error(format!(
                        "variant `{variant}` has a malformed field; expected `name: Type`, `name: Type ref`, `Type` or `Type ref`"
                    )));
                }
            }
        }
        match (named.is_empty(), positional.is_empty()) {
            (false, false) => Err(SchemeError::at(
                format!(
                    "variant `{variant}` mixes named and unnamed fields; its fields must be all `name: Type` or all `Type`"
                ),
                open.to(Span::new(self.prev_end(), self.prev_end())),
            )),
            (false, true) => Ok(VariantPayload::Struct { fields: named }),
            _ => Ok(VariantPayload::Tuple { fields: positional }),
        }
    }

    // ---- entities --------------------------------------------------------

    fn entity(&mut self, doc: Option<String>, is_edge: bool) -> PResult<()> {
        let start = self.here();
        self.pos += 1;
        let (name, _) = self.ident("the entity's name")?;
        let mut decl = EntityDecl { name: name.clone(), is_edge, display: None, description: doc, fields: Vec::new() };
        if self.at_punct('(') {
            for (k, v, span) in self.meta()? {
                match k.as_str() {
                    "display" => decl.display = Some(v),
                    "description" => decl.description = Some(v),
                    other => return Err(SchemeError::at(format!("`{name}` has an unknown setting `{other}`"), span)),
                }
            }
        }
        let mut field_errors = Vec::new();
        if self.at_punct('{') {
            self.pos += 1;
            loop {
                if self.eat_punct(',') {
                    continue;
                }
                let doc = self.docs();
                if self.eat_punct('}') {
                    break;
                }
                if self.peek().is_none() {
                    return Err(self.error(format!("`{name}` is missing its closing `}}`")));
                }
                let field_start = self.pos;
                match self.field(&name, doc) {
                    Ok(f) => decl.fields.push(f),
                    Err(e) => {
                        field_errors.push(e);
                        if self.pos == field_start {
                            self.pos += 1;
                        }
                        self.skip_field();
                    }
                }
            }
        }
        let span = start.to(Span::new(self.prev_end(), self.prev_end()));
        self.map.insert(Loc::Entity(name.clone()), span);

        let mut seen = std::collections::BTreeSet::new();
        for f in &decl.fields {
            if !seen.insert(f.name.clone()) {
                field_errors.push(self.field_error(&name, &f.name, format!("`{name}` has two fields named `{}`", f.name)));
            }
        }
        if decl.fields.iter().filter(|f| f.kind).count() > 1 {
            field_errors.push(SchemeError::at(
                format!("`{name}` marks more than one field `kind`; an edge can have only one discriminant"),
                span,
            ));
        }
        if !is_edge {
            if let Some(f) = decl.fields.iter().find(|f| f.kind) {
                field_errors.push(self.field_error(
                    &name,
                    &f.name,
                    format!("field `{}` on `{name}` marks `kind`, but `kind` only makes sense on an edge's own discriminant field", f.name),
                ));
            }
        }
        if decl.fields.iter().filter(|f| f.identify).count() > 1 {
            field_errors.push(SchemeError::at(
                format!("`{name}` marks more than one field `identify`; an entity can have only one identity path"),
                span,
            ));
        }
        self.errors.extend(field_errors);
        self.schema.entities.push(decl);
        Ok(())
    }

    fn field_error(&self, entity: &str, field: &str, message: String) -> SchemeError {
        let span = self.map.get(&Loc::Field(entity.to_string(), field.to_string()));
        SchemeError { message, span, loc: Some(Loc::Field(entity.to_string(), field.to_string())) }
    }

    /// After a bad field, skip to the `,` or `}` that ends it.
    fn skip_field(&mut self) {
        let mut depth = 0i32;
        while let Some(t) = self.peek() {
            match &t.tok {
                Tok::Punct('(' | '[') => depth += 1,
                Tok::Punct(')' | ']') => depth -= 1,
                Tok::Punct(',') if depth <= 0 => return,
                Tok::Punct('}') if depth <= 0 => return,
                _ => {}
            }
            self.pos += 1;
        }
    }

    fn field(&mut self, entity: &str, doc: Option<String>) -> PResult<FieldDecl> {
        let (raw, name_span) = self.ident("a field name")?;
        let name = to_camel_case(&raw);
        if raw.starts_with('_') || name.starts_with('_') {
            return Err(SchemeError::at(
                format!("field `{raw}` starts with `_`; names starting with `_` are kept for Stemma's own use"),
                name_span,
            ));
        }
        if name.is_empty() {
            return Err(SchemeError::at(format!("`{raw}` isn't a usable field name"), name_span));
        }
        if !self.eat_punct(':') {
            return Err(SchemeError::at(format!("field `{raw}` is missing its `:`"), self.here()));
        }
        let many = self.eat_punct('[');
        if self.peek().is_none() || self.at_punct(',') || self.at_punct('}') {
            return Err(self.error(format!("field `{raw}` is missing its type")));
        }
        let (target, _) = self.qualified("the field's type")?;
        let mut f = FieldDecl {
            name: name.clone(),
            target,
            many,
            optional: false,
            via: None,
            identify: false,
            kind: false,
            auto: false,
            is_ref: false,
            within: None,
            generate: None,
            derive: None,
            display: None,
            description: doc,
        };
        if many {
            if self.eat_word("ref") {
                f.is_ref = true;
            }
            if !self.eat_punct(']') {
                return Err(self.error(format!("field `{raw}`'s list type is missing its closing `]`")));
            }
        }
        loop {
            if self.at_punct(',') || self.at_punct('}') || self.peek().is_none() {
                break;
            }
            if matches!(self.peek(), Some(Token { tok: Tok::Doc(_), .. })) {
                break;
            }
            if self.at_punct('(') {
                for (k, v, span) in self.meta()? {
                    match k.as_str() {
                        "display" => f.display = Some(v),
                        "description" => f.description = Some(v),
                        other => {
                            return Err(SchemeError::at(format!("field `{raw}` has an unknown setting `{other}`"), span))
                        }
                    }
                }
                continue;
            }
            let (word, word_span) = self.ident("a field modifier")
                .map_err(|_| self.error(format!("field `{raw}` has an unrecognised modifier {}", self.found())))?;
            match word.as_str() {
                "opt" => f.optional = true,
                "identify" => f.identify = true,
                "auto" => f.auto = true,
                "kind" => f.kind = true,
                "ref" => f.is_ref = true,
                "within" => {
                    if f.within.is_some() {
                        return Err(SchemeError::at(format!("field `{raw}` has more than one `within`"), word_span));
                    }
                    let (scope, _) = self
                        .ident("x")
                        .map_err(|_| self.error(format!("field `{raw}`'s `within` is missing its `Owner.list` path")))?;
                    if !self.eat_punct('.') {
                        return Err(self.error(format!(
                            "field `{raw}`'s `within {scope}` is malformed; expected `within Owner.list`, naming either a declared entity or a sibling field before the `.`"
                        )));
                    }
                    let (list, _) = self.ident("x").map_err(|_| {
                        self.error(format!(
                            "field `{raw}`'s `within {scope}.` is malformed; expected `within Owner.list`"
                        ))
                    })?;
                    f.within = Some(Within { scope, list: to_camel_case(&list) });
                }
                "via" => {
                    let (edge, _) = self
                        .qualified("x")
                        .map_err(|_| self.error(format!("field `{raw}`'s `via` is missing the edge it names")))?;
                    f.via = Some(edge);
                }
                "generate" => {
                    if !self.eat_punct('(') {
                        return Err(self.error(format!(
                            "field `{raw}`'s `generate` needs a generator name in brackets, as in `generate(\"uuid\")`"
                        )));
                    }
                    let generator = match self.peek().cloned() {
                        Some(Token { tok: Tok::Str(s), .. }) => {
                            self.pos += 1;
                            s
                        }
                        _ => return Err(self.error(format!("field `{raw}`'s `generate` is missing a generator name"))),
                    };
                    if !self.eat_punct(')') {
                        return Err(self.error(format!("field `{raw}`'s `generate` is missing its closing `)`")));
                    }
                    f.generate = Some(generator);
                }
                "derive" => {
                    if f.derive.is_some() {
                        return Err(SchemeError::at(format!("field `{raw}` has more than one `derive(...)`"), word_span));
                    }
                    if !self.at_punct('(') {
                        return Err(self.error(format!(
                            "field `{raw}`'s `derive` needs a path in brackets, as in `derive(target, inverse Artifact.media)`"
                        )));
                    }
                    f.derive = Some(self.derive_path(&raw)?);
                }
                "inherit" => {
                    return Err(SchemeError::at(
                        format!(
                            "field `{raw}` uses `inherit`, which is no longer part of the grammar; a field's target is resolved by name alone, and an identity chain is expressed with `identify`"
                        ),
                        word_span,
                    ))
                }
                other => {
                    return Err(SchemeError::at(format!("field `{raw}` has an unrecognised modifier `{other}`"), word_span))
                }
            }
        }
        let span = name_span.to(Span::new(self.prev_end(), self.prev_end()));
        self.map.insert(Loc::Field(entity.to_string(), name.clone()), span);

        if f.identify && f.optional {
            return Err(SchemeError::at(
                format!("field `{raw}` marks `identify` and `opt` together; an identify field is always required"),
                span,
            ));
        }
        if f.within.is_some() && !f.is_ref {
            return Err(SchemeError::at(
                format!(
                    "field `{raw}` marks `within` without `ref`; `within` only narrows what a `ref` field may resolve against, and is meaningless on an owned field"
                ),
                span,
            ));
        }
        if f.derive.is_some() {
            if !f.optional {
                return Err(SchemeError::at(
                    format!("derived field `{raw}` must be `opt`; the path it walks may find nothing"),
                    span,
                ));
            }
            if f.identify || f.auto || f.kind || f.via.is_some() || f.generate.is_some() || f.is_ref || f.within.is_some() {
                return Err(SchemeError::at(
                    format!(
                        "derived field `{raw}` may not also be marked `identify`, `auto`, `kind`, `via`, `generate`, `ref`, or `within`; a derived field is read-only and never stored"
                    ),
                    span,
                ));
            }
        }
        Ok(f)
    }

    /// `( hop, inverse Entity.field, ... )`, at `(`.
    fn derive_path(&mut self, raw: &str) -> PResult<Vec<DeriveHop>> {
        let open = self.here();
        self.pos += 1;
        let mut hops = Vec::new();
        loop {
            if self.eat_punct(')') {
                break;
            }
            if self.eat_punct(',') {
                continue;
            }
            if self.eat_word("inverse") {
                if self.at_punct(',') || self.at_punct(')') {
                    return Err(self.error(format!("field `{raw}`'s `derive` has an `inverse` with nothing after it")));
                }
                let (entity, span) = self.qualified("x")?;
                if !self.eat_punct('.') {
                    return Err(SchemeError::at(
                        format!("field `{raw}`'s inverse hop `{entity}` must be written `inverse Entity.field`"),
                        span,
                    ));
                }
                let (field, _) = self.ident("the field after `.`")?;
                hops.push(DeriveHop { inverse: true, entity: Some(entity), field: to_camel_case(&field) });
            } else {
                let (field, span) = match self.ident("x") {
                    Ok(x) => x,
                    Err(_) => {
                        return Err(self.error(format!("field `{raw}`'s derive hop {} is malformed", self.found())))
                    }
                };
                if self.at_punct('.') || self.at_punct(':') {
                    return Err(SchemeError::at(
                        format!(
                            "field `{raw}`'s forward hop `{field}` must be a bare field name; a forward hop is always a field of wherever the path has reached, and only an `inverse` hop is qualified"
                        ),
                        span,
                    ));
                }
                hops.push(DeriveHop { inverse: false, entity: None, field: to_camel_case(&field) });
            }
            if !self.eat_punct(',') {
                self.expect_punct(')', &format!("field `{raw}`'s derive path expected `,` or `)`"))?;
                break;
            }
        }
        if hops.is_empty() {
            return Err(SchemeError::at(format!("field `{raw}`'s `derive()` names no hops"), open));
        }
        Ok(hops)
    }

    // ---- triggers --------------------------------------------------------

    fn trigger(&mut self) -> PResult<()> {
        let start = self.here();
        self.pos += 1;
        let (label, _) = self.ident("the trigger's label")?;
        let decl = if self.eat_word("via") {
            let (edge, _) = self
                .qualified("x")
                .map_err(|_| self.error(format!("trigger `{label}` is missing the edge named by `via`")))?;
            TriggerDecl::Via { label: label.clone(), edge }
        } else if self.eat_word("on") {
            let (entity, _) = self
                .ident("x")
                .map_err(|_| self.error(format!("trigger `{label}` is missing the entity named by `on`")))?;
            if !self.eat_word("from") {
                return Err(self.error(format!("trigger `{label}` needs `from <field>` after its entity")));
            }
            let (from, _) = self
                .ident("x")
                .map_err(|_| self.error(format!("trigger `{label}` is missing the field named by `from`")))?;
            if !self.eat_word("to") {
                return Err(self.error(format!("trigger `{label}` needs `to <field>` after its `from` field")));
            }
            let (to, _) = self
                .ident("x")
                .map_err(|_| self.error(format!("trigger `{label}` is missing the field named by `to`")))?;
            let mut kind = None;
            if self.at_punct('(') {
                for (k, v, span) in self.meta()? {
                    match k.as_str() {
                        "kind" => {
                            kind = Some(match v.split_once("::") {
                                Some((ns, n)) => QualifiedName::qualified(ns, n),
                                None => QualifiedName::local(v),
                            })
                        }
                        other => {
                            return Err(SchemeError::at(
                                format!("trigger `{label}` has an unrecognised setting `{other}`; only `kind` is supported on an `on`-form trigger"),
                                span,
                            ))
                        }
                    }
                }
            }
            TriggerDecl::On { label: label.clone(), entity, from: to_camel_case(&from), to: to_camel_case(&to), kind }
        } else {
            return Err(self.error(format!(
                "trigger `{label}` needs either `via <edge>` or `on <entity> from <field> to <field>`, but found {}",
                self.found()
            )));
        };
        self.map.insert(Loc::Trigger(label), start.to(Span::new(self.prev_end(), self.prev_end())));
        self.schema.triggers.push(decl);
        Ok(())
    }

    // ---- search ----------------------------------------------------------

    /// `extend alias::SomeType { ... }`, at `extend`.
    fn extend(&mut self) -> PResult<()> {
        let start = self.here();
        self.pos += 1;
        let (target, _) = self.qualified("the type to extend")?;
        if !self.at_punct('{') {
            return Err(self.error(format!("expected `{{` after `extend {target}`")));
        }
        let parent = format!("extend {target}");
        let variants = self.variant_list(&parent)?;
        self.map.insert(Loc::Extend(target.to_string()), start.to(Span::new(self.prev_end(), self.prev_end())));
        self.schema.extends.push(TypeExtension { target, variants });
        Ok(())
    }

    fn search(&mut self) -> PResult<()> {
        let start = self.here();
        self.pos += 1;
        let (entity, _) = self.ident("the entity to search")?;
        self.expect_punct('{', &format!("expected `{{` after `search {entity}`"))?;
        let mut keys = Vec::new();
        loop {
            if self.eat_punct(',') {
                continue;
            }
            self.docs();
            if self.eat_punct('}') {
                break;
            }
            let (key, key_span) = self.ident("a search key name")?;
            self.expect_punct(':', &format!("expected `:` after the search key `{key}`"))?;
            let mut path = Vec::new();
            loop {
                let (field, _) = self.ident("a field name in the search path")?;
                let mut hop = PathHop { field: to_camel_case(&field), filter: None };
                if self.eat_punct('[') {
                    let (ff, _) = self.ident("the field to filter on, as in `facts[type = Birth]`")?;
                    self.expect_punct('=', "expected `=` in the filter, as in `facts[type = Birth]`")?;
                    let (variant, _) = self.ident("the variant to filter for")?;
                    self.expect_punct(']', "expected `]` to close the filter")?;
                    hop.filter = Some(PathFilter { field: to_camel_case(&ff), variant });
                }
                path.push(hop);
                if !self.eat_punct('.') {
                    break;
                }
            }
            self.map.insert(
                Loc::SearchKey(entity.clone(), key.clone()),
                key_span.to(Span::new(self.prev_end(), self.prev_end())),
            );
            keys.push(SearchKey { name: key, path });
            if !self.eat_punct(',') {
                self.expect_punct('}', "expected `,` or `}` after a search key")?;
                break;
            }
        }
        self.map.insert(Loc::Search(entity.clone()), start.to(Span::new(self.prev_end(), self.prev_end())));
        self.schema.searches.push(SearchDecl { entity, keys });
        Ok(())
    }

    // ---- containers ------------------------------------------------------

    fn container(&mut self, doc: Option<String>) -> PResult<()> {
        let start = self.here();
        self.pos += 1;
        let (name, _) = self.ident("the container's name")?;
        let mut decl = ContainerDecl {
            name: name.clone(),
            display: None,
            description: doc,
            members: Vec::new(),
            summary_from: None,
            fields: Vec::new(),
        };
        if self.at_punct('(') {
            for (k, v, span) in self.meta()? {
                match k.as_str() {
                    "display" => decl.display = Some(v),
                    "description" => decl.description = Some(v),
                    other => return Err(SchemeError::at(format!("container `{name}` has an unknown setting `{other}`"), span)),
                }
            }
        }
        self.expect_punct('{', &format!("expected `{{` after `container {name}`"))?;
        loop {
            if self.eat_punct(',') {
                continue;
            }
            let doc = self.docs();
            if self.eat_punct('}') {
                break;
            }
            let entry_start = self.here();
            if self.at_word("summary") && matches!(self.peek_at(1), Some(Token { tok: Tok::Ident(w), .. }) if w == "from") {
                self.pos += 2;
                let (member, _) = self.ident("the member whose summary labels the container")?;
                decl.summary_from = Some(member);
            } else {
                let (raw, _) = self.ident("a member or field name")?;
                let entry = to_camel_case(&raw);
                if raw.starts_with('_') {
                    return Err(SchemeError::at(
                        format!("`{raw}` starts with `_`; names starting with `_` are kept for Stemma's own use"),
                        entry_start,
                    ));
                }
                self.expect_punct(':', &format!("expected `:` after `{raw}`"))?;
                if self.eat_word("from") {
                    let (member, _) = self.ident("the member to map from")?;
                    let mut path = Vec::new();
                    while self.eat_punct('.') {
                        path.push(to_camel_case(&self.ident("a field name")?.0));
                    }
                    if path.is_empty() {
                        return Err(self.error(format!("`{raw}: from {member}` needs a field, as in `from {member}.names`")));
                    }
                    decl.fields.push(ContainerField {
                        name: entry.clone(),
                        source: ContainerFieldSource::From { member, path },
                        display: None,
                        description: doc,
                    });
                } else {
                    let many = self.eat_punct('[');
                    let (target, _) = self.qualified("a type")?;
                    if many && !self.eat_punct(']') {
                        return Err(self.error(format!("`{raw}`'s list type is missing its closing `]`")));
                    }
                    let member = self.eat_word("member");
                    let optional = self.eat_word("opt");
                    let mut display = None;
                    let mut description = doc;
                    if self.at_punct('(') {
                        for (k, v, span) in self.meta()? {
                            match k.as_str() {
                                "display" => display = Some(v),
                                "description" => description = Some(v),
                                other => return Err(SchemeError::at(format!("`{raw}` has an unknown setting `{other}`"), span)),
                            }
                        }
                    }
                    if member {
                        if many {
                            return Err(SchemeError::at(format!("member `{raw}` must be a single entity, not a list"), entry_start));
                        }
                        decl.members.push(ContainerMember { name: entry.clone(), target, optional });
                    } else {
                        decl.fields.push(ContainerField {
                            name: entry.clone(),
                            source: ContainerFieldSource::Own { target, many, optional },
                            display,
                            description,
                        });
                    }
                }
                self.map.insert(
                    Loc::ContainerEntry(name.clone(), entry),
                    entry_start.to(Span::new(self.prev_end(), self.prev_end())),
                );
            }
            if !self.eat_punct(',') {
                self.expect_punct('}', "expected `,` or `}` in the container")?;
                break;
            }
        }
        self.map.insert(Loc::Container(name), start.to(Span::new(self.prev_end(), self.prev_end())));
        self.schema.containers.push(decl);
        Ok(())
    }
}