/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

use crate::*;

//////// ENTITY GENERATION ////////

/// Defines a named genealogical entity as a Rust struct.
///
/// # Field DSL
///
/// Each field is declared as `name: Type [modifiers]` where modifiers are
/// space-separated keywords after the type:
///
/// | DSL                      | Rust type                  |
/// |--------------------------|----------------------------|
/// | `field: Type`            | `Type`                     |
/// | `field: Type opt`        | `Option<Type>`             |
/// | `field: Type ref`        | `Ref<Type>`                |
/// | `field: Type ref opt`    | `Option<Ref<Type>>`        |
/// | `field: [Type]`          | `Vec1<Type>`               |
/// | `field: [Type] opt`      | `Vec<Type>`                |
/// | `field: [Type] ref`      | `Vec1<Ref<Type>>`          |
/// | `field: [Type] ref opt`  | `Vec<Ref<Type>>`           |
///
/// # Example
/// ```ignore
/// entity!(
///     Person (description = "A person in the genealogical graph.") {
///         identifiers: [Identifier] ref,
///         name:        String opt,
///         parents:     [Person] ref opt,
///         birth:       Fact ref opt,
///     }
/// );
/// ```
#[macro_export]
#[doc(hidden)]
macro_rules! entity {
    (
        $name:ident
        $(($($meta:tt)*))?
        {
            $($body:tt)*
        }
    ) => {
        entity_generator!($name, [$($($meta)*)?], [$($body)*]);
    };
}

