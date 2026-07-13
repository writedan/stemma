/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

use serde::{Serialize, Deserialize};

/// A ref field that may or may not have been fetched from the database.
///
/// Whether a ref field is fetched is controlled by the specification passed
/// to the database layer at load time. Scalar fields are always loaded and
/// are never wrapped in `Resolvable`.
///
/// # Variants
///
/// - `NotRequested` — the field was not included in the specification; no
///   fetch was attempted.
/// - `Resolved(T)` — the field was included in the specification and was
///   successfully fetched. The inner type encodes nullability and
///   multiplicity:
///
/// | DSL          | `T` in `Resolved(T)`       |
/// |--------------|----------------------------|
/// | `U ref`      | `Box<U>`                   |
/// | `U ref opt`  | `Option<Box<U>>`           |
/// | `[U] ref`    | `Vec1<Box<U>>`             |
/// | `[U] ref opt`| `Vec<Box<U>>`              |
///
/// Graph consistency is a database-layer invariant. There is no `Missing`
/// variant: if a non-optional ref field resolves, it always produces a
/// value; if an optional one resolves to nothing, that is `Resolved(None)`
/// or `Resolved(vec![])` respectively.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(tag = "state", content = "value", rename_all = "camelCase")]
pub enum Resolvable<T> {
    NotRequested,
    Resolved(T),
}

/// A resource which can be uniquely identified by one or more URIs.
pub trait Identifiable {
    fn identifiers(&self) -> &[crate::Identifier];

    fn primary(&self) -> Option<&crate::Identifier> {
        self.identifiers().first()
    }
}

/// Field descriptor for a typed field on a variant.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldDescriptor {
    pub name: String,
    pub field_type: String,
}

/// Hierarchical type description metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeDescriptor {
    pub name: String,
    pub display: String,
    pub description: String,
    pub exhaustive: bool,
    pub fields: Vec<FieldDescriptor>,
    pub children: Vec<TypeDescriptor>,
}

/// Accessor for [`TypeDescriptor`] given a type or instance of a type.
pub trait HasDescriptor {
    fn descriptor() -> TypeDescriptor;

    fn get_descriptor(&self) -> TypeDescriptor {
        Self::descriptor()
    }
}

/// A `scheme!` block is a sequence of `type` and `entity` declarations:
///
/// ```ignore
/// scheme!(
///     type EventRole {
///         Principal, Participant, Official, Witness
///     }
///
///     /// A person, organisation, or software acting on genealogical data.
///     entity Agent {
///         identifiers: [Identifier] ref,
///         name: String opt,
///     }
/// );
/// ```
///
/// Both kinds of declaration accept:
/// - an optional leading doc comment (`///`), which becomes the item's
///   `description` — this is the preferred way to document a declaration;
/// - an optional `(key = "value", flag, ...)` meta block after the name,
///   for anything besides `description` (currently: `display` and the
///   bare `exhaustive` flag on `type` declarations). If a meta block *also*
///   specifies `description`, it wins over a doc comment on the same item.
///
/// # `type` declarations
///
/// Generates a `{Name}Type` enum plus a `HasDescriptor` impl describing it
/// (see [`TypeDescriptor`]). A `type` block is a comma-separated list of
/// variants, each one of:
///
/// - `Name` — a bare variant.
/// - `Name = [field: RustType, ...]` — a variant carrying real, arbitrary
///   Rust-typed fields (tuples, generics, anything valid there).
/// - `Name { ... }` — a *group* variant, itself a nested `{Name}Type` enum
///   (recursively, to any depth), wrapped as `Name({Name}Type)`.
///
/// Any variant may have its own leading doc comment and/or `(meta)` block,
/// same as top-level declarations. Unless the type (or a variant group) is
/// marked `(exhaustive)`, an `Other { name: String, value: Option<String> }`
/// catch-all variant is added automatically, for values the vocabulary
/// doesn't yet have a named variant for.
///
/// # `entity` declarations
///
/// Generates a plain struct plus, where relevant, an `Identifiable` impl
/// and an `ESpec` loader-configuration type. An `entity` block is a
/// comma-separated list of `name: Type [modifiers]` fields:
///
/// | DSL                            | Rust type                       |
/// |---------------------------------|---------------------------------|
/// | `field: Type`                   | `Type`                          |
/// | `field: Type opt`               | `Option<Type>`                  |
/// | `field: Type ref`               | `Resolvable<Box<Type>>`         |
/// | `field: Type ref opt`           | `Resolvable<Option<Box<Type>>>` |
/// | `field: [Type]`                 | `Vec1<Type>`                    |
/// | `field: [Type] opt`             | `Vec<Type>`                     |
/// | `field: [Type] ref`             | `Resolvable<Vec1<Box<Type>>>`   |
/// | `field: [Type] ref opt`         | `Resolvable<Vec<Box<Type>>>`    |
/// | `field: Type ref flat`          | as `Type ref`, but see below    |
/// | `field: [T] ref opt via Edge`   | `Resolvable<Vec<Box<Edge>>>`    |
/// | `identifiers: [T] ref`          | `Vec1<T>` (special-cased)       |
///
/// The field named `identifiers` is special-cased: it always expands to
/// `Vec1<T>` (non-empty, always present, never `Resolvable`-wrapped),
/// because the `Identifiable` trait requires `fn identifiers(&self) ->
/// &[Identifier]`, and is always excluded from `ESpec`.
///
/// The `flat` modifier marks a `ref` field as always loaded: it becomes a
/// *required* argument to `ESpec::new(...)` rather than an optional
/// `with_*` builder method, and if the field's target type is itself
/// `Identifiable`, the enclosing entity delegates its own `Identifiable`
/// impl to it (this is how e.g. `Fact` becomes identifiable through its
/// `conclusion: Conclusion ref flat` field without declaring its own
/// `identifiers`).
///
/// The `via EdgeName` modifier redirects a `ref` field through an edge
/// entity instead of pointing straight at the field's declared type —
/// `EdgeName` is itself an ordinary entity, usually with a `target: T ref
/// flat` field plus whatever metadata the edge carries (a role, a date,
/// and so on). Reach for `via` when a field needs to carry information
/// about *that particular reference* with no standing of its own in the
/// vocabulary; reach for a plain entity, referenced with a plain (non-via)
/// `ref` field from both sides, when what you're modeling has its own
/// identity — something you'd cite sources for or reference independently
/// (see `Relationship` in the domain model for a worked example of the
/// latter).
#[macro_export]
#[doc(hidden)]
macro_rules! scheme {
    ($($body:tt)*) => {
        scheme_generator!([$($body)*]);
    };
}

