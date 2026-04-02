/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

use crate::Identifier;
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

//////// ENTITY GENERATION ////////

/// Defines a named genealogical entity as a Rust struct.
///
/// # Field DSL
///
/// Each field is declared as `name: Type [modifiers]` where modifiers are
/// space-separated keywords after the type:
///
/// | DSL                         | Rust type                      |
/// |-----------------------------|--------------------------------|
/// | `field: Type`               | `Type`                         |
/// | `field: Type opt`           | `Option<Type>`                 |
/// | `field: Type ref`           | `Resolvable<Box<Type>>`        |
/// | `field: Type ref opt`       | `Resolvable<Option<Box<Type>>>`|
/// | `field: [Type]`             | `Vec1<Type>`                   |
/// | `field: [Type] opt`         | `Vec<Type>`                    |
/// | `field: [Type] ref`         | `Resolvable<Vec1<Box<Type>>>`  |
/// | `field: [Type] ref opt`     | `Resolvable<Vec<Box<Type>>>`   |
/// | `identifiers: [T] ref`      | `Vec1<T>`                      |
///
/// **Special case:** the field named `identifiers` always expands to
/// `Vec1<T>` (non-empty, always present) because the `Identifiable` trait
/// requires `fn identifiers(&self) -> &[Identifier]`. It is never wrapped
/// in `Resolvable` or `Box`, and is always excluded from `ESpec`.
///
/// All `ref` fields are wrapped in `Resolvable<T>` to encode whether the
/// field was included in the specification used to load the entity. The
/// inner type is additionally heap-allocated via `Box` (or `Box` elements
/// inside a collection) to break the recursive type cycles that arise in
/// genealogical graphs.
///
/// The `flat` modifier signals that the field is always loaded (it cannot
/// be omitted from a specification) and delegates `Identifiable` to the
/// nested struct. It has no effect on serialization.
///
/// # Example
/// ```ignore
/// entity!(
///     Person (description = "A person in the genealogical graph.") {
///         identifiers: [Identifier] ref,   // → Vec<Identifier>
///         name:        String opt,          // → Option<String>
///         parents:     [Person] ref opt,    // → Resolvable<Vec<Box<Person>>>
///         birth:       Fact ref opt,        // → Resolvable<Option<Box<Fact>>>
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
    // ── meta helpers ──────────────────────────────────────────────────────────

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
        name:    String,
        /// The core type name, e.g. `Identifier`, `String`, `LanguageTag`.
        core:    String,
        is_vec:  bool,   // [Type]
        is_ref:  bool,   // ref modifier
        is_opt:  bool,   // opt modifier
        is_flat: bool,   // flat modifier → always loaded, delegates Identifiable
    }

    impl Field {
        /// Expand to the final Rust type string.
        ///
        /// Special case: `identifiers` always expands to `Vec<T>` to satisfy
        /// the `Identifiable` trait signature.
        ///
        /// For `ref` fields the result is always wrapped in `Resolvable<_>`,
        /// with `Box` used to break recursive type cycles:
        ///
        /// | DSL           | Rust type                       |
        /// |---------------|---------------------------------|
        /// | `T ref`       | `Resolvable<Box<T>>`            |
        /// | `T ref opt`   | `Resolvable<Option<Box<T>>>`    |
        /// | `[T] ref`     | `Resolvable<Vec1<Box<T>>>`      |
        /// | `[T] ref opt` | `Resolvable<Vec<Box<T>>>`       |
        ///
        /// For non-ref fields:
        ///
        /// | DSL       | Rust type    |
        /// |-----------|--------------|
        /// | `T`       | `T`          |
        /// | `T opt`   | `Option<T>`  |
        /// | `[T]`     | `Vec1<T>`    |
        /// | `[T] opt` | `Vec<T>`     |
        fn rust_type(&self) -> String {
            if self.name == "identifiers" {
                // Always loaded; Identifiable trait requires &[Identifier].
                // Expand as Vec1<T> (non-empty, always present) without
                // Resolvable or Box wrapping.
                return format!("Vec1<{}>", self.core);
            }
            if self.is_ref {
                match (self.is_vec, self.is_opt) {
                    (false, false) => format!("Resolvable<Box<{}>>",           self.core),
                    (false, true)  => format!("Resolvable<Option<Box<{}>>>",   self.core),
                    (true,  false) => format!("Resolvable<Vec1<Box<{}>>>",     self.core),
                    (true,  true)  => format!("Resolvable<Vec<Box<{}>>>",      self.core),
                }
            } else if self.is_vec {
                if self.is_opt {
                    format!("Vec<{}>",  self.core)
                } else {
                    format!("Vec1<{}>", self.core)
                }
            } else if self.is_opt {
                format!("Option<{}>", self.core)
            } else {
                self.core.clone()
            }
        }
    }

    fn parse_fields(input: &str) -> Vec<Field> {
        let mut fields = Vec::new();
        let input = input.trim();
        if input.is_empty() { return fields; }

        // Split on `,` at depth 0, tracking `<>`, `()`, and `[]` so that
        // `[Uri<String>]` is kept as one token and not split on the `,`
        // inside angle brackets.
        let mut tokens: Vec<String> = Vec::new();
        let mut current = String::new();
        let mut angle_depth   = 0usize;
        let mut bracket_depth = 0usize;

        for ch in input.chars() {
            match ch {
                '<' | '(' => { angle_depth   += 1; current.push(ch); }
                '>' | ')' => { if angle_depth   > 0 { angle_depth   -= 1; } current.push(ch); }
                '['        => { bracket_depth += 1; current.push(ch); }
                ']'        => { if bracket_depth > 0 { bracket_depth -= 1; } current.push(ch); }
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
            // stringify! emits `r#type` as `r # type` with spaces — collapse back.
            let field_name = if field_name_raw.contains('#') {
                field_name_raw.split_whitespace().collect::<String>()
            } else {
                field_name_raw
            };

            // crabtime stringify! adds spaces around `<` and `>`, turning
            // `Uri<String>` into `Uri < String >`. Strip spaces immediately
            // before `<`, immediately after `<`, or immediately before `>`,
            // while leaving the space after `>` intact so that `Uri<String> opt`
            // keeps the separator between type and modifier.
            let after_raw = token[colon + 1..].trim().to_string();
            let after = {
                let bytes = after_raw.as_bytes();
                let mut s = String::with_capacity(after_raw.len());
                let mut i = 0;
                while i < bytes.len() {
                    let c = bytes[i] as char;
                    if c == ' ' {
                        let mut j = i + 1;
                        while j < bytes.len() && bytes[j] == b' ' { j += 1; }
                        let next = bytes.get(j).copied().unwrap_or(0) as char;
                        if next == '<' || next == '>' {
                            i += 1;
                            continue;
                        }
                        s.push(' ');
                    } else if c == '<' {
                        s.push('<');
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

            let after_chars: Vec<char> = after.chars().collect();
            let mut i = 0;

            // Detect and consume `[...]` vec wrapper.
            let (is_vec, core) = if after_chars.get(0) == Some(&'[') {
                i += 1;
                let mut depth = 0usize;
                let mut inner = String::new();
                while i < after_chars.len() {
                    match after_chars[i] {
                        '<' => { depth += 1; inner.push('<'); }
                        '>' => { if depth > 0 { depth -= 1; } inner.push('>'); }
                        ']' if depth == 0 => { i += 1; break; }
                        c   => { inner.push(c); }
                    }
                    i += 1;
                }
                let core = inner.split_whitespace().collect::<Vec<_>>().join("");
                (true, core)
            } else {
                let mut depth = 0usize;
                let mut type_str = String::new();
                while i < after_chars.len() {
                    match after_chars[i] {
                        '<' => { depth += 1; type_str.push('<'); }
                        '>' => { if depth > 0 { depth -= 1; } type_str.push('>'); }
                        c if c.is_whitespace() && depth == 0 => { i += 1; break; }
                        c   => { type_str.push(c); }
                    }
                    i += 1;
                }
                let core = type_str.split_whitespace().collect::<Vec<_>>().join("");
                (false, core)
            };

            let remainder: String = after_chars[i..].iter().collect();
            let modifiers: Vec<&str> = remainder.split_whitespace().collect();

            let is_ref  = modifiers.contains(&"ref");
            let is_opt  = modifiers.contains(&"opt");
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
        .map(|f| format!("    pub {}: {}", f.name, f.rust_type()))
        .collect::<Vec<_>>()
        .join(",\n");

    // ── Identifiable impl ─────────────────────────────────────────────────────
    //
    // An entity is Identifiable if:
    //   (a) it has its own `identifiers` field → Vec1<Identifier>, OR
    //   (b) it has a `flat ref` field whose type is itself Identifiable.

    let has_own_identifiers = fields.iter().any(|f| f.name == "identifiers");
    let flat_ref_field      = fields.iter().find(|f| f.is_flat && f.is_ref);

    let identifiable_impl = if has_own_identifiers {
        format!(
    r#"
impl Identifiable for {name} {{
    fn identifiers(&self) -> &[Identifier] {{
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
    fn identifiers(&self) -> &[Identifier] {{
        match &self.{field_name} {{
            Resolvable::Resolved(inner) => inner.identifiers(),
            Resolvable::NotRequested => &[],
        }}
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

    // ── ESpec generation ──────────────────────────────────────────────────────
    //
    // Non-flat ref fields (excluding `identifiers`) become `Option<Box<TSpec>>`
    // fields, set via `with_*` builders. Flat ref fields are always loaded and
    // so are required arguments to `new()`, stored as `Box<TSpec>`.
    //
    // All spec fields are `Box`-wrapped to break recursive layout cycles
    // (e.g. MediaSpec containing itself via derived_from).
    //
    // For leaf entities (no non-flat ref fields) we emit `type ESpec = bool`
    // since there is nothing to configure.

    let spec_fields: Vec<&Field> = fields.iter()
        .filter(|f| f.is_ref && !f.is_flat && f.name != "identifiers")
        .collect();

    let flat_spec_fields: Vec<&Field> = fields.iter()
        .filter(|f| f.is_ref && f.is_flat && f.name != "identifiers")
        .collect();

    let spec_name = format!("{name}Spec");

    let spec_output = if spec_fields.is_empty() && flat_spec_fields.is_empty() {
        // Leaf entity: no ref fields to configure.
        format!("pub type {spec_name} = bool;\n")
    } else {
        // Flat fields: required, stored as Box<TSpec>, passed to new().
        let flat_struct_fields = flat_spec_fields.iter()
            .map(|f| format!("    pub {}: Box<{}Spec>", f.name, f.core))
            .collect::<Vec<_>>()
            .join(",\n");

        // Non-flat fields: optional, stored as Option<Box<TSpec>>, set via with_*().
        let opt_struct_fields = spec_fields.iter()
            .map(|f| format!("    pub {}: Option<Box<{}Spec>>", f.name, f.core))
            .collect::<Vec<_>>()
            .join(",\n");

        let struct_fields = match (flat_struct_fields.is_empty(), opt_struct_fields.is_empty()) {
            (true,  true)  => String::new(),
            (false, true)  => flat_struct_fields,
            (true,  false) => opt_struct_fields,
            (false, false) => format!("{flat_struct_fields},\n{opt_struct_fields}"),
        };

        // new() takes flat fields as required arguments.
        let new_params = flat_spec_fields.iter()
            .map(|f| format!("{}: {}Spec", f.name, f.core))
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
                let tspec = format!("{}Spec", f.core);
                format!(
"    pub fn with_{fname}(mut self, spec: {tspec}) -> Self {{\n        self.{fname} = Some(Box::new(spec));\n        self\n    }}"
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");

        let new_fn = format!(
"    pub fn new({new_params}) -> Self {{\n        Self {{\n{new_assignments}\n        }}\n    }}"
        );

        let impl_body = if with_methods.is_empty() {
            new_fn
        } else {
            format!("{new_fn}\n\n{with_methods}")
        };

        format!(
"#[derive(Debug, Clone)]\npub struct {spec_name} {{\n{struct_fields}\n}}\n\nimpl {spec_name} {{\n{impl_body}\n}}\n"
        )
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
{spec_output}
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
            modified:      Timestamp,
            changeMessage: String opt,
            creator:       Agent ref opt,
            created:       Timestamp,
        }
    );

    #[test]
    fn field_types() {
        // Vec1<Identifier>                     (identifiers: always loaded, non-empty)
        fn check_identifiers(_: &Vec1<Identifier>) {}
        // Resolvable<Option<Box<Person>>>      (Type ref opt)
        fn check_person(_: &Resolvable<Option<Box<Person>>>) {}
        // Vec<Uri<String>>                     ([Type] opt → Vec, no Box)
        fn check_emails(_: &Vec<Uri<String>>) {}

        let agent = Agent {
            identifiers: vec![],
            name: Some("Jane Doe".to_string()),
            homepage: None,
            emails: vec![],
            person: Resolvable::NotRequested,
        };
        check_identifiers(&agent.identifiers);
        check_person(&agent.person);
        check_emails(&agent.emails);
    }

    #[test]
    fn spec_types() {
        // Attribution has two non-flat ref fields (contributor, creator), both
        // of type Agent. AgentSpec is also a struct (Agent has `person: Person
        // ref opt`), so AttributionSpec fields are Option<Box<AgentSpec>>.
        let _spec = AttributionSpec::default()
            .with_contributor(AgentSpec::default())
            .with_creator(AgentSpec::default());

        // AgentSpec has one non-flat ref field: `person: Person ref opt`.
        // PersonSpec = bool (assuming Person is a leaf with no non-flat ref
        // fields), so with_person takes a bool.
        let _agent_spec = AgentSpec::default()
            .with_person(true);

        // NoteSpec has one non-flat ref field: `attribution: Attribution ref opt`.
        let _note_spec = NoteSpec::default()
            .with_attribution(AttributionSpec::default());
    }
}

/// A resource which can be uniquely identified by one or more URIs.
///
/// Identifiers are outgoing edges in the graph.
/// `primary()` returns the URI of the first identifier in the collection.
///
/// Reverse lookup (finding which entity a given URI identifies) is handled
/// by the database layer.
pub trait Identifiable {
    fn identifiers(&self) -> &[Identifier];

    fn primary(&self) -> Option<&Identifier> {
        self.identifiers().first()
    }
}