#[macro_export]
#[doc(hidden)]
#[crabtime::function]
fn entity_generator(pattern!($name:ident, [$($meta:tt)*], [$($body:tt)*]): _) -> String {
    // ── meta helpers ─────────────────────────────────────────────────────────

    fn parse_meta(input: &str) -> Vec<(&'static str, &'static str)> {
        let mut result = Vec::new();
        let input = input.trim();
        if input.is_empty() { return result; }

        let mut parts = Vec::new();
        let mut current = String::new();
        let mut in_quotes = false;

        for ch in input.chars() {
            match ch {
                '"' => { in_quotes = !in_quotes; current.push(ch); }
                ',' if !in_quotes => {
                    if !current.trim().is_empty() { parts.push(current.trim().to_string()); }
                    current.clear();
                }
                _ => { current.push(ch); }
            }
        }
        if !current.trim().is_empty() { parts.push(current.trim().to_string()); }

        for part in parts {
            if let Some(eq_pos) = part.find('=') {
                let key   = part[..eq_pos].trim();
                let value = part[eq_pos + 1..].trim().trim_matches('"');
                result.push((
                    Box::leak(key.to_string().into_boxed_str())   as &'static str,
                    Box::leak(value.to_string().into_boxed_str()) as &'static str,
                ));
            }
        }
        result
    }

    // ── field parsing ─────────────────────────────────────────────────────────

    #[derive(Debug)]
    struct Field {
        name:     String,
        /// The core type name, e.g. `Identifier`, `String`, `LanguageTag`.
        core:     String,
        is_vec:   bool,   // [Type]
        is_ref:   bool,   // ref modifier
        is_opt:   bool,   // opt modifier
        is_flat:  bool,   // flat modifier → #[serde(flatten)]
    }

    impl Field {
        /// Expand to the final Rust type string according to the modifier rules.
        fn rust_type(&self) -> String {
            // ref + flat together means "flatten into parent" — the field is
            // just T, not Ref<T>. The #[serde(flatten)] annotation is handled
            // separately in the struct field generation.
            let inner = if self.is_ref && !self.is_flat {
                format!("Ref<{}>", self.core)
            } else {
                self.core.clone()
            };

            if self.is_vec {
                if self.is_opt {
                    format!("Vec<{inner}>")
                } else {
                    format!("Vec1<{inner}>")
                }
            } else if self.is_opt {
                format!("Option<{inner}>")
            } else {
                inner
            }
        }
    }

    fn parse_fields(input: &str) -> Vec<Field> {
        let mut fields = Vec::new();
        let input = input.trim();
        if input.is_empty() { return fields; }

        // Split on `,` at depth 0, tracking `<>`, `()`, AND `[]` depth so
        // that `[Uri<String>]` is kept as one token and not split on the `,`
        // inside angle brackets.
        let mut tokens: Vec<String> = Vec::new();
        let mut current = String::new();
        let mut angle_depth = 0usize;
        let mut bracket_depth = 0usize;

        for ch in input.chars() {
            match ch {
                '<' | '(' => { angle_depth += 1; current.push(ch); }
                '>' | ')' => { if angle_depth > 0 { angle_depth -= 1; } current.push(ch); }
                '[' => { bracket_depth += 1; current.push(ch); }
                ']' => { if bracket_depth > 0 { bracket_depth -= 1; } current.push(ch); }
                ',' if angle_depth == 0 && bracket_depth == 0 => {
                    let t = current.trim().to_string();
                    if !t.is_empty() { tokens.push(t); }
                    current.clear();
                }
                _ => { current.push(ch); }
            }
        }
        let t = current.trim().to_string();
        if !t.is_empty() { tokens.push(t); }

        for token in tokens {
            let token = token.trim().to_string();
            if token.is_empty() { continue; }

            // Split on first `:` to separate field name from type + modifiers.
            let colon = match token.find(':') {
                Some(c) => c,
                None    => continue,
            };

            let field_name_raw = token[..colon].trim().to_string();
            // stringify! emits `r#type` as `r # type` with spaces.
            // Collapse `r # ident` back into `r#ident`.
            let field_name = if field_name_raw.contains('#') {
                field_name_raw.split_whitespace().collect::<String>()
            } else {
                field_name_raw
            };
            // crabtime stringify! adds spaces around `<` and `>`, turning
            // `Uri<String>` into `Uri < String >`. We need to remove spaces
            // that are adjacent to `<` or `>` but ONLY when they are inside
            // a generic type — not the space between a type and a modifier
            // keyword like `opt` or `ref`. The rule is simple: drop a space
            // if the next non-space char is `<`, or if we just emitted `<`
            // or `>` and the next char is a space followed by a non-`<`/`>`
            // that is part of the type (i.e. we are still inside brackets).
            // Simplest correct approach: remove spaces that are immediately
            // before `<`, immediately after `<`, and immediately before `>`
            // (i.e. ` <`, `< `, ` >`). Leave spaces after `>` alone so that
            // `Uri<String> opt` keeps its space.
            let after_raw  = token[colon + 1..].trim().to_string();
            let after = {
                let bytes = after_raw.as_bytes();
                let mut s = String::with_capacity(after_raw.len());
                let mut i = 0;
                while i < bytes.len() {
                    let c = bytes[i] as char;
                    if c == ' ' {
                        // Drop space if next non-space is `<`
                        let mut j = i + 1;
                        while j < bytes.len() && bytes[j] == b' ' { j += 1; }
                        let next = bytes.get(j).copied().unwrap_or(0) as char;
                        if next == '<' {
                            i += 1;
                            continue;
                        }
                        // Drop space if previous emitted char was `<` or `>`
                        // and next char is `>` (i.e. ` >` inside generics)
                        if next == '>' {
                            i += 1;
                            continue;
                        }
                        s.push(' ');
                    } else if c == '<' {
                        s.push('<');
                        // Skip spaces immediately after `<`
                        i += 1;
                        while i < bytes.len() && bytes[i] == b' ' { i += 1; }
                        continue;
                    } else {
                        s.push(c);
                    }
                    i += 1;
                }
                s
            };

            // `after` looks like one of:
            //   `[Identifier] ref opt`    →  vec, ref, opt
            //   `[Uri<String>] opt`       →  vec, opt  (angle brackets preserved)
            //   `Uri<String> opt`         →  opt
            //   `Person ref opt`          →  ref, opt
            //   `String`                  →  plain
            //
            // We need to extract:
            //   1. Whether it starts with `[...]` (vec syntax)
            //   2. The core type (preserving `<...>` generics)
            //   3. The modifiers (`ref`, `opt`) that follow
            //
            // Strategy: scan char-by-char to extract the type token (which
            // may contain `<...>` at any depth), then split the remainder on
            // whitespace for modifiers.

            let after_chars: Vec<char> = after.chars().collect();
            let mut i = 0;

            // Detect and consume `[...]` vec wrapper
            let (is_vec, core) = if after_chars.get(0) == Some(&'[') {
                // Find the matching `]` respecting nested `<>`
                i += 1; // skip opening `[`
                let mut depth = 0usize;
                let mut inner = String::new();
                while i < after_chars.len() {
                    match after_chars[i] {
                        '<' => { depth += 1; inner.push('<'); }
                        '>' => { if depth > 0 { depth -= 1; } inner.push('>'); }
                        ']' if depth == 0 => { i += 1; break; }
                        c => { inner.push(c); }
                    }
                    i += 1;
                }
                let core = inner.split_whitespace().collect::<Vec<_>>().join("");
                (true, core)
            } else {
                // Non-vec: consume chars until whitespace, respecting `<>` depth
                let mut depth = 0usize;
                let mut type_str = String::new();
                while i < after_chars.len() {
                    match after_chars[i] {
                        '<' => { depth += 1; type_str.push('<'); }
                        '>' => { if depth > 0 { depth -= 1; } type_str.push('>'); }
                        c if c.is_whitespace() && depth == 0 => { i += 1; break; }
                        c => { type_str.push(c); }
                    }
                    i += 1;
                }
                let core = type_str.split_whitespace().collect::<Vec<_>>().join("");
                (false, core)
            };

            // Remainder after the type token contains the modifiers
            let remainder: String = after_chars[i..].iter().collect();
            let modifiers: Vec<&str> = remainder.split_whitespace().collect();

            let is_ref = modifiers.contains(&"ref");
            let is_opt = modifiers.contains(&"opt");

            let is_flat = modifiers.contains(&"flat");
            fields.push(Field { name: field_name, core, is_vec, is_ref, is_opt, is_flat });
        }

        fields
    }

    // ── code generation ───────────────────────────────────────────────────────

    let name     = stringify!($name);
    let meta_str = stringify!($($meta)*);
    let body_str = stringify!($($body)*);

    let meta   = parse_meta(meta_str);
    let fields = parse_fields(body_str);

    let meta_map: std::collections::HashMap<&str, &str> = meta.into_iter().collect();
    let description = meta_map.get("description").unwrap_or(&"");

    // ── struct field declarations ─────────────────────────────────────────────

    let struct_fields_str = fields.iter()
        .map(|f| {
            let flatten = if f.is_flat { "    #[serde(flatten)]\n" } else { "" };
            format!("{flatten}    pub {}: {}", f.name, f.rust_type())
        })
        .collect::<Vec<_>>()
        .join(",\n");

    // ── Identifiable impl ─────────────────────────────────────────────────────────
    //
    // An entity is Identifiable if:
    //   (a) it has its own `identifiers` field, OR
    //   (b) it has a `flat ref` field whose type is itself Identifiable
    //       (i.e. the chain terminates at a struct with `identifiers`).
    // In case (b) we delegate to that field.

    let has_own_identifiers = fields.iter().any(|f| f.name == "identifiers");

    // Find the first flat-ref field (if any). There should be at most one per
    // entity given the semantics, but we take the first as the delegate.
    let flat_ref_field = fields.iter().find(|f| f.is_flat && f.is_ref);

    let identifiable_impl = if has_own_identifiers {
        format!(
    r#"
    impl Identifiable for {name} {{
        fn identifiers(&self) -> &[Ref<Identifier>] {{
            self.identifiers.as_slice()
        }}
    }}
    "#
        )
    } else if let Some(delegate) = flat_ref_field {
        let field_name = &delegate.name;
        format!(
    r#"
    impl Identifiable for {name} {{
        fn identifiers(&self) -> &[Ref<Identifier>] {{
            self.{field_name}.identifiers()
        }}
    }}
    "#
        )
    } else {
        String::new()
    };

    // ── doc comment ───────────────────────────────────────────────────────────

    let doc = if !description.is_empty() {
        format!("#[doc = \"{description}\"]\n")
    } else {
        String::new()
    };

    // ── final output ──────────────────────────────────────────────────────────

    let output = format!(
r#"
{doc}#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct {name} {{
{struct_fields_str}
}}
{identifiable_impl}
"#
    );

    eprintln!("=== ENTITY: {name} ===");
    eprintln!("Fields:");
    for f in &fields {
        eprintln!("  {} : {} (is_vec={}, is_ref={}, is_opt={}, is_flat={}) => {}", f.name, f.core, f.is_vec, f.is_ref, f.is_opt, f.is_flat, f.rust_type());
    }
    eprintln!("Generated:");
    eprintln!("{}", output);
    eprintln!("======================");

    output
}