/// Convenience wrapper for a single standalone `entity` declaration outside
/// a `scheme!` block. Prefer folding entities into one `scheme!` call
/// wherever possible — see `scheme!`'s docs — since each use of this macro
/// still costs its own full `crabtime` invocation.
#[macro_export]
#[doc(hidden)]
macro_rules! entity {
    ($name:ident $(($($meta:tt)*))? { $($body:tt)* }) => {
        scheme!( entity $name $(($($meta)*))? { $($body)* } );
    };
}

/// Convenience wrapper for a single standalone `type` declaration outside a
/// `scheme!` block. Prefer folding types into one `scheme!` call wherever
/// possible — see `scheme!`'s docs — since each use of this macro still
/// costs its own full `crabtime` invocation.
#[macro_export]
#[doc(hidden)]
macro_rules! types {
    ($name:ident $(($($meta:tt)*))? { $($body:tt)* }) => {
        scheme!( type $name $(($($meta)*))? { $($body)* } );
    };
}

#[macro_export]
#[doc(hidden)]
#[crabtime::function]
fn scheme_generator(pattern!([$($body:tt)*]): _) -> String {
    /// Tokenize the entire schema body into a flat stream of tokens.
    /// `< > [ ] ( ) { } , : = #` are always their own token regardless of
    /// surrounding whitespace, string literals (`"..."`, with `\"`/`\\`
    /// escapes) are captured whole as a single token, and everything else
    /// is split on whitespace. Because every piece of punctuation is
    /// isolated up front, nothing downstream has to reason about how
    /// `stringify!` chose to space things.
    fn tokenize(input: &str) -> Vec<String> {
        let chars: Vec<char> = input.chars().collect();
        let n = chars.len();
        let mut tokens: Vec<String> = Vec::new();
        let mut current = String::new();
        let mut i = 0;

        macro_rules! flush {
            () => {
                let t = current.trim().to_string();
                if !t.is_empty() { tokens.push(t); }
                current.clear();
            };
        }

        while i < n {
            let ch = chars[i];

            // Raw string literal: `r`, `r#"..."#`, `r##"..."##`, etc. --
            // `stringify!` sometimes renders a doc-comment's text (or any
            // string literal) this way rather than as a plain escaped
            // string, e.g. when the text contains characters that would
            // otherwise need awkward escaping. Only fires at a token
            // boundary (`current` empty) so it can't misfire mid-identifier
            // (e.g. `region`), and only when `#`* is followed by `"` rather
            // than a letter, so it doesn't shadow raw identifiers like
            // `r#type` (handled below by the r/#/ident merge pass). When it
            // matches, the raw string is normalized into an ordinary
            // escaped `"..."` token so nothing downstream needs to know
            // raw strings exist.
            if ch == 'r' && current.is_empty() {
                let mut j = i + 1;
                let mut hashes = 0usize;
                while j < n && chars[j] == '#' { hashes += 1; j += 1; }
                if j < n && chars[j] == '"' {
                    let content_start = j + 1;
                    let mut k = content_start;
                    loop {
                        if k >= n { break; }
                        if chars[k] == '"' {
                            let closed = (0..hashes).all(|h| chars.get(k + 1 + h) == Some(&'#'));
                            if closed { break; }
                        }
                        k += 1;
                    }
                    let inner: String = chars[content_start..k].iter().collect();
                    let escaped = inner.replace('\\', "\\\\").replace('"', "\\\"");
                    tokens.push(format!("\"{escaped}\""));
                    i = (k + 1 + hashes).min(n);
                    continue;
                }
            }

            match ch {
                '"' => {
                    flush!();
                    let start = i;
                    i += 1;
                    while i < n {
                        if chars[i] == '\\' && i + 1 < n {
                            i += 2;
                            continue;
                        }
                        if chars[i] == '"' { i += 1; break; }
                        i += 1;
                    }
                    tokens.push(chars[start..i].iter().collect());
                    continue;
                }
                '<' | '>' | '[' | ']' | '(' | ')' | '{' | '}' | ',' | ':' | '=' | '#' => {
                    flush!();
                    tokens.push(ch.to_string());
                }
                c if c.is_whitespace() => { flush!(); }
                _ => { current.push(ch); }
            }
            i += 1;
        }
        flush!();

        // stringify! renders the raw identifier `r#type` as three separate
        // tokens `r`, `#`, `type` — merge them back into one `r#type` token.
        let mut merged: Vec<String> = Vec::with_capacity(tokens.len());
        let mut i = 0;
        while i < tokens.len() {
            if tokens[i] == "r"
                && i + 2 < tokens.len()
                && tokens[i + 1] == "#"
                && tokens[i + 2].chars().next().map(|c| c.is_alphabetic()).unwrap_or(false)
            {
                merged.push(format!("r#{}", tokens[i + 2]));
                i += 3;
            } else {
                merged.push(tokens[i].clone());
                i += 1;
            }
        }
        merged
    }

    /// Strip the surrounding quotes from a string-literal token and undo
    /// its `\"`/`\\` escapes.
    fn unquote(tok: &str) -> String {
        let s = tok.trim();
        if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
            s[1..s.len() - 1].replace("\\\"", "\"").replace("\\\\", "\\")
        } else {
            s.to_string()
        }
    }

    /// Escape a string for safe embedding inside a generated Rust string
    /// literal (used for descriptions, which may contain quotes, backslashes,
    /// or — for multi-line doc comments — literal newlines).
    fn escape_str(s: &str) -> String {
        s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")
    }

    /// If `tokens[*i]` begins one or more `#[doc = "..."]` attributes
    /// (the form `stringify!` renders `///` doc comments as), consume all
    /// of them and return their text joined with `\n`; otherwise leave `*i`
    /// untouched and return `None`.
    fn consume_doc_comments(tokens: &[String], i: &mut usize) -> Option<String> {
        let mut lines: Vec<String> = Vec::new();
        while *i + 4 < tokens.len()
            && tokens[*i] == "#"
            && tokens[*i + 1] == "["
            && tokens[*i + 2] == "doc"
            && tokens[*i + 3] == "="
        {
            lines.push(unquote(&tokens[*i + 4]).trim().to_string());
            let mut j = *i + 5;
            if j < tokens.len() && tokens[j] == "]" { j += 1; }
            *i = j;
        }
        if lines.is_empty() { None } else { Some(lines.join("\n")) }
    }

    /// Assuming `tokens[*i] == open`, consume through the matching `close`
    /// (tracking nesting depth) and return the inner tokens, leaving `*i`
    /// just past `close`.
    fn collect_balanced(tokens: &[String], i: &mut usize, open: &str, close: &str) -> Vec<String> {
        *i += 1; // consume `open`
        let start = *i;
        let mut depth = 1usize;
        while *i < tokens.len() && depth > 0 {
            if tokens[*i] == open { depth += 1; }
            else if tokens[*i] == close {
                depth -= 1;
                if depth == 0 { break; }
            }
            *i += 1;
        }
        let inner = tokens[start..*i].to_vec();
        if *i < tokens.len() { *i += 1; } // consume `close`
        inner
    }

    /// Parse a `key = "value", flag, ...` meta token list into pairs.
    /// A bare `flag` (no `=`) becomes `(flag, "true")`.
    fn parse_meta_tokens(tokens: &[String]) -> Vec<(String, String)> {
        let mut result = Vec::new();
        let mut i = 0;
        while i < tokens.len() {
            if tokens[i] == "," { i += 1; continue; }
            let key = tokens[i].clone();
            i += 1;
            if i < tokens.len() && tokens[i] == "=" {
                i += 1;
                let val = tokens.get(i).map(|t| unquote(t)).unwrap_or_default();
                i += 1;
                result.push((key, val));
            } else {
                result.push((key, "true".to_string()));
            }
            while i < tokens.len() && tokens[i] != "," { i += 1; }
        }
        result
    }

    fn meta_map(meta: &[(String, String)]) -> std::collections::HashMap<&str, &str> {
        meta.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
    }

    /// Merge doc-comment-derived description with an explicit `(meta)`
    /// block, giving the explicit meta priority if both set the same key.
    fn merge_description(doc: Option<String>, explicit: Vec<(String, String)>) -> Vec<(String, String)> {
        let mut meta: Vec<(String, String)> = Vec::new();
        if let Some(d) = doc {
            meta.push(("description".to_string(), d));
        }
        for (k, v) in explicit {
            if let Some(existing) = meta.iter_mut().find(|(ek, _)| ek == &k) {
                existing.1 = v;
            } else {
                meta.push((k, v));
            }
        }
        meta
    }

    // ════════════════════════════════════════════════════════════════════
    //  Top-level declaration splitter: `entity Name (meta)? { body }` and
    //  `type Name (meta)? { body }`, any number, back to back, each
    //  optionally preceded by a doc comment.
    // ════════════════════════════════════════════════════════════════════

    struct Decl {
        kind: String,
        name: String,
        meta: Vec<(String, String)>,
        body: Vec<String>,
    }

    fn parse_declarations(tokens: &[String]) -> Vec<Decl> {
        let mut decls = Vec::new();
        let mut i = 0;
        while i < tokens.len() {
            // Tolerate stray separators between declarations.
            if tokens[i] == "," || tokens[i] == ";" { i += 1; continue; }

            let doc = consume_doc_comments(tokens, &mut i);
            if i >= tokens.len() { break; }

            let kind = tokens[i].clone();
            if kind != "entity" && kind != "type" {
                panic!(
                    "scheme!: expected `entity` or `type` at the top level, found `{kind}` \
                     near token {i} (context: {:?})",
                    &tokens[i.saturating_sub(3)..(i + 3).min(tokens.len())]
                );
            }
            i += 1;

            let name = tokens.get(i).cloned().unwrap_or_default();
            i += 1;

            let mut explicit_meta = Vec::new();
            if i < tokens.len() && tokens[i] == "(" {
                let meta_tokens = collect_balanced(tokens, &mut i, "(", ")");
                explicit_meta = parse_meta_tokens(&meta_tokens);
            }
            let meta = merge_description(doc, explicit_meta);

            let body = if i < tokens.len() && tokens[i] == "{" {
                collect_balanced(tokens, &mut i, "{", "}")
            } else {
                Vec::new()
            };

            decls.push(Decl { kind, name, meta, body });
        }
        decls
    }

    // ════════════════════════════════════════════════════════════════════
    //  `entity` codegen: struct + Identifiable impl + ESpec
    // ════════════════════════════════════════════════════════════════════

    #[derive(Debug)]
    struct Field {
        name: String,
        core: String,
        is_vec: bool,
        is_ref: bool,
        is_opt: bool,
        is_flat: bool,
        via: Option<String>,
    }

    impl Field {
        fn resolved_type(&self) -> &str {
            self.via.as_deref().unwrap_or(&self.core)
        }

        fn rust_type(&self) -> String {
            if self.name == "identifiers" {
                // Always loaded; Identifiable trait requires &[Identifier].
                return format!("Vec1<{}>", self.core);
            }
            let t = self.resolved_type();
            if self.is_ref {
                match (self.is_vec, self.is_opt) {
                    (false, false) => format!("Resolvable<Box<{t}>>"),
                    (false, true)  => format!("Resolvable<Option<Box<{t}>>>"),
                    (true,  false) => format!("Resolvable<Vec1<Box<{t}>>>"),
                    (true,  true)  => format!("Resolvable<Vec<Box<{t}>>>"),
                }
            } else if self.is_vec {
                if self.is_opt { format!("Vec<{t}>") } else { format!("Vec1<{t}>") }
            } else if self.is_opt {
                format!("Option<{t}>")
            } else {
                t.to_string()
            }
        }
    }

    /// Parse an already-tokenized entity body: a comma-separated list of
    /// `name: [Type] modifiers` / `name: Type modifiers` fields, where
    /// `modifiers` is any of `ref`, `opt`, `flat`, `via EdgeName`.
    fn parse_entity_fields(tokens: &[String]) -> Vec<Field> {
        let mut fields = Vec::new();
        let mut i = 0;

        while i < tokens.len() {
            if tokens[i] == "," { i += 1; continue; }

            // Field-level doc comments aren't surfaced anywhere yet (entity
            // fields don't carry their own descriptions in the generated
            // code), but they're still consumed explicitly here so a
            // documented field doesn't depend on the parser accidentally
            // recovering token-by-token.
            let _ = consume_doc_comments(tokens, &mut i);
            if i >= tokens.len() { break; }
            if tokens[i] == "," { i += 1; continue; }

            let field_name = tokens[i].clone();
            i += 1;
            if i >= tokens.len() || tokens[i] != ":" { continue; }
            i += 1;

            let mut is_vec = false;
            let mut core_tokens: Vec<String> = Vec::new();

            if i < tokens.len() && tokens[i] == "[" {
                is_vec = true;
                i += 1;
                let mut depth = 0usize;
                while i < tokens.len() {
                    match tokens[i].as_str() {
                        "<" => { depth += 1; core_tokens.push(tokens[i].clone()); i += 1; }
                        ">" => { if depth > 0 { depth -= 1; } core_tokens.push(tokens[i].clone()); i += 1; }
                        "]" if depth == 0 => { i += 1; break; }
                        _   => { core_tokens.push(tokens[i].clone()); i += 1; }
                    }
                }
            } else {
                let mut depth = 0usize;
                while i < tokens.len() {
                    match tokens[i].as_str() {
                        "<" => { depth += 1; core_tokens.push(tokens[i].clone()); i += 1; }
                        ">" => { if depth > 0 { depth -= 1; } core_tokens.push(tokens[i].clone()); i += 1; }
                        "," if depth == 0 => break,
                        _ if depth == 0 && !core_tokens.is_empty() => break,
                        _ => { core_tokens.push(tokens[i].clone()); i += 1; }
                    }
                }
            }
            let core = core_tokens.join("");

            let mut modifiers: Vec<String> = Vec::new();
            while i < tokens.len() && tokens[i] != "," {
                modifiers.push(tokens[i].clone());
                i += 1;
            }

            let is_ref  = modifiers.iter().any(|m| m == "ref");
            let is_opt  = modifiers.iter().any(|m| m == "opt");
            let is_flat = modifiers.iter().any(|m| m == "flat");
            let via = modifiers.iter()
                .position(|m| m == "via")
                .and_then(|pos| modifiers.get(pos + 1))
                .cloned();

            fields.push(Field { name: field_name, core, is_vec, is_ref, is_opt, is_flat, via });
        }

        fields
    }

    fn generate_entity(name: &str, meta: &[(String, String)], body: &[String]) -> String {
        let m = meta_map(meta);
        let description = m.get("description").copied().unwrap_or("");
        let fields = parse_entity_fields(body);

        let struct_fields_str = fields.iter()
            .map(|f| format!("    pub {}: {}", f.name, f.rust_type()))
            .collect::<Vec<_>>()
            .join(",\n");

        // An entity is Identifiable if it has its own `identifiers` field,
        // or a `flat ref` field whose type is itself Identifiable (in which
        // case it delegates).
        let has_own_identifiers = fields.iter().any(|f| f.name == "identifiers");
        let flat_ref_field = fields.iter().find(|f| f.is_flat && f.is_ref);

        let identifiable_impl = if has_own_identifiers {
            format!(
                "\nimpl Identifiable for {name} {{\n    fn identifiers(&self) -> &[Identifier] {{\n        self.identifiers.as_slice()\n    }}\n}}\n"
            )
        } else if let Some(delegate) = flat_ref_field {
            let field_name = &delegate.name;
            format!(
                "\nimpl Identifiable for {name} {{\n    fn identifiers(&self) -> &[Identifier] {{\n        match &self.{field_name} {{\n            Resolvable::Resolved(inner) => inner.identifiers(),\n            Resolvable::NotRequested => &[],\n        }}\n    }}\n}}\n"
            )
        } else {
            String::new()
        };

        let doc = if !description.is_empty() {
            format!("#[doc = \"{}\"]\n", escape_str(description))
        } else {
            String::new()
        };

        // ESpec: non-flat ref fields (excluding identifiers) become
        // `Option<Box<TSpec>>`, set via `with_*`. Flat ref fields are
        // required arguments to `new()`, stored as `Box<TSpec>`. `via`
        // fields use the edge's Spec (`resolved_type()`), not the field's
        // declared type's Spec.
        let spec_fields: Vec<&Field> = fields.iter()
            .filter(|f| f.is_ref && !f.is_flat && f.name != "identifiers")
            .collect();
        let flat_spec_fields: Vec<&Field> = fields.iter()
            .filter(|f| f.is_ref && f.is_flat && f.name != "identifiers")
            .collect();

        let spec_name = format!("{name}Spec");

        let spec_output = if spec_fields.is_empty() && flat_spec_fields.is_empty() {
            format!("pub type {spec_name} = bool;\n")
        } else {
            let flat_struct_fields = flat_spec_fields.iter()
                .map(|f| format!("    pub {}: Box<{}Spec>", f.name, f.resolved_type()))
                .collect::<Vec<_>>()
                .join(",\n");

            let opt_struct_fields = spec_fields.iter()
                .map(|f| format!("    pub {}: Option<Box<{}Spec>>", f.name, f.resolved_type()))
                .collect::<Vec<_>>()
                .join(",\n");

            let struct_fields = match (flat_struct_fields.is_empty(), opt_struct_fields.is_empty()) {
                (true,  true)  => String::new(),
                (false, true)  => flat_struct_fields,
                (true,  false) => opt_struct_fields,
                (false, false) => format!("{flat_struct_fields},\n{opt_struct_fields}"),
            };

            let new_params = flat_spec_fields.iter()
                .map(|f| format!("{}: {}Spec", f.name, f.resolved_type()))
                .collect::<Vec<_>>()
                .join(", ");

            let new_flat_assignments = flat_spec_fields.iter()
                .map(|f| format!("            {}: Box::new({})", f.name, f.name))
                .collect::<Vec<_>>()
                .join(",\n");
            let new_opt_assignments = spec_fields.iter()
                .map(|f| format!("            {}: None", f.name))
                .collect::<Vec<_>>()
                .join(",\n");

            let new_assignments = match (new_flat_assignments.is_empty(), new_opt_assignments.is_empty()) {
                (true,  true)  => String::new(),
                (false, true)  => new_flat_assignments,
                (true,  false) => new_opt_assignments,
                (false, false) => format!("{new_flat_assignments},\n{new_opt_assignments}"),
            };

            let with_methods = spec_fields.iter()
                .map(|f| {
                    let fname = &f.name;
                    let tspec = format!("{}Spec", f.resolved_type());
                    format!(
                        "    pub fn with_{fname}(mut self, spec: {tspec}) -> Self {{\n        self.{fname} = Some(Box::new(spec));\n        self\n    }}"
                    )
                })
                .collect::<Vec<_>>()
                .join("\n\n");

            let new_fn = format!(
                "    pub fn new({new_params}) -> Self {{\n        Self {{\n{new_assignments}\n        }}\n    }}"
            );
            let impl_body = if with_methods.is_empty() { new_fn } else { format!("{new_fn}\n\n{with_methods}") };

            format!(
                "#[derive(Debug, Clone, Default)]\npub struct {spec_name} {{\n{struct_fields}\n}}\n\nimpl {spec_name} {{\n{impl_body}\n}}\n"
            )
        };

        format!(
            "\n{doc}#[derive(Serialize, Deserialize, Debug, Clone)]\n#[serde(rename_all = \"camelCase\")]\npub struct {name} {{\n{struct_fields_str}\n}}\n{identifiable_impl}\n{spec_output}\n"
        )
    }

    // ════════════════════════════════════════════════════════════════════
    //  `type` codegen: enum + HasDescriptor impl
    // ════════════════════════════════════════════════════════════════════

    #[derive(Debug)]
    enum VariantInfo {
        Variant { name: String, meta: Vec<(String, String)>, fields: Vec<(String, String)> },
        Group { name: String, meta: Vec<(String, String)>, children: Vec<VariantInfo> },
    }

    /// Parse a variant's `[field: RustType, ...]` list. Field types are
    /// arbitrary Rust (generics, tuples like `(usize, usize)`, etc.), so
    /// both `<>` and `()` nesting depth are tracked to find each field's
    /// true extent.
    fn parse_variant_fields(tokens: &[String]) -> Vec<(String, String)> {
        let mut fields = Vec::new();
        let mut i = 0;
        while i < tokens.len() {
            if tokens[i] == "," { i += 1; continue; }
            let field_name = tokens[i].clone();
            i += 1;
            if i >= tokens.len() || tokens[i] != ":" { continue; }
            i += 1;

            let mut type_tokens = Vec::new();
            let mut angle = 0usize;
            let mut paren = 0usize;
            while i < tokens.len() {
                match tokens[i].as_str() {
                    "<" => { angle += 1; type_tokens.push(tokens[i].clone()); i += 1; }
                    ">" => { if angle > 0 { angle -= 1; } type_tokens.push(tokens[i].clone()); i += 1; }
                    "(" => { paren += 1; type_tokens.push(tokens[i].clone()); i += 1; }
                    ")" => { if paren > 0 { paren -= 1; } type_tokens.push(tokens[i].clone()); i += 1; }
                    "," if angle == 0 && paren == 0 => break,
                    _ => { type_tokens.push(tokens[i].clone()); i += 1; }
                }
            }
            fields.push((field_name, type_tokens.join("")));
        }
        fields
    }

    /// Parse an already-tokenized `type` body: a comma-separated list of
    /// bare variants, fielded variants (`Name = [...]`), or nested group
    /// variants (`Name { ... }`), each optionally preceded by a doc comment
    /// and/or followed by a `(meta)` block.
    fn parse_variant_list(tokens: &[String]) -> Vec<VariantInfo> {
        let mut variants = Vec::new();
        let mut i = 0;
        while i < tokens.len() {
            if tokens[i] == "," { i += 1; continue; }

            let doc = consume_doc_comments(tokens, &mut i);
            if i >= tokens.len() { break; }

            let name = tokens[i].clone();
            i += 1;

            let mut explicit_meta = Vec::new();
            if i < tokens.len() && tokens[i] == "(" {
                let meta_tokens = collect_balanced(tokens, &mut i, "(", ")");
                explicit_meta = parse_meta_tokens(&meta_tokens);
            }
            let meta = merge_description(doc, explicit_meta);

            if i < tokens.len() && tokens[i] == "=" {
                i += 1;
                let field_tokens = if i < tokens.len() && tokens[i] == "[" {
                    collect_balanced(tokens, &mut i, "[", "]")
                } else {
                    Vec::new()
                };
                variants.push(VariantInfo::Variant { name, meta, fields: parse_variant_fields(&field_tokens) });
            } else if i < tokens.len() && tokens[i] == "{" {
                let child_tokens = collect_balanced(tokens, &mut i, "{", "}");
                variants.push(VariantInfo::Group { name, meta, children: parse_variant_list(&child_tokens) });
            } else {
                variants.push(VariantInfo::Variant { name, meta, fields: Vec::new() });
            }
        }
        variants
    }

    fn generate_enum(
        type_name: &str,
        variants: &[VariantInfo],
        display: &str,
        description: &str,
        exhaustive: bool,
        extra_trait_impls: &[String],
    ) -> String {
        let mut variant_defs: Vec<String> = Vec::new();
        for v in variants {
            match v {
                VariantInfo::Variant { name, meta, fields } => {
                    let m = meta_map(meta);
                    let doc = m.get("description").filter(|s| !s.is_empty())
                        .map(|d| format!("#[doc = \"{}\"]\n    ", escape_str(d)))
                        .unwrap_or_default();
                    let body = if fields.is_empty() {
                        name.clone()
                    } else {
                        let fs: Vec<String> = fields.iter().map(|(n, t)| format!("{n}: {t}")).collect();
                        format!("{name} {{ {} }}", fs.join(", "))
                    };
                    variant_defs.push(format!("{doc}{body}"));
                }
                VariantInfo::Group { name, meta, .. } => {
                    let m = meta_map(meta);
                    let doc = m.get("description").filter(|s| !s.is_empty())
                        .map(|d| format!("#[doc = \"{}\"]\n    ", escape_str(d)))
                        .unwrap_or_default();
                    variant_defs.push(format!("{doc}{name}({name}Type)"));
                }
            }
        }
        if !exhaustive {
            variant_defs.push("Other { name: String, value: Option<String> }".to_string());
        }

        let mut children: Vec<String> = Vec::new();
        for v in variants {
            match v {
                VariantInfo::Variant { name, meta, fields } => {
                    let m = meta_map(meta);
                    let vdisplay = escape_str(m.get("display").unwrap_or(&""));
                    let vdesc = escape_str(m.get("description").unwrap_or(&""));
                    let fields_code = if fields.is_empty() {
                        "Vec::new()".to_string()
                    } else {
                        let fds: Vec<String> = fields.iter().map(|(n, t)| {
                            format!("FieldDescriptor {{ name: \"{}\".to_string(), field_type: \"{}\".to_string() }}", escape_str(n), escape_str(t))
                        }).collect();
                        format!("vec![{}]", fds.join(", "))
                    };
                    children.push(format!(
                        "TypeDescriptor {{ name: \"{name}\".to_string(), display: \"{vdisplay}\".to_string(), description: \"{vdesc}\".to_string(), exhaustive: true, fields: {fields_code}, children: Vec::new() }}"
                    ));
                }
                VariantInfo::Group { name, meta, .. } => {
                    let m = meta_map(meta);
                    let vdisplay = escape_str(m.get("display").unwrap_or(&""));
                    let vdesc = escape_str(m.get("description").unwrap_or(&""));
                    let vexhaustive = m.get("exhaustive").map(|&v| v == "true").unwrap_or(false);
                    children.push(format!(
                        "TypeDescriptor {{ name: \"{name}\".to_string(), display: \"{vdisplay}\".to_string(), description: \"{vdesc}\".to_string(), exhaustive: {vexhaustive}, fields: Vec::new(), children: {name}Type::descriptor().children }}"
                    ));
                }
            }
        }

        let variants_str = variant_defs.join(",\n    ");
        let children_str = if children.is_empty() {
            "Vec::new()".to_string()
        } else {
            format!("vec![\n            {}\n        ]", children.join(",\n            "))
        };
        let doc_attr = if !description.is_empty() {
            format!("#[doc = \"{}\"]\n", escape_str(description))
        } else {
            String::new()
        };
        let base_name = type_name.trim_end_matches("Type");
        let trait_name = format!("{type_name}Trait");

        let extra_impls = extra_trait_impls.iter()
            .map(|t| format!("impl {t} for {type_name} {{}}"))
            .collect::<Vec<_>>()
            .join("\n");

        format!(
            "#[derive(Serialize, Deserialize, Debug, Clone)]\n\
             {doc_attr}pub enum {type_name} {{\n    {variants_str}\n}}\n\n\
             pub(crate) trait {trait_name} {{}}\n\
             impl {trait_name} for {type_name} {{}}\n\
             {extra_impls}\n\n\
             impl HasDescriptor for {type_name} {{\n\
             \tfn descriptor() -> TypeDescriptor {{\n\
             \t\tTypeDescriptor {{\n\
             \t\t\tname: \"{base_name}\".to_string(),\n\
             \t\t\tdisplay: \"{}\".to_string(),\n\
             \t\t\tdescription: \"{}\".to_string(),\n\
             \t\t\texhaustive: {exhaustive},\n\
             \t\t\tfields: Vec::new(),\n\
             \t\t\tchildren: {children_str}\n\
             \t\t}}\n\
             \t}}\n\
             }}\n",
            escape_str(display), escape_str(description)
        )
    }

    fn generate_all(
        type_name: &str,
        variants: &[VariantInfo],
        display: &str,
        description: &str,
        exhaustive: bool,
        inherited_traits: &[String],
    ) -> String {
        let mut output = String::new();

        for v in variants {
            if let VariantInfo::Group { name, meta, children } = v {
                let m = meta_map(meta);
                let child_type_name = format!("{name}Type");
                let child_display = m.get("display").unwrap_or(&"");
                let child_desc = m.get("description").unwrap_or(&"");
                let child_exhaustive = m.get("exhaustive").map(|&v| v == "true").unwrap_or(false);

                let mut child_inherited = inherited_traits.to_vec();
                child_inherited.push(format!("{type_name}Trait"));

                output.push_str(&generate_all(
                    &child_type_name, children, child_display, child_desc, child_exhaustive, &child_inherited,
                ));
            }
        }

        output.push_str(&generate_enum(type_name, variants, display, description, exhaustive, inherited_traits));
        output
    }

    fn generate_types(name: &str, meta: &[(String, String)], body: &[String]) -> String {
        let m = meta_map(meta);
        let display = m.get("display").copied().unwrap_or("");
        let description = m.get("description").copied().unwrap_or("");
        let exhaustive = m.get("exhaustive").map(|&v| v == "true").unwrap_or(false);
        let type_name = format!("{name}Type");

        let variants = parse_variant_list(body);
        generate_all(&type_name, &variants, display, description, exhaustive, &[])
    }
    
    let raw = stringify!($($body)*);
    let tokens = tokenize(&raw);
    let decls = parse_declarations(&tokens);

    let mut output = String::new();
    for decl in &decls {
        eprintln!("=== SCHEME DECL: {} {} ===", decl.kind, decl.name);
        let code = match decl.kind.as_str() {
            "entity" => generate_entity(&decl.name, &decl.meta, &decl.body),
            "type"   => generate_types(&decl.name, &decl.meta, &decl.body),
            _        => unreachable!(),
        };
        eprintln!("{code}");
        output.push_str(&code);
        output.push('\n');
    }

    output
}