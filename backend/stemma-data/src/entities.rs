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
/// | `field: [Type] ref opt via EdgeName`| `Resolvable<Vec<Box<EdgeName>>>` |
/// | `identifiers: [T] ref`          | `Vec1<T>`                       |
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
/// **The `via EdgeName` modifier** redirects a `ref` field through an edge
/// struct instead of pointing straight at the named type. `EdgeName` is
/// itself a plain entity — usually with a `target: T ref flat` field plus
/// whatever metadata the edge carries (a role/type enum, a date, a short
/// string, and so on) — generated separately with its own `entity!` call.
/// When `via` is present, every place the DSL would normally use the
/// field's declared type (`Person`, `Event`, ...) it instead uses
/// `EdgeName`, both in the generated struct field and in the generated
/// `ESpec`. This is how edge metadata (e.g. "this is the `Witness` role")
/// travels alongside the reference to the target entity, rather than being
/// dropped on the floor. Because the edge's own `target` field is typically
/// `ref flat`, the edge automatically becomes `Identifiable` (delegating to
/// its target) and gets a real `ESpec`, so the loader can decide
/// independently how deep to resolve the edge's target.
///
/// **When to use `via` vs. a plain entity.** Reach for `via` when what a
/// field needs to carry is metadata about *that particular reference* — a
/// role, a type, a date — with no standing of its own apart from the
/// reference it's attached to. Reach for an ordinary entity (referenced
/// with a plain, non-`via` `ref` field from both sides) when what you're
/// modeling has its own identity in the vocabulary: something you'd want
/// to cite sources for, attach notes to, or reference independently of any
/// one connection it happens to be part of. `Relationship` in the domain
/// model is the latter case — a relationship between two people is itself
/// a claim with its own evidence, so it's a full entity, not a `via` edge.
///
/// # Example
/// ```ignore
/// entity!(
///     ParticipatedInEdge (description = "The role a Person played in an Event.") {
///         r#type:  EventRoleType,
///         details: String opt,
///         target:  Event ref flat,
///     }
/// );
///
/// entity!(
///     Person (description = "A person in the genealogical graph.") {
///         identifiers: [Identifier] ref,          // → Vec1<Identifier>
///         name:        String opt,                 // → Option<String>
///         parents:     [Person] ref opt,           // → Resolvable<Vec<Box<Person>>>
///         birth:       Fact ref opt,                // → Resolvable<Option<Box<Fact>>>
///         events:      [Event] ref opt via ParticipatedInEdge,
///         // → Resolvable<Vec<Box<ParticipatedInEdge>>>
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
        /// `via EdgeName` modifier — redirects this field's Rust type and
        /// ESpec type through `EdgeName` instead of `core`.
        via:     Option<String>,
    }

    impl Field {
        /// The type name actually used for codegen: `via`'s target if
        /// present, otherwise the field's declared core type. `via` exists
        /// so that a field can carry edge metadata (relationship type,
        /// facts, role, date, ...) alongside its reference to the target
        /// entity, without needing a bespoke wrapper for every such field.
        fn resolved_type(&self) -> &str {
            self.via.as_deref().unwrap_or(&self.core)
        }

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
        /// If `via EdgeName` is present, `T` above is replaced by
        /// `EdgeName` (see `resolved_type`).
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
            let t = self.resolved_type();
            if self.is_ref {
                match (self.is_vec, self.is_opt) {
                    (false, false) => format!("Resolvable<Box<{}>>",           t),
                    (false, true)  => format!("Resolvable<Option<Box<{}>>>",   t),
                    (true,  false) => format!("Resolvable<Vec1<Box<{}>>>",     t),
                    (true,  true)  => format!("Resolvable<Vec<Box<{}>>>",      t),
                }
            } else if self.is_vec {
                if self.is_opt {
                    format!("Vec<{}>",  t)
                } else {
                    format!("Vec1<{}>", t)
                }
            } else if self.is_opt {
                format!("Option<{}>", t)
            } else {
                t.to_string()
            }
        }
    }

    /// Tokenize a field-list body into a flat stream of tokens: each of
    /// `< > [ ] , : #` becomes its own token regardless of surrounding
    /// whitespace, and everything else is split on whitespace. Because every
    /// punctuation character is isolated up front, the rest of the parser
    /// never has to care how `stringify!` chose to space things — unlike a
    /// parser that patches spacing after the fact, this one is insensitive
    /// to it by construction.
    fn tokenize(input: &str) -> Vec<String> {
        let mut tokens: Vec<String> = Vec::new();
        let mut current = String::new();

        macro_rules! flush {
            () => {
                let t = current.trim().to_string();
                if !t.is_empty() { tokens.push(t); }
                current.clear();
            };
        }

        for ch in input.chars() {
            match ch {
                '<' | '>' | '[' | ']' | ',' | ':' | '#' => {
                    flush!();
                    tokens.push(ch.to_string());
                }
                c if c.is_whitespace() => { flush!(); }
                c => { current.push(c); }
            }
        }
        flush!();

        // stringify! emits the raw identifier `r#type` as three separate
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

    fn parse_fields(input: &str) -> Vec<Field> {
        let tokens = tokenize(input);
        let mut fields = Vec::new();
        let mut i = 0;

        while i < tokens.len() {
            if tokens[i] == "," { i += 1; continue; }

            let field_name = tokens[i].clone();
            i += 1;

            if i >= tokens.len() || tokens[i] != ":" { continue; }
            i += 1;

            // Optional `[...]` vec wrapper, tracking `<>` depth inside it so
            // `[Uri<String>]` doesn't end at the first `>`.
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
                // Bare type, e.g. `Person` or `Uri<String>`. Consume tokens
                // that are structurally part of the type (anything inside
                // `<>`) until we hit a top-level word that must be a
                // modifier keyword (`ref`/`opt`/`flat`/`via`) or a comma.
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

            // Everything up to the next top-level comma is modifier
            // keywords: `ref`, `opt`, `flat`, and `via EdgeName`.
            let mut modifiers: Vec<String> = Vec::new();
            while i < tokens.len() && tokens[i] != "," {
                modifiers.push(tokens[i].clone());
                i += 1;
            }

            let is_ref  = modifiers.iter().any(|m| m == "ref");
            let is_opt  = modifiers.iter().any(|m| m == "opt");
            let is_flat = modifiers.iter().any(|m| m == "flat");

            // `via EdgeName` — take the token immediately following `via`.
            let via = modifiers.iter()
                .position(|m| m == "via")
                .and_then(|pos| modifiers.get(pos + 1))
                .cloned();

            fields.push(Field { name: field_name, core, is_vec, is_ref, is_opt, is_flat, via });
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
    //
    // This also covers edge structs generated for `via`: an edge's
    // `target: T ref flat` field makes the edge delegate its identity to
    // its target, so edges are Identifiable without any special-casing.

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
    // For `via EdgeName` fields, `TSpec` is `EdgeNameSpec` rather than the
    // field's declared type's spec — the loader configures how deep to
    // resolve the *edge* (which itself has a `target: T ref flat` field
    // configuring how deep to resolve `T`).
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
            .map(|f| format!("    pub {}: Box<{}Spec>", f.name, f.resolved_type()))
            .collect::<Vec<_>>()
            .join(",\n");

        // Non-flat fields: optional, stored as Option<Box<TSpec>>, set via with_*().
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

        // new() takes flat fields as required arguments.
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
        eprintln!(
            "  {} : {} (is_vec={}, is_ref={}, is_opt={}, is_flat={}, via={:?}) => {}",
            f.name, f.core, f.is_vec, f.is_ref, f.is_opt, f.is_flat, f.via, f.rust_type()
        );
    }
    eprintln!("Generated:");
    eprintln!("{}", output);
    eprintln!("======================");

    output
}

#[cfg(test)]
mod test {
    use super::*;

    // A minimal, test-local stand-in for the real domain `Person` entity.
    // Kept deliberately separate from the real `Person` defined in the
    // crate's entity graph so these macro unit tests stay self-contained
    // and don't accidentally couple to (or break alongside) domain changes.
    entity!(
        Person (description = "Test-local stand-in for the domain Person entity.") {
            identifiers: [Identifier] ref,
        }
    );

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

    // Test-local, scalar-only edge exercising `via`. Deliberately has no
    // `ref` fields besides `target`, per the scalar-only constraint on `via`
    // edges documented above — a genuinely edge-with-nested-references case
    // (like the domain's `Relationship`) is reified as an ordinary entity
    // instead and wouldn't use `via` at all, so it doesn't need its own test
    // here beyond the general entity-generation tests above.
    entity!(
        RoleEdge (description = "Test-local edge carrying a role between two test Persons.") {
            r#type: RelationshipType,
            target: Person ref flat,
        }
    );

    entity!(
        PersonWithRoles (description = "Test-local entity exercising the `via` edge modifier.") {
            identifiers: [Identifier] ref,
            relationships: [Person] ref opt via RoleEdge,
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
        // PersonSpec = bool (Person here is a leaf with no non-flat ref
        // fields), so with_person takes a bool.
        let _agent_spec = AgentSpec::default()
            .with_person(true);

        // NoteSpec has one non-flat ref field: `attribution: Attribution ref opt`.
        let _note_spec = NoteSpec::default()
            .with_attribution(AttributionSpec::default());
    }

    #[test]
    fn via_edge_types() {
        // `relationships: [Person] ref opt via RoleEdge` resolves through
        // the edge struct, not straight to Person.
        fn check_relationships(_: &Resolvable<Vec<Box<RoleEdge>>>) {}

        let p = PersonWithRoles {
            identifiers: vec![],
            relationships: Resolvable::NotRequested,
        };
        check_relationships(&p.relationships);

        // PersonWithRolesSpec's `relationships` field is configured with a
        // RoleEdgeSpec, not a PersonSpec.
        let _spec = PersonWithRolesSpec::default()
            .with_relationships(RoleEdgeSpec::new(true));

        // RoleEdge is Identifiable via its flat `target` field.
        let edge = RoleEdge {
            r#type: RelationshipType::Couple,
            target: Resolvable::Resolved(Box::new(Person { identifiers: vec![] })),
        };
        assert!(edge.primary().is_none()); // target's identifiers vec is empty here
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