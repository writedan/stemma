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
/// `NotRequested` means the field wasn't included in the specification, so
/// no fetch was attempted. `Resolved(T)` means it was, and `T` encodes
/// nullability/multiplicity (see `scheme!`'s docs for the full field-type
/// table). There's no `Missing` variant: graph consistency is a
/// database-layer invariant, so a non-optional ref that resolves always
/// produces a value, and an optional one that resolves to nothing is
/// `Resolved(None)` / `Resolved(vec![])` rather than absent.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(tag = "state", content = "value", rename_all = "camelCase")]
pub enum Resolvable<T> {
    NotRequested,
    Resolved(T),
}

/// A resource which can be uniquely identified by one or more URIs.
///
/// `primary()` returns the first identifier. Reverse lookup (which entity a
/// given URI identifies) is handled by the database layer, not here.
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

/// Hierarchical type description metadata, generated for every `type` in a
/// `scheme!` block so callers can introspect the vocabulary at runtime
/// (e.g. to build a picker UI) without hand-maintaining a parallel list.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeDescriptor {
    pub name: String,
    pub display: String,
    pub description: String,
    pub exhaustive: bool,
    pub fields: Vec<FieldDescriptor>,
    pub children: Vec<TypeDescriptor>,
}

pub trait HasDescriptor {
    fn descriptor() -> TypeDescriptor;

    fn get_descriptor(&self) -> TypeDescriptor {
        Self::descriptor()
    }
}