#[cfg(test)]
mod test {
    use super::*;

    entity!(
        Agent (description = "A person, organisation, or software acting on genealogical data.") {
            identifiers: [Identifier] ref,
            name:        String opt,
            homepage:    Uri<String> opt,
            emails:      [Uri<String>] opt,
            person:      Person ref opt,
        }
    );

    entity!(
        Note (description = "A textual annotation attached to a resource.") {
            lang:        LanguageTag opt,
            title:       String opt,
            text:        String,
            attribution: Attribution ref opt,
        }
    );

    entity!(
        Attribution {
            contributor:   Agent ref opt,
            modified:      timestamp,
            changeMessage: String opt,
            creator:       Agent ref opt,
            created:       timestamp,
        }
    );

    #[test]
    fn field_types() {
        // Vec1<Ref<Identifier>>
        fn check_identifiers(_: &Vec1<Ref<Identifier>>) {}
        // Option<Ref<Person>>
        fn check_person(_: &Option<Ref<Person>>) {}
        // Vec<Uri<String>>
        fn check_emails(_: &Vec<Uri<String>>) {}

        let id_ref: Ref<Identifier> = Ref::new(
            "https://example.com/id/1".parse().unwrap(),
            RefType::HasIdentifier,
        );
        let agent = Agent {
            identifiers: Vec1::new(id_ref),
            name: Some("Jane Doe".to_string()),
            homepage: None,
            emails: vec![],
            person: None,
        };
        check_identifiers(&agent.identifiers);
        check_person(&agent.person);
        check_emails(&agent.emails);
        assert_eq!(agent.primary().as_str(), "https://example.com/id/1");
    }
}