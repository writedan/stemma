/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

/// # Declarations
///
/// What follows is nothing more than a run of `type`, `entity`, and
/// `edge` declarations, given one after another.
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
/// Every one of the three kinds may be preceded by a doc comment
/// (`///`), which is thereby taken as its `description` — and this,
/// rather than the meta block below, is the preferred manner of
/// furnishing one — and by an optional `(key = "value", flag, ...)`
/// block trailing the name, for whatever else wants saying (at present:
/// `display`, and the bare `exhaustive` flag, the latter permitted on
/// `type` alone). Where a `description` is set explicitly in such a
/// block, it is to prevail over any doc comment given on the same item.
///
/// # `type`
///
/// Sets out a vocabulary of variants to be entered into the schema
/// graph. The body is a comma-separated list of variants, of which
/// there are three kinds:
///
/// - `Name` — a bare variant, carrying nothing.
/// - `Name = [field: RustType, ...]` — a struct-style variant, bearing
///   named fields of whatever Rust type one likes (tuples, generics,
///   and so on).
/// - `Name = [RustType, ...]` — a tuple-style variant, bearing one or
///   more unnamed fields taken in order. A variant's fields are to be
///   uniformly named or uniformly positional; to mingle the two within
///   one variant (`[a: A, B]`) is a hard panic at generation time,
///   there being no principled way of telling whether the bare entry
///   was meant as a name or a type.
/// - `Name { ... }` — a group variant: a nested vocabulary, entered
///   into the schema graph as a child type (and this recursively, to
///   whatever depth is wanted).
///
/// A variant may carry its own doc comment or `(meta)` block, exactly
/// as a top-level declaration may.
///
/// Unless marked `(exhaustive)`, every generated type is given an
/// automatic catch-all `Other` variant in the schema graph, against
/// those values for which the vocabulary as yet has no named place.
///
/// # `entity` and `edge`
///
/// Both describe a node of the schema graph, together with its fields,
/// and both are generated in exactly the same manner. `edge` exists
/// solely to tell a reader "this is here to annotate a connection
/// between two things, and is not meant to be looked up on its own
/// account" (compare `Relationship` against an `EventRole`-style edge
/// in the domain model, for the distinction this is meant to draw).
/// The body is a comma-separated list of `name: Type [modifiers]`
/// fields:
///
/// | DSL                          | Meaning                              |
/// |-------------------------------|---------------------------------------|
/// | `field: Type`                 | required, single-valued               |
/// | `field: Type opt`             | optional, single-valued                |
/// | `field: Type ref`             | required, resolvable reference         |
/// | `field: Type ref opt`         | optional, resolvable reference          |
/// | `field: [Type]`               | required, multi-valued (non-empty)     |
/// | `field: [Type] opt`           | optional, multi-valued                 |
/// | `field: [Type] ref`           | required, resolvable multi-reference    |
/// | `field: [Type] ref opt`       | optional, resolvable multi-reference    |
/// | `field: Type via Edge`        | resolvable reference, annotated by an edge |
/// | `field: Type via Edge opt`    | as above, optional                     |
/// | `field: [Type] via Edge`      | resolvable multi-reference via an edge  |
/// | `field: [Type] via Edge opt`  | as above, optional                     |
///
/// `identifiers` is granted no special standing — it goes into the
/// schema graph exactly as any other field would, and nothing here
/// treats it otherwise.
///
/// `inherit` marks a `ref` field as invariably loaded, i.e. required.
/// Its one remaining effect is upon the Cypher emitted: an `inherit
/// ref` field yields an `INHERITS_FROM` relationship, where an
/// ordinary field would yield `HAS_FIELD`.
///
/// `via EdgeName` signifies that a field is not a plain reference to
/// `Type`, but a reference to `Type` *by way of* `EdgeName` — which
/// carries whatever is true of that particular connection (a role, a
/// date, and so forth), and has no standing of its own in the
/// vocabulary. `via` carries `ref` with it; one writes `field: Type
/// via Edge`, never `field: Type ref via Edge`. Should two
/// structurally distinct `via` fields of the same name collide
/// elsewhere in the schema, this is a hard panic at generation time,
/// and no mere defect to be silently absorbed.
///
/// Where the thing being modelled has a standing of its own —
/// something worth citing a source for, or referring to independently,
/// rather than metadata confined to a single connection — it is better
/// made a plain entity, and referred to by an ordinary (non-`via`)
/// `ref` field from each side (`Relationship`, within the domain
/// model, furnishes the worked example).
///
/// # Cypher Output
///
/// Upon invocation, `scheme!` yields a `String` holding a run of
/// Cypher queries, sufficient to populate a graph database with the
/// schema vocabulary. What comes out is divided into six parts:
///
/// 1. **Scalar definitions** — `:SchemeScalar` nodes for the primitive
///    types.
/// 2. **Entity skeletons** — `:SchemeEntity` nodes, one for each
///    `entity` and `edge` declared.
/// 3. **Type skeletons** — `:SchemeType` nodes, one for each `type`
///    declared and for its variants.
/// 4. **Type hierarchy** — `HAS_TYPE` relationships, joining parent
///    types to their child variants.
/// 5. **Payload fields** — `HAS_FIELD` relationships, from
///    payload-bearing variants to whatever `SchemeScalar` or
///    `SchemeEntity` they target.
/// 6. **Entity fields** — `HAS_FIELD` and `INHERITS_FROM`
///    relationships, from entities to their field targets and to
///    whatever they inherit from.
///
/// The Cypher thus produced is meant to be run against a fresh graph,
/// or else idempotently, by way of `MERGE`, against one already
/// populated — either way it stands as the complete schema vocabulary
/// of the Stemma domain model.
///
/// # Scalars
///
/// A field's target resolves, in this order: first to a declared
/// `entity`/`edge`, failing that to a declared `type`, and failing
/// both, to a scalar. No whitelist of admissible scalar Rust types is
/// kept anywhere for this purpose: whatsoever is not among the names
/// declared as `entity`, `edge`, or `type` within the same `scheme!`
/// block is taken to be a scalar, and that is the end of the matter. A
/// `SchemeScalar` node is known by its `format` alone — scalars,
/// unlike entities and types, carry no separate `name`.
/// `scalar_format` merely regularises a small number of types whose
/// Rust spelling is not itself the interesting format (`Vec<u8>`
/// becomes `"bytes"`, `LanguageTag` becomes `"bcp47"`, `DateRepr`
/// becomes `"date"`, and so on); every other type — every numeric Rust
/// type (`u64`, `i32`, `f64`, ...) included, and arbitrary composites
/// such as `(usize, usize)` besides — keeps its own literal Rust
/// spelling as its format, so that `u8` and `i64` remain distinct
/// rather than being lumped as one generic `"integer"`. To add some
/// type to `scalar_format`'s list is an improvement one may make at
/// leisure; it is never required to avert a panic.
#[macro_export]
#[doc(hidden)]
macro_rules! scheme {
    ($($body:tt)*) => {{
        scheme_generator!([$($body)*]);
        SCHEME_CYPHER
    }};
}