/// # Declarations
///
/// A sequence of `type`, `entity`, and `edge` declarations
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
/// All three kinds accept an optional leading doc comment (`///`), which
/// becomes the item's `description` — this is the preferred way to
/// document a declaration — and an optional `(key = "value", flag, ...)`
/// meta block after the name for anything else (currently: `display`, and
/// the bare `exhaustive` flag on `type`). An explicit `description` in a
/// meta block wins over a doc comment on the same item.
///
/// # `type`
///
/// Generates a `{Name}Type` enum plus a `HasDescriptor` impl (see
/// [`TypeDescriptor`]). The body is a comma-separated list of variants:
///
/// - `Name` — a bare variant.
/// - `Name = [field: RustType, ...]` — a struct-style variant carrying
///   named fields, of any valid Rust type (tuples, generics, whatever).
/// - `Name = [RustType, ...]` — a tuple-style variant carrying one or more
///   unnamed, positional fields (`Name(RustType, ...)`). A variant's field
///   list must be consistently named or consistently positional; mixing
///   the two forms in one variant (`[a: A, B]`) is a hard compile-time
///   panic during generation, since there'd be no sound way to decide
///   whether the untagged entry is a name or a type.
/// - `Name { ... }` — a group variant: a nested `{Name}Type` enum
///   (recursively, to any depth), wrapped as `Name({Name}Type)`.
///
/// Variants can have their own doc comment / `(meta)`, same as top-level
/// declarations.
///
/// Unless marked `(exhaustive)`, every generated `{Name}Type` enum gets an
/// automatic catch-all:
///
/// ```ignore
/// Other { name: String, value: Option<String>, parent: Option<String> }
/// ```
///
/// This covers values the vocabulary doesn't have a named variant for yet,
/// and lets a caller organize their own custom values into their own
/// hierarchy on top of the built-in vocabulary. `name` is this value's own
/// identity; `value` holds whatever raw data came with it; `parent` is the
/// `name` of whatever this is filed under — another `Other`'s `name`
/// (chaining to build an arbitrarily deep custom taxonomy), a known
/// variant's tag name (e.g. `"Intersex"`, filing a custom value under a
/// built-in one), or `None` for a root of the caller's own hierarchy.
/// `parent` is a plain key, not a nested value: nothing it points to has to
/// exist yet or be resolved to construct an `Other`, and a caller mapping
/// unrecognized values only ever has to walk string keys, not rebuild a
/// tree of boxed ancestors.
///
/// # `entity` and `edge`
///
/// Both generate a plain struct, and — where the fields call for it — an
/// `Identifiable` impl and an `ESpec` loader-configuration type. They're
/// generated identically; `edge` exists purely to tell a reader "this
/// exists to annotate a connection between two things, not to be looked up
/// on its own" (see `Relationship` vs. `EventRole`-style edges in the
/// domain model for the distinction this is meant to convey). The body is
/// a comma-separated list of `name: Type [modifiers]` fields:
///
/// | DSL                          | Rust type                        |
/// |-------------------------------|----------------------------------|
/// | `field: Type`                 | `Type`                           |
/// | `field: Type opt`             | `Option<Type>`                   |
/// | `field: Type ref`             | `Resolvable<Box<Type>>`          |
/// | `field: Type ref opt`         | `Resolvable<Option<Box<Type>>>`  |
/// | `field: [Type]`               | `Vec1<Type>`                     |
/// | `field: [Type] opt`           | `Vec<Type>`                      |
/// | `field: [Type] ref`           | `Resolvable<Vec1<Box<Type>>>`    |
/// | `field: [Type] ref opt`       | `Resolvable<Vec<Box<Type>>>`     |
/// | `field: Type via Edge`        | `Resolvable<(Box<Type>, Box<Edge>)>` |
/// | `field: Type via Edge opt`    | `Resolvable<Option<(Box<Type>, Box<Edge>)>>` |
/// | `field: [Type] via Edge`      | `Resolvable<Vec1<(Box<Type>, Box<Edge>)>>` |
/// | `field: [Type] via Edge opt`  | `Resolvable<Vec<(Box<Type>, Box<Edge>)>>` |
/// | `identifiers: [T] ref`        | `Vec1<T>` (special-cased)        |
///
/// `identifiers` is special-cased: it always expands to `Vec1<T>`
/// (non-empty, always present, never `Resolvable`-wrapped) because
/// `Identifiable` requires `fn identifiers(&self) -> &[Identifier]`, and
/// it's always excluded from `ESpec`.
///
/// `inherit` marks a `ref` field as always loaded: it becomes a *required*
/// argument to `ESpec::new(...)` instead of an optional `with_*` builder
/// method. It also drives `Identifiable` delegation: if a `inherit` field's
/// target is (transitively) `Identifiable`, the enclosing type inherits
/// `Identifiable` too, by forwarding to it — this is how e.g. `Fact`
/// becomes identifiable through `conclusion: Conclusion ref inherit`
/// without declaring its own `identifiers`, as long as `Conclusion`
/// (directly, or through its own delegation chain) has one. If the target
/// isn't `Identifiable`, delegation just doesn't happen — the enclosing
/// type doesn't implement `Identifiable`, and that's not an error; there's
/// no requirement that an `inherit ref` target be `Identifiable`. If more
/// than one `inherit ref` field on the same type qualifies, the first one
/// declared wins. (`via` fields are never delegation candidates, even when
/// marked `inherit` — their target is one half of a pair, not a single
/// `Identifiable` value.)
///
/// `via EdgeName` means the field isn't a plain reference to `Type` — it's
/// a reference to `Type` *through* `EdgeName`, which carries whatever's
/// true about that particular connection (a role, a date, and so on) and
/// has no standing of its own in the vocabulary. `via` implies `ref`; write
/// `field: Type via Edge`, not `field: Type ref via Edge`. Both halves are
/// independently loadable: `ESpec` gets a generated `{Field}Spec { target,
/// edge }` struct (named after the field, not the edge type — so pick
/// field names that won't collide with an unrelated `via` field of the
/// same name elsewhere in the schema; a collision between two structurally
/// different pairs is a hard compile-time panic during generation, not a
/// silent bug) so a caller can configure how deep to resolve the target
/// and the edge independently: `with_events(EventsSpec { target:
/// EventSpec::default(), edge: EventRoleSpec::default() })`.
///
/// When what you're modeling has its own identity — something worth citing
/// sources for or referencing independently, rather than metadata scoped to
/// one connection — make it a plain entity referenced with an ordinary
/// (non-`via`) `ref` field from both sides instead (`Relationship` is the
/// worked example for this in the domain model).
#[macro_export]
#[doc(hidden)]
macro_rules! scheme {
    ($($body:tt)*) => {
        scheme_generator!([$($body)*]);
    };
}