/// A convenience for declaring a single, standalone `entity` outside
/// of a `scheme!` block. Better, where it can be managed, to fold
/// one's entities into a single `scheme!` call — see its documentation
/// above — since each separate use of this macro still pays for its
/// own full `crabtime` invocation.
#[macro_export]
#[doc(hidden)]
macro_rules! entity {
    ($name:ident $(($($meta:tt)*))? { $($body:tt)* }) => {
        scheme!( entity $name $(($($meta)*))? { $($body)* } )
    };
}

/// The same, but for a standalone `edge`. The caveat as to cost given
/// under `entity!` applies here without alteration.
#[macro_export]
#[doc(hidden)]
macro_rules! edge {
    ($name:ident $(($($meta:tt)*))? { $($body:tt)* }) => {
        scheme!( edge $name $(($($meta)*))? { $($body)* } )
    };
}

/// The same again, for a standalone `type`. The same caveat holds.
#[macro_export]
#[doc(hidden)]
macro_rules! types {
    ($name:ident $(($($meta:tt)*))? { $($body:tt)* }) => {
        scheme!( type $name $(($($meta)*))? { $($body)* } )
    };
}

#[macro_export]
#[doc(hidden)]
#[crabtime::function]
fn scheme_generator(pattern!([$($body:tt)*]): _) -> String {

    // =========================================================================
    // Tokenisation
    // =========================================================================

    // `stringify!` flattens everything down to whitespace-separated text,
    // and so the first order of business is to recover genuine tokens out
    // of it. Punctuation (`< > [ ] ( ) { } , : = #`) is always split off
    // into its own token, whatever whitespace surrounds it; string
    // literals — plain `"..."`, and the raw `r#"..."#` form that
    // `stringify!` sometimes resorts to for text holding an em dash or a
    // backtick — are kept whole, as one token apiece. Splitting off
    // punctuation this way spares everything further down the need to
    // reckon with however `stringify!` happened to space things.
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

            // `r`, `r#"..."#`, `r##"..."##`, and the like. This is only
            // to fire at a token boundary (so it does not misfire
            // mid-identifier, as with `region`), and only where the
            // hashes give way to `"` rather than a letter (so as not to
            // trample a raw identifier such as `r#type`, dealt with
            // below). It is folded down into a plain `"..."` token, so
            // that nothing further on need know raw strings exist at
            // all.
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
        // separate tokens — `r`, `#`, `type` — and these are merged back
        // into one, here.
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

    /// Escapes text so that it may be embedded within a generated Rust
    /// string literal. This is wanted because `scheme_generator`'s
    /// return value is spliced back in as Rust source: the Cypher it
    /// produces must itself be wrapped up as a Rust string constant, and
    /// whatever is inside that string — quotes, backslashes, literal
    /// newlines carried over from a multi-line doc comment — wants
    /// escaping for that outer Rust literal, and not merely for
    /// Cypher's sake.
    fn escape_str(s: &str) -> String {
        s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")
    }

    /// Escapes text for embedding within a Cypher string literal.
    /// Cypher's strings are double-quoted, so it is backslashes and
    /// double quotes alone that want escaping.
    fn escape_cypher_str(s: &str) -> String {
        s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', " ")
    }

    /// Renders a Rust string as a Cypher string literal — or, should it
    /// be empty, as `null`.
    fn cypher_string_literal(s: &str) -> String {
        if s.is_empty() {
            "null".to_string()
        } else {
            format!("\"{}\"", escape_cypher_str(s))
        }
    }

    /// Turns a Rust field identifier — `snake_case`, and now and again
    /// `r#`-prefixed where it collides with a keyword, as `r#type` does
    /// — into the `camelCase` form that Serde actually puts on the wire
    /// under `#[serde(rename_all = "camelCase")]`. It is applied
    /// wherever a field's name goes into the schema graph, so that the
    /// graph carries the same names a consumer of the serialized data
    /// would see, and not the bare Rust identifier underneath.
    fn to_camel_case(s: &str) -> String {
        let base = s.strip_prefix("r#").unwrap_or(s);
        let mut result = String::with_capacity(base.len());
        for (i, part) in base.split('_').enumerate() {
            if part.is_empty() {
                continue;
            }
            if i == 0 {
                result.push_str(&part.to_lowercase());
            } else {
                let mut chars = part.chars();
                if let Some(first) = chars.next() {
                    result.extend(first.to_uppercase());
                    result.push_str(chars.as_str());
                }
            }
        }
        result
    }

    /// Where `tokens[*i]` amounts to one or more `#[doc = "..."]`
    /// attributes — the shape `stringify!` gives to `///` comments —
    /// this consumes them and hands back their text, joined by `\n`;
    /// otherwise it leaves `*i` as it found it.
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

    /// Taking it for granted that `tokens[*i] == open`, this reads
    /// through to the matching `close` (keeping count of nesting along
    /// the way), and hands back everything in between, leaving `*i`
    /// sitting just past `close`.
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

    /// Parses `key = "value", flag, ...`; a bare `flag`, lacking any
    /// `=`, comes out as `(flag, "true")`.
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

    /// A doc comment furnishes `description`; where an explicit `(meta)`
    /// block sets that same key, the latter is to win out.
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

    /// Cuts the whole body of a `scheme!` invocation into its individual
    /// `type`/`entity`/`edge` declarations, each of which may be
    /// preceded by a doc comment.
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

    // =========================================================================
    // Entity/edge field parsing
    // =========================================================================

    #[derive(Debug, Clone)]
    struct Field {
        name: String,
        /// For an ordinary field, this is simply the field's type. For a
        /// `via` field, it is the *target's* type instead — `via` does
        /// not push this aside, but sets a second type (`via_edge`)
        /// beside it.
        core: String,
        is_vec: bool,
        is_ref: bool,
        is_opt: bool,
        is_inherit: bool,
        via_edge: Option<String>,
        /// This field's own doc comment, where it has one — the
        /// `/// ...` sitting directly above it in the entity/edge body.
        description: Option<String>,
    }

    /// Parses an entity/edge body already broken into tokens: a
    /// comma-separated run of `name: [Type] modifiers` fields, the
    /// modifiers on offer being `ref`, `opt`, `inherit`, and `via
    /// EdgeName`. `via` carries `ref` along with it, whether or not
    /// `ref` is also written out.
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

    // =========================================================================
    // `type` variant parsing
    // =========================================================================

    #[derive(Debug, Clone)]
    enum VariantFields {
        Unit,
        /// Payload fields in struct style: `(field name, type)` pairs.
        Struct(Vec<(String, String)>),
        /// Payload fields in tuple style: bare types, taken in order.
        Tuple(Vec<String>),
    }

    #[derive(Debug, Clone)]
    enum VariantInfo {
        Variant {
            name: String,
            meta: Vec<(String, String)>,
            fields: VariantFields,
        },
        Group {
            name: String,
            meta: Vec<(String, String)>,
            children: Vec<VariantInfo>,
        },
    }

    /// Takes a variant's field list, already stripped of its enclosing
    /// `[...]`, and splits it into top-level comma-separated groups
    /// (mindful of `<...>` nesting), then sorts each group as `name:
    /// Type` (struct-style) or bare `Type` (tuple-style). To mix the two
    /// within a single variant is a hard panic, as `scheme!`'s grammar
    /// requires.
    fn parse_variant_field_list(tokens: &[String], variant_name: &str) -> VariantFields {
        let mut groups: Vec<Vec<String>> = Vec::new();
        let mut current: Vec<String> = Vec::new();
        let mut depth = 0usize;
        for t in tokens {
            match t.as_str() {
                "<" | "(" | "[" => { depth += 1; current.push(t.clone()); }
                ">" | ")" | "]" => { if depth > 0 { depth -= 1; } current.push(t.clone()); }
                "," if depth == 0 => {
                    if !current.is_empty() { groups.push(std::mem::take(&mut current)); }
                }
                _ => current.push(t.clone()),
            }
        }
        if !current.is_empty() { groups.push(current); }

        let mut struct_fields = Vec::new();
        let mut tuple_fields = Vec::new();
        for g in &groups {
            if g.len() > 1 && g[1] == ":" {
                struct_fields.push((g[0].clone(), g[2..].join("")));
            } else {
                tuple_fields.push(g.join(""));
            }
        }

        match (struct_fields.is_empty(), tuple_fields.is_empty()) {
            (false, false) => panic!(
                "scheme!: variant `{variant_name}` mingles named and positional \
                 fields within a single field list — a variant's field list \
                 must be uniformly named or uniformly positional"
            ),
            (false, true) => VariantFields::Struct(struct_fields),
            _ => VariantFields::Tuple(tuple_fields),
        }
    }

    /// Parses the body of a `type` block into its variants — bare
    /// (`Name`), payload-carrying (`Name = [...]`), or a nested group
    /// (`Name { ... }`); the full grammar is set out above, under
    /// `scheme!`.
    fn parse_variant_list(tokens: &[String]) -> Vec<VariantInfo> {
        let mut variants = Vec::new();
        let mut i = 0;
        while i < tokens.len() {
            if tokens[i] == "," { i += 1; continue; }
            let doc = consume_doc_comments(tokens, &mut i);
            if i >= tokens.len() { break; }
            if tokens[i] == "," { i += 1; continue; }

            let name = tokens[i].clone();
            i += 1;

            let mut explicit_meta = Vec::new();
            if i < tokens.len() && tokens[i] == "(" {
                let meta_tokens = collect_balanced(tokens, &mut i, "(", ")");
                explicit_meta = parse_meta_tokens(&meta_tokens);
            }
            let meta = merge_description(doc, explicit_meta);

            if i < tokens.len() && tokens[i] == "{" {
                let body = collect_balanced(tokens, &mut i, "{", "}");
                let children = parse_variant_list(&body);
                variants.push(VariantInfo::Group { name, meta, children });
            } else if i < tokens.len() && tokens[i] == "=" {
                i += 1;
                let field_tokens = collect_balanced(tokens, &mut i, "[", "]");
                let fields = parse_variant_field_list(&field_tokens, &name);
                variants.push(VariantInfo::Variant { name, meta, fields });
            } else {
                variants.push(VariantInfo::Variant { name, meta, fields: VariantFields::Unit });
            }
        }
        variants
    }

    // =========================================================================
    // Cypher-specific helpers
    // =========================================================================

    /// A small handful of scalar types are, by their literal Rust names,
    /// established and curated enough to be worth a stable `name` in
    /// the schema graph — matching the nodes already seeded in section
    /// 1 — rather than being handled as some unrecognised type met with
    /// by chance. Gives back `(name, format)`. The names follow the
    /// same PascalCase convention as `SchemeEntity`/`SchemeType` names
    /// do — which is to say, the declared Rust identifier, verbatim —
    /// rather than the camelCase kept for *field* names by
    /// `to_camel_case`: for most of these the name simply *is* the Rust
    /// type's name (`String`, `LanguageTag`, `DateRepr`, `Timestamp`);
    /// `Vec<u8>` and `Uri<String>` are given the PascalCase names
    /// `Bytes` and `Uri` instead, their generic Rust spelling being no
    /// use as a graph identifier as it stands.
    ///
    /// Left out on purpose: `u64`, `usize`, `i64`, `i32`, `u32`, `u8`,
    /// `f64`, `f32`. An earlier draft of this macro swept every integer
    /// type into one generic `"integer"` scalar, and every float into
    /// `"decimal"` — which erases just the distinction a reader of the
    /// schema graph would want kept (a `u8` is not the same thing as an
    /// `i64`, whatever the graph might otherwise suggest). These types,
    /// and anything else this list does not name, fall instead to
    /// `FieldTarget::AnonymousScalar` — see the doc comment given
    /// there.
    fn known_scalar(type_name: &str) -> Option<(&'static str, &'static str)> {
        match type_name {
            "String" => Some(("string", "string")),
            "Vec<u8>" => Some(("bytes", "bytes")),
            "Uri<String>" => Some(("uri", "uri")),
            "LanguageTag" => Some(("LanguageTag", "bcp47")),
            "DateRepr" => Some(("date", "date")),
            "Timestamp" => Some(("timestamp", "epoch")),
            _ => None,
        }
    }


    /// What a field's type actually comes to, once resolved, in the
    /// schema graph.
    #[derive(Clone, PartialEq, Eq)]
    enum FieldTarget {
        /// A declared `entity`/`edge` or `type`. This already exists,
        /// courtesy of the bulk skeleton passes, and so is MATCHed by
        /// its declared `name` rather than created afresh.
        Graph { kind: &'static str, name: String },
        /// One of the small, canonical set of scalar types that
        /// `known_scalar` recognises. MERGEd on both `name` and
        /// `format` together, so that it lands on the very node the
        /// section-1 seed already put down.
        NamedScalar { name: String, format: String },
        /// Any other type whatsoever — declared nowhere in the schema,
        /// and none of the canonical scalars either (a bare numeric
        /// type, a tuple such as `(usize, usize)`, some bespoke
        /// newtype). MERGEd the first time it turns up, and only then,
        /// carrying *no* `name` at all — `format` alone, set to the
        /// type's own literal text — so that a type nobody troubled to
        /// curate can never pass itself off as one that was.
        AnonymousScalar { format: String },
    }

    impl FieldTarget {
        /// Resolves a type name down to what it actually points at: a
        /// declared entity or edge, a declared type, a canonical
        /// scalar, or, failing every one of those, an anonymous one.
        fn resolve(
            type_name: &str,
            entity_names: &std::collections::HashSet<String>,
            type_names: &std::collections::HashSet<String>,
        ) -> FieldTarget {
            if entity_names.contains(type_name) {
                FieldTarget::Graph { kind: "SchemeEntity", name: type_name.to_string() }
            } else if type_names.contains(type_name) {
                FieldTarget::Graph { kind: "SchemeType", name: type_name.to_string() }
            } else if let Some((name, format)) = known_scalar(type_name) {
                FieldTarget::NamedScalar { name: name.to_string(), format: format.to_string() }
            } else {
                FieldTarget::AnonymousScalar { format: type_name.to_string() }
            }
        }

        fn is_scalar(&self) -> bool {
            !matches!(self, FieldTarget::Graph { .. })
        }

        /// The `(var:Kind {name:"...", scheme:1})` fragment used when
        /// this target is folded into a larger MATCH clause, comma-joined
        /// alongside other graph targets. Meaningful only for `Graph`.
        fn pattern(&self, var: &str) -> String {
            match self {
                FieldTarget::Graph { kind, name } => format!(
                    "({var}:{kind} {{name:\"{}\", scheme:1}})",
                    escape_cypher_str(name)
                ),
                _ => unreachable!("only Graph targets are folded into a combined MATCH pattern"),
            }
        }

        /// This target's own MERGE line, standing alone. Meaningful
        /// only for the two scalar variants.
        fn merge_line(&self, var: &str) -> String {
            match self {
                FieldTarget::NamedScalar { name, format } => format!(
                    "MERGE ({var}:SchemeScalar {{scheme:1, name:\"{}\", format:\"{}\"}})\n",
                    escape_cypher_str(name),
                    escape_cypher_str(format)
                ),
                FieldTarget::AnonymousScalar { format } => format!(
                    "MERGE ({var}:SchemeScalar {{scheme:1, format:\"{}\"}})\n",
                    escape_cypher_str(format)
                ),
                FieldTarget::Graph { .. } => unreachable!("Graph targets are MATCHed, not MERGEd"),
            }
        }

        /// This target's own MATCH line, standing alone — as against
        /// `pattern`, a bare fragment meant for a combined clause.
        /// Meaningful only for `Graph`.
        fn match_line(&self, var: &str) -> String {
            match self {
                FieldTarget::Graph { kind, name } => format!(
                    "MATCH ({var}:{kind} {{name:\"{}\", scheme:1}})\n",
                    escape_cypher_str(name)
                ),
                _ => unreachable!("only Graph targets get a standalone MATCH line"),
            }
        }
    }

    /// Turns a field's cardinality and optionality into Cypher
    /// properties. Cardinality is taken as a plain argument, rather
    /// than read directly off `Field::is_vec`, since a few fields
    /// resolve to an effective cardinality other than what their DSL
    /// spelling would suggest — witness the `[u8]` handling within
    /// `generate_entity_cypher`. Gives back `(cardinality_str,
    /// optional_bool)`.
    fn field_cardinality(is_vec: bool, is_opt: bool) -> (&'static str, bool) {
        let cardinality = if is_vec { "many" } else { "one" };
        (cardinality, is_opt)
    }

    // =========================================================================
    // Cypher generation for entity / edge declarations
    // =========================================================================
    /// Generates the Cypher for a single `entity` or `edge`
    /// declaration's *fields*. The node itself is not made here — every
    /// entity/edge skeleton is made once only, in bulk, under the
    /// "Entity skeletons" heading of the main orchestration below —
    /// what this function gives back is only the field-relationship
    /// queries hanging off that node:
    ///
    /// ```cypher
    /// // Name
    ///
    /// MATCH (owner:SchemeEntity {name:"Name", scheme:1}), (tgt0:SchemeType {name:"TypeName", scheme:1}), ...
    /// MERGE (owner)-[:HAS_FIELD {name:"field", cardinality:"one", optional:false}]->(tgt0)
    /// MERGE (owner)-[:INHERITS_FROM {name:"parent"}]->(tgt1)
    /// ...;
    /// ```
    ///
    /// `MERGE` is used throughout in preference to `CREATE`, so that
    /// running the seed script a second time against a database
    /// already carrying the schema is harmless, rather than
    /// duplicating every node and relationship afresh each time.
    fn generate_entity_cypher(
        name: &str,
        _meta: &[(String, String)],
        body: &[String],
        entity_names: &std::collections::HashSet<String>,
        type_names: &std::collections::HashSet<String>,
        via_targets: &mut std::collections::HashMap<String, String>
    ) -> String {
        let fields = parse_entity_fields(body);

        let mut output = String::new();

        // The entity node is already made, once, in bulk, by the
        // "Entity skeletons" UNWIND further down — it is left uncreated
        // here on purpose, since to do otherwise would duplicate it, and,
        // by way of the by-name MATCH clause below, would fan every
        // relationship touching it out across both copies.
        output.push_str(&format!("// {}\n\n", name));

        if fields.is_empty() {
            return output;
        }

        // Every field resolves to a `FieldTarget` (its doc comment says
        // more) — a graph node MATCHed by its declared `name`, a
        // canonical scalar MERGEd as needed on `name` and `format`
        // together so as to land on the node section 1 already seeded,
        // or an anonymous scalar MERGEd as needed on `format` alone.
        let mut targets: Vec<(String, FieldTarget)> = Vec::new();
        let mut scalar_counter = 0usize;
        let mut graph_counter = 0usize;

        fn get_or_add_target(
            targets: &mut Vec<(String, FieldTarget)>,
            target: FieldTarget,
            scalar_counter: &mut usize,
            graph_counter: &mut usize,
        ) -> String {
            if let Some((var, _)) = targets.iter().find(|(_, t)| t == &target) {
                return var.clone();
            }
            let var = if target.is_scalar() {
                let v = format!("scalar{}", *scalar_counter);
                *scalar_counter += 1;
                v
            } else {
                let v = format!("tgt{}", *graph_counter);
                *graph_counter += 1;
                v
            };
            targets.push((var.clone(), target));
            var
        }

        fn resolve_graph_kind(
            type_name: &str,
            entity_names: &std::collections::HashSet<String>,
            type_names: &std::collections::HashSet<String>,
            context: &str,
        ) -> &'static str {
            if entity_names.contains(type_name) {
                "SchemeEntity"
            } else if type_names.contains(type_name) {
                "SchemeType"
            } else {
                panic!(
                    "scheme!: {context} of type `{type_name}` does not resolve to any \
                     declared entity, edge, or type. A `ref`/`via` field is a genuine \
                     graph reference, so its target must be something actually \
                     declared with `entity`, `edge`, or `type` — not a bare scalar."
                );
            }
        }

        // Resolve every field's own target, and (where present) its
        // via-edge target, in a single pass — recording each field's
        // resolved variable name(s), and its *effective* cardinality, so
        // the relationship clauses below use exactly what was just
        // MERGEd/MATCHed, with no risk of the steps drifting out of sync.
        struct Resolved<'a> {
            field: &'a Field,
            var_name: String,
            edge_var: Option<String>,
            /// Whether this field is truly many-valued within the schema
            /// graph. Ordinarily this is nothing more than
            /// `field.is_vec`, save for the one documented exception
            /// below: a `[u8]` field is a single blob of bytes, not a
            /// many-valued run of individual byte scalars, whatever the
            /// DSL's spelling might suggest.
            is_many: bool,
            /// The resolved name of `field`'s core type (e.g. `"Event"`),
            /// when it names a graph entity/type. Only used by via fields,
            /// to check `HAS_TARGET` consistency across every place the
            /// same edge entity is used.
            target_name: Option<String>,
        }

        let mut resolved: Vec<Resolved> = Vec::new();

        for field in &fields {
            // A `[u8]` field — a byte array, that is, a blob — is not a
            // many-valued field of individual `u8` scalars; it is a
            // single value, precisely as though it had been written
            // `Vec<u8>` outright (which resolves, via `known_scalar`, to
            // this very same canonical `bytes` scalar). Both spellings
            // are made to fall onto the one `bytes` `SchemeScalar` node,
            // cardinality `"one"`, rather than letting `[u8]` alone
            // produce some many-valued relationship to a generic,
            // uncurated `u8` scalar.
            if !field.is_ref && field.is_vec && field.core == "u8" {
                let (name, format) = known_scalar("Vec<u8>").expect("Vec<u8> is a known_scalar entry");
                let target = FieldTarget::NamedScalar { name: name.to_string(), format: format.to_string() };
                let var_name = get_or_add_target(&mut targets, target, &mut scalar_counter, &mut graph_counter);
                resolved.push(Resolved { field, var_name, edge_var: None, is_many: false, target_name: None });
                continue;
            }

            // What a field targets is decided by what its type text
            // actually names — precisely as with a `type`-variant's
            // payload fields — and not by whether `ref` happens to be
            // written. A great many fields in this schema
            // (`r#type: RelationshipType`, `r#type: EventType`, and so
            // on) name a declared `type` without `ref` at all, since
            // `ref` denotes a reference resolvable by identifier, and
            // these enum values are simply embedded inline — but the
            // graph ought still to record them against the genuine
            // `SchemeType` node for `RelationshipType`, rather than
            // press them into some unrelated scalar. `ref` still governs
            // *how* a true graph reference behaves — `INHERITS_FROM`,
            // via-edges, the strict "resolve or panic" rule below — it
            // no longer decides *whether* a field's type counts as a
            // graph node in the first place.
            let target = FieldTarget::resolve(&field.core, entity_names, type_names);
            if target.is_scalar() && field.is_ref {
                // Marked `ref` in plain terms, yet the type is declared
                // nowhere at all — a genuine error in the schema, and
                // not something to be quietly papered over as a scalar.
                panic!(
                    "scheme!: `ref` field of type `{}` does not resolve to any \
                     declared entity, edge, or type. A `ref`/`via` field is a \
                     genuine graph reference, so its target must be something \
                     actually declared with `entity`, `edge`, or `type` — not a \
                     bare scalar.",
                    field.core
                );
            }

            let target_name = match &target {
                FieldTarget::Graph { name, .. } => Some(name.clone()),
                _ => None
            };

            let var_name = get_or_add_target(&mut targets, target, &mut scalar_counter, &mut graph_counter);

            let edge_var = field.via_edge.as_ref().map(|edge| {
                let kind = resolve_graph_kind(edge, entity_names, type_names, "`via` target");
                let target = FieldTarget::Graph { kind, name: edge.clone() };
                get_or_add_target(&mut targets, target, &mut scalar_counter, &mut graph_counter)
            });

            resolved.push(Resolved { field, var_name, edge_var, is_many: field.is_vec, target_name });
        }

        // Scalars, as they turn up, are MERGEd right here.
        for (var, target) in targets.iter().filter(|(_, t)| t.is_scalar()) {
            output.push_str(&target.merge_line(var));
        }

        // Cypher wants a `WITH` set between a write clause and a read
        // clause following it in the same query — lacking one, the
        // planner cannot tell whether the MATCH below is meant to see
        // what the MERGEs above just laid down. `WITH *` simply carries
        // every scalar variable forward untouched, so that the MERGEs
        // further on may still call on them by name.
        if targets.iter().any(|(_, t)| t.is_scalar()) {
            output.push_str("WITH *\n");
        }

        // The owner, and every graph (entity or type) target besides, is
        // already made in bulk elsewhere, and so each is MATCHed rather
        // than MERGEd.
        let mut match_parts = vec![
            format!("(owner:SchemeEntity {{name:\"{}\", scheme:1}})", escape_cypher_str(name))
        ];
        for (var, target) in targets.iter().filter(|(_, t)| !t.is_scalar()) {
            match_parts.push(target.pattern(var));
        }
        output.push_str("MATCH ");
        output.push_str(&match_parts.join(",\n      "));
        output.push('\n');

        // The MERGE clauses follow, one after another, with no
        // semicolons between them.
        let mut create_clauses: Vec<String> = Vec::new();

        for r in &resolved {
            let field = r.field;
            let (cardinality, optional) = field_cardinality(r.is_many, field.is_opt);
            let opt_str = if optional { "true" } else { "false" };

            if field.is_inherit && field.is_ref && field.via_edge.is_none() {
                // An INHERITS_FROM relationship, this one.
                create_clauses.push(format!(
                    "MERGE (owner)-[:INHERITS_FROM {{name:\"{}\"}}]->({})",
                    escape_cypher_str(&to_camel_case(&field.name)),
                    r.var_name
                ));
            } else if let Some(ref edge_var) = r.edge_var {
                // A `via` field: this points at the edge entity, marked
                // via:true.
                let desc_attr = if let Some(ref desc) = field.description {
                    format!(",\n  description:\"{}\"", escape_cypher_str(desc))
                } else {
                    String::new()
                };

                create_clauses.push(format!(
                    "MERGE (owner)-[:HAS_FIELD {{name:\"{}\", cardinality:\"{}\", optional:{}, via:true{}}}]->({edge_var})",
                    escape_cypher_str(&to_camel_case(&field.name)),
                    cardinality,
                    opt_str,
                    desc_attr
                ));

                // `HAS_TARGET` is intrinsic to the edge entity itself
                // (`EventRole` always targets `Event`), not to any one
                // field that routes through it — so it's checked globally,
                // across every entity/edge declaration in this `scheme!`
                // block, not just within this one.
                let edge_name = field.via_edge.as_ref()
                   .expect("via field always carries a via_edge name");
                let target_name = r.target_name.as_ref()
                   .expect("a via field's core always resolves to a named graph target");

                match via_targets.get(edge_name) {
                   Some(existing) if existing != target_name => panic!(
                       "scheme!: edge `{edge_name}` is used as a `via` target by \
                        multiple fields that disagree on what it points at \
                        (`{existing}` vs `{target_name}`) — an edge's `HAS_TARGET` \
                        is intrinsic to the edge type and must be the same \
                        everywhere it's used"
                   ),
                   Some(_) => {}
                   None => { via_targets.insert(edge_name.clone(), target_name.clone()); }
                }

                create_clauses.push(format!("MERGE ({edge_var})-[:HAS_TARGET]->({})", r.var_name));
            } else {
                // An ordinary HAS_FIELD relationship.
                let desc_attr = if let Some(ref desc) = field.description {
                    format!(",\n  description:\"{}\"", escape_cypher_str(desc))
                } else {
                    String::new()
                };

                create_clauses.push(format!(
                    "MERGE (owner)-[:HAS_FIELD {{name:\"{}\", cardinality:\"{}\", optional:{}{}}}]->({})",
                    escape_cypher_str(&to_camel_case(&field.name)),
                    cardinality,
                    opt_str,
                    desc_attr,
                    r.var_name
                ));
            }
        }

        output.push_str(&create_clauses.join("\n"));
        output.push_str(";\n\n");

        output
    }

    // =========================================================================
    // Cypher generation for `type` declarations
    // =========================================================================

    /// Generates the Cypher for a `type` declaration, and for
    /// everything nested inside it besides.
    fn generate_types_cypher(
        name: &str,
        meta: &[(String, String)],
        body: &[String],
        entity_names: &std::collections::HashSet<String>,
        type_names: &std::collections::HashSet<String>,
    ) -> String {
        let m = meta_map(meta);
        let description = m.get("description").copied().unwrap_or("");
        let exhaustive = m.get("exhaustive").map(|&v| v == "true").unwrap_or(false);
        let type_name = format!("{}Type", name);

        let variants = parse_variant_list(body);
        generate_all_cypher(&type_name, &variants, description, exhaustive, true, entity_names, type_names)
    }

    fn generate_all_cypher(
        type_name: &str,
        variants: &[VariantInfo],
        description: &str,
        exhaustive: bool,
        is_top_level: bool,
        entity_names: &std::collections::HashSet<String>,
        type_names: &std::collections::HashSet<String>,
    ) -> String {
        let mut output = String::new();

        // Nested group types are emitted first, depth-first.
        for v in variants {
            if let VariantInfo::Group { name, meta, children } = v {
                let m = meta_map(meta);
                let child_type_name = format!("{}Type", name);
                let child_desc = m.get("description").unwrap_or(&"");
                let child_exhaustive = m.get("exhaustive").map(|&v| v == "true").unwrap_or(false);

                output.push_str(&generate_all_cypher(
                    &child_type_name, children, child_desc, child_exhaustive, false,
                    entity_names, type_names,
                ));
            }
        }

        // The top-level parent type is already made, once, in bulk, by
        // the "Type skeletons" UNWIND below — it is left uncreated here
        // on purpose, for the same reason as with entity skeletons: to
        // do otherwise would duplicate the node and fan every
        // relationship out across both copies. Nested group types have
        // no such bulk counterpart, and so their skeleton is still
        // emitted here, where it must be.
        if is_top_level {
            output.push_str(&format!("// {}\n\n", type_name));
        } else {
            output.push_str(&format!(
                "// {}\nMERGE (n:SchemeType {{scheme:1, name:\"{}\"}})\nSET n.exhaustive = {}, n.description = {};\n\n",
                type_name,
                escape_cypher_str(type_name),
                exhaustive,
                cypher_string_literal(description)
            ));
        }

        // Each variant follows now, as a child of this type.
        for v in variants {
            match v {
                VariantInfo::Variant { name: vname, meta, fields } => {
                    let m = meta_map(meta);
                    let vdesc = m.get("description").unwrap_or(&"");

                    match fields {
                        VariantFields::Unit => {
                            // A bare variant: nothing more than
                            // HAS_TYPE, back to the parent.
                            output.push_str(&format!(
                                "MATCH (parent:SchemeType {{name:\"{}\", scheme:1}})\n",
                                escape_cypher_str(type_name)
                            ));
                            if !vdesc.is_empty() {
                                output.push_str(&format!(
                                    "MERGE (:SchemeType {{scheme:1, name:\"{}\", description:\"{}\"}})<-[:HAS_TYPE]-(parent);\n\n",
                                    escape_cypher_str(vname),
                                    escape_cypher_str(vdesc)
                                ));
                            } else {
                                output.push_str(&format!(
                                    "MERGE (:SchemeType {{scheme:1, name:\"{}\"}})<-[:HAS_TYPE]-(parent);\n\n",
                                    escape_cypher_str(vname)
                                ));
                            }
                        }
                        VariantFields::Struct(fs) => {
                            // A struct variant, carrying a payload.
                            let mut targets: Vec<(String, FieldTarget)> = Vec::new();
                            let mut scalar_counter = 0usize;
                            let mut graph_counter = 0usize;

                            fn get_or_add_target(
                                targets: &mut Vec<(String, FieldTarget)>,
                                target: FieldTarget,
                                scalar_counter: &mut usize,
                                graph_counter: &mut usize,
                            ) -> String {
                                if let Some((var, _)) = targets.iter().find(|(_, t)| t == &target) {
                                    return var.clone();
                                }
                                let var = if target.is_scalar() {
                                    let v = format!("scalar{}", *scalar_counter);
                                    *scalar_counter += 1;
                                    v
                                } else {
                                    let v = format!("tgt{}", *graph_counter);
                                    *graph_counter += 1;
                                    v
                                };
                                targets.push((var.clone(), target));
                                var
                            }

                            for (_, ftype) in fs {
                                let target = FieldTarget::resolve(ftype, entity_names, type_names);
                                get_or_add_target(&mut targets, target, &mut scalar_counter, &mut graph_counter);
                            }

                            output.push_str(&format!(
                                "MATCH (parent:SchemeType {{name:\"{}\", scheme:1}})\n",
                                escape_cypher_str(type_name)
                            ));
                            // Scalar targets are MERGEd as needed — no
                            // bulk pass pre-creates these — and every
                            // MERGE must come ahead of the MATCHes for
                            // the entity/type targets that follow, since
                            // Cypher wants a `WITH` set between a write
                            // and the read clause that comes after it in
                            // the same query. So the writes are gathered
                            // first, and a single `WITH *` bridges
                            // across into the reads.
                            let has_scalar_targets = targets.iter().any(|(_, t)| t.is_scalar());
                            for (var, target) in targets.iter().filter(|(_, t)| t.is_scalar()) {
                                output.push_str(&target.merge_line(var));
                            }
                            if has_scalar_targets {
                                output.push_str("WITH *\n");
                            }
                            for (var, target) in targets.iter().filter(|(_, t)| !t.is_scalar()) {
                                output.push_str(&target.match_line(var));
                            }

                            let desc_prop = if !vdesc.is_empty() {
                                format!(", description:\"{}\"", escape_cypher_str(vdesc))
                            } else {
                                String::new()
                            };

                            // The first MERGE here is the variant node
                            // itself.
                            output.push_str(&format!(
                                "MERGE (v:SchemeType {{scheme:1, name:\"{}\"{}}})<-[:HAS_TYPE]-(parent)\n",
                                escape_cypher_str(vname),
                                desc_prop
                            ));

                            // The MERGEs that follow give HAS_FIELD for
                            // each struct field, again with no
                            // semicolons between them.
                            for (fname, ftype) in fs {
                                let target = FieldTarget::resolve(ftype, entity_names, type_names);
                                let var_name = targets.iter()
                                    .find(|(_, t)| t == &target)
                                    .map(|(v, _)| v.clone())
                                    .unwrap_or_else(|| "tgt".to_string());

                                output.push_str(&format!(
                                    "MERGE (v)-[:HAS_FIELD {{name:\"{}\", cardinality:\"one\", optional:false}}]->({var_name})\n",
                                    escape_cypher_str(&to_camel_case(fname))
                                ));
                            }
                            // A semicolon only at the very end.
                            output.push_str(";\n\n");
                        }
                        VariantFields::Tuple(ts) => {
                            // A tuple variant — much as the struct case
                            // above, save that fields are taken by
                            // position.
                            let mut targets: Vec<(String, FieldTarget)> = Vec::new();
                            let mut scalar_counter = 0usize;
                            let mut graph_counter = 0usize;

                            fn get_or_add_target(
                                targets: &mut Vec<(String, FieldTarget)>,
                                target: FieldTarget,
                                scalar_counter: &mut usize,
                                graph_counter: &mut usize,
                            ) -> String {
                                if let Some((var, _)) = targets.iter().find(|(_, t)| t == &target) {
                                    return var.clone();
                                }
                                let var = if target.is_scalar() {
                                    let v = format!("scalar{}", *scalar_counter);
                                    *scalar_counter += 1;
                                    v
                                } else {
                                    let v = format!("tgt{}", *graph_counter);
                                    *graph_counter += 1;
                                    v
                                };
                                targets.push((var.clone(), target));
                                var
                            }

                            for ftype in ts {
                                let target = FieldTarget::resolve(ftype, entity_names, type_names);
                                get_or_add_target(&mut targets, target, &mut scalar_counter, &mut graph_counter);
                            }

                            output.push_str(&format!(
                                "MATCH (parent:SchemeType {{name:\"{}\", scheme:1}})\n",
                                escape_cypher_str(type_name)
                            ));
                            // The same write-before-read arrangement as
                            // in the struct branch above: scalar targets
                            // MERGEd first, `WITH *` bridging across, and
                            // then the entity/type targets MATCHed.
                            let has_scalar_targets = targets.iter().any(|(_, t)| t.is_scalar());
                            for (var, target) in targets.iter().filter(|(_, t)| t.is_scalar()) {
                                output.push_str(&target.merge_line(var));
                            }
                            if has_scalar_targets {
                                output.push_str("WITH *\n");
                            }
                            for (var, target) in targets.iter().filter(|(_, t)| !t.is_scalar()) {
                                output.push_str(&target.match_line(var));
                            }

                            let desc_prop = if !vdesc.is_empty() {
                                format!(", description:\"{}\"", escape_cypher_str(vdesc))
                            } else {
                                String::new()
                            };

                            output.push_str(&format!(
                                "MERGE (v:SchemeType {{scheme:1, name:\"{}\"{}}})<-[:HAS_TYPE]-(parent)\n",
                                escape_cypher_str(vname),
                                desc_prop
                            ));

                            for (idx, ftype) in ts.iter().enumerate() {
                                let target = FieldTarget::resolve(ftype, entity_names, type_names);
                                let var_name = targets.iter()
                                    .find(|(_, t)| t == &target)
                                    .map(|(v, _)| v.clone())
                                    .unwrap_or_else(|| "tgt".to_string());

                                output.push_str(&format!(
                                    "MERGE (v)-[:HAS_FIELD {{name:\"{}\", cardinality:\"one\", optional:false}}]->({var_name})\n",
                                    idx
                                ));
                            }
                            output.push_str(";\n\n");
                        }
                    }
                }
                VariantInfo::Group { name: gname, meta, .. } => {
                    let m = meta_map(meta);
                    let gdesc = m.get("description").unwrap_or(&"");
                    let child_type_name = format!("{}Type", gname);

                    output.push_str(&format!(
                        "MATCH (parent:SchemeType {{name:\"{}\", scheme:1}}), (child:SchemeType {{name:\"{}\", scheme:1}})\n",
                        escape_cypher_str(type_name),
                        escape_cypher_str(&child_type_name)
                    ));

                    if !gdesc.is_empty() {
                        output.push_str(&format!(
                            "MERGE (child)<-[:HAS_TYPE {{description:\"{}\"}}]-(parent);\n\n",
                            escape_cypher_str(gdesc)
                        ));
                    } else {
                        output.push_str("MERGE (child)<-[:HAS_TYPE]-(parent);\n\n");
                    }
                }
            }
        }

        // Where the type is not exhaustive, the automatic catch-all
        // `Other` variant is added in below.
        if !exhaustive {
            output.push_str(&format!(
                "MATCH (parent:SchemeType {{name:\"{}\", scheme:1}})\n",
                escape_cypher_str(type_name)
            ));
            output.push_str(
                "MERGE (:SchemeType {scheme:1, name:\"Other\"})<-[:HAS_TYPE]-(parent);\n\n",
            );
        }

        output
    }

    // =========================================================================
    // Scalar definitions
    // =========================================================================

    /// Sets down the static `:SchemeScalar` node definitions for the
    /// primitive formats worth seeding ahead of time — one apiece for
    /// each entry in `known_scalar`, matched on both `name` and
    /// `format` together, so that a field of, say, `DateRepr` MERGEs
    /// onto this very node rather than some disconnected duplicate.
    /// Anonymous, unrecognised scalars are seeded nowhere here, on
    /// purpose: there is no fixed list of these worth keeping in step,
    /// and so each is simply MERGEd as it is met with, keyed by its own
    /// literal type text as `format` alone — see
    /// `FieldTarget::AnonymousScalar`.
    fn emit_scalar_definitions() -> String {
        let mut output = String::new();
        output.push_str("// -----------------------------------------------------------------------------\n");
        output.push_str("// 1. Scalar definitions\n");
        output.push_str("// -----------------------------------------------------------------------------\n");
        output.push_str("UNWIND [\n");
        output.push_str("  {name:\"string\",      format:\"string\"},\n");
        output.push_str("  {name:\"bytes\",       format:\"bytes\"},\n");
        output.push_str("  {name:\"uri\",         format:\"uri\"},\n");
        output.push_str("  {name:\"LanguageTag\", format:\"bcp47\"},\n");
        output.push_str("  {name:\"date\",    format:\"date\"},\n");
        output.push_str("  {name:\"timestamp\",   format:\"epoch\"}\n");
        output.push_str("] AS s\n");
        output.push_str("MERGE (:SchemeScalar {scheme:1, name:s.name, format:s.format});\n\n");
        output
    }

    // =========================================================================
    // Main orchestration
    // =========================================================================

    let raw = stringify!($($body)*);
    let tokens = tokenize(&raw);
    let decls = parse_declarations(&tokens);

    // Entity and type names are gathered here, for lookup as generation
    // proceeds.
    let mut entity_names: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut type_names: std::collections::HashSet<String> = std::collections::HashSet::new();

    for decl in &decls {
        match decl.kind.as_str() {
            "entity" | "edge" => { entity_names.insert(decl.name.clone()); }
            "type" => { type_names.insert(format!("{}Type", decl.name)); }
            _ => {}
        }
    }

    // Nested type names, drawn out from the type declarations, are
    // added in besides.
    for decl in &decls {
        if decl.kind == "type" {
            let variants = parse_variant_list(&decl.body);
            fn collect_group_names(variants: &[VariantInfo], names: &mut std::collections::HashSet<String>) {
                for v in variants {
                    if let VariantInfo::Group { name, children, .. } = v {
                        names.insert(format!("{}Type", name));
                        collect_group_names(children, names);
                    }
                }
            }
            collect_group_names(&variants, &mut type_names);
        }
    }

    // The whole of the Cypher output is assembled from here on.
    let mut cypher = String::new();

    // A header, first.
    cypher.push_str("// =============================================================================\n");
    cypher.push_str("// Auto-generated Cypher schema seed\n");
    cypher.push_str("// =============================================================================\n\n");

    // 1. Scalar definitions
    cypher.push_str(&emit_scalar_definitions());

    // 2. Entity skeletons
    cypher.push_str("// -----------------------------------------------------------------------------\n");
    cypher.push_str("// 2. Entity skeletons\n");
    cypher.push_str("// -----------------------------------------------------------------------------\n");
    let entity_skeletons: Vec<String> = decls.iter()
        .filter(|d| d.kind == "entity" || d.kind == "edge")
        .map(|d| {
            let m = meta_map(&d.meta);
            let desc = m.get("description").copied().unwrap_or("");
            format!(
                "  {{name:\"{}\", description:{}}}",
                escape_cypher_str(&d.name),
                cypher_string_literal(desc)
            )
        })
        .collect();

    if !entity_skeletons.is_empty() {
        cypher.push_str("UNWIND [\n");
        cypher.push_str(&entity_skeletons.join(",\n"));
        cypher.push_str("\n] AS t\n");
        cypher.push_str("MERGE (n:SchemeEntity {scheme:1, name:t.name})\n");
        cypher.push_str("SET n.description = t.description;\n\n");
    }

    // 3. Type skeletons (parent types only, not variants)
    cypher.push_str("// -----------------------------------------------------------------------------\n");
    cypher.push_str("// 3. Type skeletons\n");
    cypher.push_str("// -----------------------------------------------------------------------------\n");
    let type_skeletons: Vec<String> = decls.iter()
        .filter(|d| d.kind == "type")
        .map(|d| {
            let m = meta_map(&d.meta);
            let exhaustive = m.get("exhaustive").map(|&v| v == "true").unwrap_or(false);
            let desc = m.get("description").copied().unwrap_or("");
            format!(
                "  {{name:\"{}Type\", exhaustive:{}, description:{}}}",
                escape_cypher_str(&d.name),
                exhaustive,
                cypher_string_literal(desc)
            )
        })
        .collect();

    if !type_skeletons.is_empty() {
        cypher.push_str("UNWIND [\n");
        cypher.push_str(&type_skeletons.join(",\n"));
        cypher.push_str("\n] AS s\n");
        cypher.push_str("MERGE (n:SchemeType {scheme:1, name:s.name})\n");
        cypher.push_str("SET n.exhaustive = s.exhaustive, n.description = s.description;\n\n");
    }

    // 4. Entity fields and inheritance
    cypher.push_str("// -----------------------------------------------------------------------------\n");
    cypher.push_str("// 4. Entity fields and inheritance\n");
    cypher.push_str("// -----------------------------------------------------------------------------\n");
    let mut via_targets: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for decl in &decls {
        if decl.kind == "entity" || decl.kind == "edge" {
            let code = generate_entity_cypher(&decl.name, &decl.meta, &decl.body, &entity_names, &type_names, &mut via_targets);
            cypher.push_str(&code);
        }
    }

    // 5. Type hierarchies and payload fields
    cypher.push_str("// -----------------------------------------------------------------------------\n");
    cypher.push_str("// 5. Type hierarchies and payload fields\n");
    cypher.push_str("// -----------------------------------------------------------------------------\n");
    for decl in &decls {
        if decl.kind == "type" {
            let code = generate_types_cypher(&decl.name, &decl.meta, &decl.body, &entity_names, &type_names);
            cypher.push_str(&code);
        }
    }

    // `scheme_generator`'s return value is spliced back in as Rust source
    // at the macro's own call site, and the macro crabtime generates
    // will only take an item or a statement there, never a bare
    // expression. So what comes back must be an item — a const
    // declaration — rather than a plain string literal; `scheme!` wraps
    // the call in a block and trails off with the const's name, which is
    // what lets `scheme!(...)` be used as an expression at all, wherever
    // it is called.
    format!(
        "const SCHEME_CYPHER: &str = \"{}\";\n",
        escape_str(&cypher)
    )
}