/// Convenience wrapper for a single standalone `entity` outside a `scheme!`
/// block. Prefer folding entities into one `scheme!` call — see `scheme!`'s
/// docs — since each use of this macro still costs its own full `crabtime`
/// invocation.
#[macro_export]
#[doc(hidden)]
macro_rules! entity {
    ($name:ident $(($($meta:tt)*))? { $($body:tt)* }) => {
        scheme!( entity $name $(($($meta)*))? { $($body)* } );
    };
}

/// Convenience wrapper for a single standalone `edge` outside a `scheme!`
/// block. Same cost caveat as `entity!` — see `scheme!`'s docs.
#[macro_export]
#[doc(hidden)]
macro_rules! edge {
    ($name:ident $(($($meta:tt)*))? { $($body:tt)* }) => {
        scheme!( edge $name $(($($meta)*))? { $($body)* } );
    };
}

/// Convenience wrapper for a single standalone `type` outside a `scheme!`
/// block. Same cost caveat as `entity!` — see `scheme!`'s docs.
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
    // `stringify!` collapses everything to whitespace-separated text, so
    // the first job is turning that back into real tokens. Punctuation
    // (`< > [ ] ( ) { } , : = #`) is always split into its own token
    // regardless of surrounding whitespace; string literals (plain
    // `"..."` and the raw `r#"..."#` form `stringify!` sometimes produces
    // for text containing things like em dashes or backticks) are kept
    // whole as a single token. Isolating punctuation like this means
    // nothing downstream has to reason about how `stringify!` chose to
    // space things.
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

            // `r`, `r#"..."#`, `r##"..."##`, etc. Only fires at a token
            // boundary (so it can't misfire mid-identifier, e.g. `region`)
            // and only when the hashes are followed by `"` rather than a
            // letter (so it doesn't shadow a raw identifier like `r#type`,
            // handled below). Normalizes into a plain `"..."` token so
            // nothing else needs to know raw strings exist.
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

        // `stringify!` renders the raw identifier `r#type` as three
        // separate tokens `r`, `#`, `type` — merge them back into one.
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

    fn unquote(tok: &str) -> String {
        let s = tok.trim();
        if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
            s[1..s.len() - 1].replace("\\\"", "\"").replace("\\\\", "\\")
        } else {
            s.to_string()
        }
    }

    /// Escapes text for embedding inside a generated Rust string literal.
    /// Needed for descriptions, which may contain quotes, backslashes, or
    /// (multi-line doc comments) literal newlines.
    fn escape_str(s: &str) -> String {
        s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")
    }

    /// `field_events` -> `FieldEvents`, `events` -> `Events`. Used to name
    /// a `via` field's generated `{Field}Spec` wrapper struct.
    fn pascal_case(s: &str) -> String {
        let base = s.strip_prefix("r#").unwrap_or(s);
        base.split('_')
            .map(|part| {
                let mut chars = part.chars();
                match chars.next() {
                    Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
                    None => String::new(),
                }
            })
            .collect()
    }

    /// If `tokens[*i]` is one or more `#[doc = "..."]` attributes (what
    /// `stringify!` turns `///` comments into), consumes them and returns
    /// their text joined with `\n`; otherwise leaves `*i` alone.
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

    /// Assuming `tokens[*i] == open`, consumes through the matching `close`
    /// (tracking nesting) and returns the inner tokens, leaving `*i` just
    /// past `close`.
    fn collect_balanced(tokens: &[String], i: &mut usize, open: &str, close: &str) -> Vec<String> {
        *i += 1;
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
        if *i < tokens.len() { *i += 1; }
        inner
    }

    /// Parses `key = "value", flag, ...`. A bare `flag` becomes `(flag,
    /// "true")`.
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

    /// A doc comment sets `description`; an explicit `(meta)` block wins if
    /// it sets the same key.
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

    struct Decl {
        kind: String,
        name: String,
        meta: Vec<(String, String)>,
        body: Vec<String>,
    }

    /// Splits the whole `scheme!` body into individual `type`/`entity`/
    /// `edge` declarations, each optionally preceded by a doc comment.
    fn parse_declarations(tokens: &[String]) -> Vec<Decl> {
        let mut decls = Vec::new();
        let mut i = 0;
        while i < tokens.len() {
            if tokens[i] == "," || tokens[i] == ";" { i += 1; continue; }

            let doc = consume_doc_comments(tokens, &mut i);
            if i >= tokens.len() { break; }

            let kind = tokens[i].clone();
            if kind != "entity" && kind != "edge" && kind != "type" {
                panic!(
                    "scheme!: expected `entity`, `edge`, or `type`, found `{kind}` \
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

    #[derive(Debug)]
    struct Field {
        name: String,
        /// For a plain field, the field's type. For a `via` field, the
        /// *target's* type — `via` doesn't replace this, it adds a second
        /// type (`via_edge`) alongside it.
        core: String,
        is_vec: bool,
        is_ref: bool,
        is_opt: bool,
        is_inherit: bool,
        via_edge: Option<String>,
        /// This field's own doc comment (`/// ...` directly above it in
        /// the entity/edge body), if any. Rendered as a `#[doc = "..."]`
        /// attribute on the generated struct field in `generate_entity`.
        description: Option<String>,
    }

    /// Parses an already-tokenized entity/edge body: comma-separated
    /// `name: [Type] modifiers` fields, where modifiers are any of `ref`,
    /// `opt`, `inherit`, `via EdgeName`. `via` implies `ref` whether or not
    /// `ref` is also written.
    fn parse_entity_fields(tokens: &[String]) -> Vec<Field> {
        let mut fields = Vec::new();
        let mut i = 0;

        while i < tokens.len() {
            if tokens[i] == "," { i += 1; continue; }

            let description = consume_doc_comments(tokens, &mut i);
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

            let is_opt  = modifiers.iter().any(|m| m == "opt");
            let is_inherit = modifiers.iter().any(|m| m == "inherit");
            let via_edge = modifiers.iter()
                .position(|m| m == "via")
                .and_then(|pos| modifiers.get(pos + 1))
                .cloned();
            let is_ref = via_edge.is_some() || modifiers.iter().any(|m| m == "ref");

            fields.push(Field { name: field_name, core, is_vec, is_ref, is_opt, is_inherit, via_edge, description });
        }

        fields
    }

    impl Field {
        /// The field's Rust type. `identifiers` is special-cased to
        /// `Vec1<T>` (see `scheme!`'s docs). `via` fields resolve to a
        /// `(Box<target>, Box<edge>)` pair rather than a single boxed type.
        fn rust_type(&self) -> String {
            if self.name == "identifiers" {
                return format!("Vec1<{}>", self.core);
            }
            if let Some(edge) = &self.via_edge {
                let pair = format!("(Box<{}>, Box<{edge}>)", self.core);
                return match (self.is_vec, self.is_opt) {
                    (false, false) => format!("Resolvable<{pair}>"),
                    (false, true)  => format!("Resolvable<Option<{pair}>>"),
                    (true,  false) => format!("Resolvable<Vec1<{pair}>>"),
                    (true,  true)  => format!("Resolvable<Vec<{pair}>>"),
                };
            }
            if self.is_ref {
                match (self.is_vec, self.is_opt) {
                    (false, false) => format!("Resolvable<Box<{}>>", self.core),
                    (false, true)  => format!("Resolvable<Option<Box<{}>>>", self.core),
                    (true,  false) => format!("Resolvable<Vec1<Box<{}>>>", self.core),
                    (true,  true)  => format!("Resolvable<Vec<Box<{}>>>", self.core),
                }
            } else if self.is_vec {
                if self.is_opt { format!("Vec<{}>", self.core) } else { format!("Vec1<{}>", self.core) }
            } else if self.is_opt {
                format!("Option<{}>", self.core)
            } else {
                self.core.clone()
            }
        }
    }

    /// Resolves the `{X}Spec` type name a field should use in its owning
    /// entity's `ESpec`. Trivial entities (see `trivial` below) collapse to
    /// plain `bool` instead of a manufactured one-line alias. `via` fields
    /// use a synthesized `{Field}Spec` (registered into `wrapper_specs`,
    /// which also emits its definition the first time it's seen and panics
    /// on a same-name/different-shape collision) rather than either side's
    /// own spec type, since both the target and the edge need to be
    /// independently configurable.
    fn field_spec_type(
        entity_name: &str,
        field: &Field,
        trivial: &std::collections::HashSet<String>,
        wrapper_specs: &mut std::collections::HashMap<String, (String, String, String)>,
        wrapper_defs: &mut String,
    ) -> String {
        let plain_spec = |t: &str| -> String {
            if trivial.contains(t) { "bool".to_string() } else { format!("{t}Spec") }
        };

        match &field.via_edge {
            None => plain_spec(&field.core),
            Some(edge) => {
                let wrapper_name = format!("{}Spec", pascal_case(&field.name));
                let target_spec = plain_spec(&field.core);
                let edge_spec = plain_spec(edge);

                match wrapper_specs.get(&wrapper_name) {
                    Some((prev_target, prev_edge, _)) if *prev_target == target_spec && *prev_edge == edge_spec => {}
                    Some((prev_target, prev_edge, prev_entity)) => {
                        panic!(
                            "scheme!: field `{}` on `{entity_name}` needs `{wrapper_name}` to be \
                             {{ target: {target_spec}, edge: {edge_spec} }}, but `{prev_entity}` \
                             already generated `{wrapper_name}` as {{ target: {prev_target}, edge: {prev_edge} }}. \
                             Rename one of these fields so they don't collide.",
                            field.name
                        );
                    }
                    None => {
                        wrapper_specs.insert(wrapper_name.clone(), (target_spec.clone(), edge_spec.clone(), entity_name.to_string()));
                        wrapper_defs.push_str(&format!(
                            "#[derive(Debug, Clone, Default)]\npub struct {wrapper_name} {{\n    pub target: {target_spec},\n    pub edge: {edge_spec},\n}}\n\n"
                        ));
                    }
                }
                wrapper_name
            }
        }
    }

    fn generate_entity(
        name: &str,
        meta: &[(String, String)],
        body: &[String],
        trivial: &std::collections::HashSet<String>,
        identifiable: &std::collections::HashSet<String>,
        wrapper_specs: &mut std::collections::HashMap<String, (String, String, String)>,
    ) -> String {
        let m = meta_map(meta);
        let description = m.get("description").copied().unwrap_or("");
        let fields = parse_entity_fields(body);

        let struct_fields_str = fields.iter()
            .map(|f| {
                let doc = f.description.as_ref()
                    .filter(|d| !d.is_empty())
                    .map(|d| format!("    #[doc = \"{}\"]\n", escape_str(d)))
                    .unwrap_or_default();
                format!("{doc}    pub {}: {}", f.name, f.rust_type())
            })
            .collect::<Vec<_>>()
            .join(",\n");

        // `Identifiable` comes from either a declared `identifiers` field,
        // or by delegating to a `inherit ref` (non-`via`) field whose
        // target is itself `Identifiable`. `identifiable` was computed as
        // a schema-wide fixed point before any entity's code was
        // generated (see the fixed-point loop below), so this works
        // regardless of declaration order and chains transitively
        // (A -> B -> C). If no `inherit ref` field's target qualifies,
        // this entity just doesn't implement `Identifiable` — that's not
        // an error, delegation is opportunistic, not required.
        let has_own_identifiers = fields.iter().any(|f| f.name == "identifiers");
        let delegate_field = fields.iter().find(|f| {
            f.is_inherit && f.is_ref && f.via_edge.is_none() && identifiable.contains(&f.core)
        });

        let identifiable_impl = if has_own_identifiers {
            format!(
                "\nimpl Identifiable for {name} {{\n    fn identifiers(&self) -> &[Identifier] {{\n        self.identifiers.as_slice()\n    }}\n}}\n"
            )
        } else if let Some(delegate) = delegate_field {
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

        // Non-inherit ref fields (excluding `identifiers`) become
        // `Option<Box<TSpec>>`, configured via `with_*`. Inherit ref
        // fields are required `new()` arguments, `Box<TSpec>`. An entity
        // with no ref fields at all needs no ESpec — callers just pass
        // `bool` wherever it'd be referenced (see `field_spec_type`).
        let spec_fields: Vec<&Field> = fields.iter()
            .filter(|f| f.is_ref && !f.is_inherit && f.name != "identifiers")
            .collect();
        let inherit_spec_fields: Vec<&Field> = fields.iter()
            .filter(|f| f.is_ref && f.is_inherit && f.name != "identifiers")
            .collect();

        let mut wrapper_defs = String::new();
        let mut spec_type_for = |f: &Field, wrapper_defs: &mut String| {
            field_spec_type(name, f, trivial, wrapper_specs, wrapper_defs)
        };

        let spec_name = format!("{name}Spec");

        let spec_output = if spec_fields.is_empty() && inherit_spec_fields.is_empty() {
            String::new()
        } else {
            let inherit_struct_fields = inherit_spec_fields.iter()
                .map(|f| format!("    pub {}: Box<{}>", f.name, spec_type_for(f, &mut wrapper_defs)))
                .collect::<Vec<_>>()
                .join(",\n");

            let opt_struct_fields = spec_fields.iter()
                .map(|f| format!("    pub {}: Option<Box<{}>>", f.name, spec_type_for(f, &mut wrapper_defs)))
                .collect::<Vec<_>>()
                .join(",\n");

            let struct_fields = match (inherit_struct_fields.is_empty(), opt_struct_fields.is_empty()) {
                (true,  true)  => String::new(),
                (false, true)  => inherit_struct_fields,
                (true,  false) => opt_struct_fields,
                (false, false) => format!("{inherit_struct_fields},\n{opt_struct_fields}"),
            };

            let new_params = inherit_spec_fields.iter()
                .map(|f| format!("{}: {}", f.name, spec_type_for(f, &mut wrapper_defs)))
                .collect::<Vec<_>>()
                .join(", ");

            let new_inherit_assignments = inherit_spec_fields.iter()
                .map(|f| format!("            {}: Box::new({})", f.name, f.name))
                .collect::<Vec<_>>()
                .join(",\n");
            let new_opt_assignments = spec_fields.iter()
                .map(|f| format!("            {}: None", f.name))
                .collect::<Vec<_>>()
                .join(",\n");

            let new_assignments = match (new_inherit_assignments.is_empty(), new_opt_assignments.is_empty()) {
                (true,  true)  => String::new(),
                (false, true)  => new_inherit_assignments,
                (true,  false) => new_opt_assignments,
                (false, false) => format!("{new_inherit_assignments},\n{new_opt_assignments}"),
            };

            let with_methods = spec_fields.iter()
                .map(|f| {
                    let fname = &f.name;
                    let tspec = spec_type_for(f, &mut wrapper_defs);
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
            "\n{wrapper_defs}{doc}#[derive(Serialize, Deserialize, Debug, Clone)]\n#[serde(rename_all = \"camelCase\")]\npub struct {name} {{\n{struct_fields_str}\n}}\n{identifiable_impl}\n{spec_output}\n"
        )
    }

    /// A variant's field list, as parsed from its bracketed body. `Struct`
    /// is `Name { field: Type, ... }` (named fields); `Tuple` is
    /// `Name(Type, ...)` (positional, unnamed fields) — see `scheme!`'s
    /// docs for the `Name = [...]` syntax that produces each.
    #[derive(Debug)]
    enum VariantFields {
        Unit,
        Struct(Vec<(String, String)>),
        Tuple(Vec<String>),
    }

    #[derive(Debug)]
    enum VariantInfo {
        Variant { name: String, meta: Vec<(String, String)>, fields: VariantFields },
        Group { name: String, meta: Vec<(String, String)>, children: Vec<VariantInfo> },
    }

    /// Splits already-bracket-stripped tokens on top-level commas (commas
    /// nested inside `<>` or `()` don't count, so e.g. `HashMap<K, V>` or
    /// `(usize, usize)` stay intact as a single group). Used to break a
    /// variant's `[...]` body into its individual field entries before
    /// deciding whether they're named or positional.
    fn split_top_level_commas(tokens: &[String]) -> Vec<Vec<String>> {
        let mut groups: Vec<Vec<String>> = Vec::new();
        let mut current: Vec<String> = Vec::new();
        let mut angle = 0usize;
        let mut paren = 0usize;
        for t in tokens {
            match t.as_str() {
                "<" => { angle += 1; current.push(t.clone()); }
                ">" => { if angle > 0 { angle -= 1; } current.push(t.clone()); }
                "(" => { paren += 1; current.push(t.clone()); }
                ")" => { if paren > 0 { paren -= 1; } current.push(t.clone()); }
                "," if angle == 0 && paren == 0 => {
                    if !current.is_empty() { groups.push(std::mem::take(&mut current)); }
                }
                _ => current.push(t.clone()),
            }
        }
        if !current.is_empty() { groups.push(current); }
        groups
    }

    /// Parses a variant's bracketed body (the part inside `Name = [...]`).
    /// Each comma-separated group is either `name: Type` (a struct-style
    /// named field — `name` is `group[0]`, and the type is whatever
    /// follows the `:`) or a bare `Type` with no name (a positional,
    /// tuple-style field). A variant's groups must be consistently one
    /// shape or the other: `[a: A, b: B]` is struct-style, `[A, B]` is
    /// tuple-style (any number of positional fields, not just one), and
    /// `[a: A, B]` is a hard error since there's no sound way to tell
    /// whether the untagged entry is a misplaced name or a type.
    fn parse_variant_body(tokens: &[String]) -> VariantFields {
        if tokens.is_empty() { return VariantFields::Unit; }
        let groups = split_top_level_commas(tokens);
        let is_named = |g: &Vec<String>| g.len() >= 2 && g[1] == ":";

        if groups.iter().all(is_named) {
            let fields = groups.iter().map(|g| (g[0].clone(), g[2..].join(""))).collect();
            VariantFields::Struct(fields)
        } else if groups.iter().all(|g| !is_named(g)) {
            let types = groups.iter().map(|g| g.join("")).collect();
            VariantFields::Tuple(types)
        } else {
            panic!(
                "scheme!: a variant's fields must be either all named (`name: Type`) \
                 or all positional (`Type`), not a mix: {:?}",
                groups
            );
        }
    }

    /// Parses an already-tokenized `type` body: bare variants, fielded
    /// variants (`Name = [...]`, struct- or tuple-style), or nested group
    /// variants (`Name { ... }`), each optionally preceded by a doc
    /// comment and/or `(meta)`.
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
                variants.push(VariantInfo::Variant { name, meta, fields: parse_variant_body(&field_tokens) });
            } else if i < tokens.len() && tokens[i] == "{" {
                let child_tokens = collect_balanced(tokens, &mut i, "{", "}");
                variants.push(VariantInfo::Group { name, meta, children: parse_variant_list(&child_tokens) });
            } else {
                variants.push(VariantInfo::Variant { name, meta, fields: VariantFields::Unit });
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
                    let body = match fields {
                        VariantFields::Unit => name.clone(),
                        VariantFields::Struct(fs) => {
                            let fs: Vec<String> = fs.iter().map(|(n, t)| format!("{n}: {t}")).collect();
                            format!("{name} {{ {} }}", fs.join(", "))
                        }
                        VariantFields::Tuple(ts) => {
                            format!("{name}({})", ts.join(", "))
                        }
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
            // The catch-all for values the vocabulary doesn't (yet) have a
            // named variant for. `parent` is a plain string key (another
            // `Other`'s `name`, a known variant's tag name, or `None` for
            // a hierarchy root) rather than a nested value, so callers can
            // build their own arbitrarily deep taxonomy of custom values
            // without materializing a tree of boxed ancestors just to
            // construct one. See `scheme!`'s docs under "type" for the
            // rationale.
            variant_defs.push(
                "Other { name: String, value: Option<String>, parent: Option<String> }".to_string()
            );
        }

        let mut children: Vec<String> = Vec::new();
        for v in variants {
            match v {
                VariantInfo::Variant { name, meta, fields } => {
                    let m = meta_map(meta);
                    let vdisplay = escape_str(m.get("display").unwrap_or(&""));
                    let vdesc = escape_str(m.get("description").unwrap_or(&""));
                    let fields_code = match fields {
                        VariantFields::Unit => "Vec::new()".to_string(),
                        VariantFields::Struct(fs) => {
                            let fds: Vec<String> = fs.iter().map(|(n, t)| {
                                format!("FieldDescriptor {{ name: \"{}\".to_string(), field_type: \"{}\".to_string() }}", escape_str(n), escape_str(t))
                            }).collect();
                            format!("vec![{}]", fds.join(", "))
                        }
                        VariantFields::Tuple(ts) => {
                            // Positional fields have no names, so each is
                            // reported by its tuple index instead.
                            let fds: Vec<String> = ts.iter().enumerate().map(|(idx, t)| {
                                format!("FieldDescriptor {{ name: \"{}\".to_string(), field_type: \"{}\".to_string() }}", idx, escape_str(t))
                            }).collect();
                            format!("vec![{}]", fds.join(", "))
                        }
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
        // Note: `Other` deliberately gets no `TypeDescriptor` entry above —
        // it's a structural escape hatch for unknown data, not part of the
        // named vocabulary a picker UI would list.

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

    /// Emits code for a `type` declaration and everything nested inside
    /// it. Group variants (`Name { ... }`) each generate their own
    /// `{Name}Type` enum first, depth-first, before the enclosing enum —
    /// so a group's children exist as real types before anything
    /// references them as `Name({Name}Type)`. `inherited_traits` threads
    /// each ancestor's marker trait (`{Ancestor}Type` -> `{Ancestor}TypeTrait`)
    /// down so a deeply nested type can be recognized as "part of the
    /// FactType family" etc. without walking the tree at runtime.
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

    // Parse each entity/edge's fields once up front; `trivial_specs` and
    // `identifiable_entities` (below) both need them, and both have to be
    // known before any single entity's code is generated, regardless of
    // which declaration comes first in the schema.
    let mut entity_fields: std::collections::HashMap<String, Vec<Field>> = std::collections::HashMap::new();
    for decl in &decls {
        if decl.kind == "entity" || decl.kind == "edge" {
            entity_fields.insert(decl.name.clone(), parse_entity_fields(&decl.body));
        }
    }

    // An entity/edge with no `ref` fields (besides `identifiers`) has
    // nothing to configure — its ESpec is just `bool`, so it doesn't need
    // a manufactured `type XSpec = bool;` alias.
    let mut trivial_specs: std::collections::HashSet<String> = std::collections::HashSet::new();
    for decl in &decls {
        if decl.kind == "entity" || decl.kind == "edge" {
            let fields = &entity_fields[&decl.name];
            let has_ref_fields = fields.iter().any(|f| f.is_ref && f.name != "identifiers");
            if !has_ref_fields {
                trivial_specs.insert(decl.name.clone());
            }
        }
    }

    // Which entities/edges implement `Identifiable`: directly (their own
    // `identifiers` field), or by delegation through a `inherit ref`
    // (non-`via`) field whose target is itself `Identifiable`. Delegation
    // is transitive (A -> B -> C) and order-independent (an inherit-ref
    // target may be declared later in the schema, or several links away),
    // so this is a fixed-point computation over the whole schema rather
    // than a single pass: keep adding entities whose inherit-ref target
    // just became known-`Identifiable` until a full pass adds nothing new.
    let mut identifiable_entities: std::collections::HashSet<String> = std::collections::HashSet::new();
    for decl in &decls {
        if decl.kind == "entity" || decl.kind == "edge" {
            if entity_fields[&decl.name].iter().any(|f| f.name == "identifiers") {
                identifiable_entities.insert(decl.name.clone());
            }
        }
    }
    loop {
        let mut changed = false;
        for decl in &decls {
            if decl.kind != "entity" && decl.kind != "edge" { continue; }
            if identifiable_entities.contains(&decl.name) { continue; }
            let delegates = entity_fields[&decl.name].iter().any(|f| {
                f.is_inherit && f.is_ref && f.via_edge.is_none() && identifiable_entities.contains(&f.core)
            });
            if delegates {
                identifiable_entities.insert(decl.name.clone());
                changed = true;
            }
        }
        if !changed { break; }
    }

    let mut wrapper_specs: std::collections::HashMap<String, (String, String, String)> = std::collections::HashMap::new();

    let mut output = String::new();
    for decl in &decls {
        let code = match decl.kind.as_str() {
            "entity" | "edge" => generate_entity(&decl.name, &decl.meta, &decl.body, &trivial_specs, &identifiable_entities, &mut wrapper_specs),
            "type" => generate_types(&decl.name, &decl.meta, &decl.body),
            _ => unreachable!(),
        };
        output.push_str(&code);
        output.push('\n');
    }

    output
}