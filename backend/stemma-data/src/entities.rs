/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

use crate::*;
use crate::r#ref::*;

//////// ENTITY GENERATION ////////

/// Defines a named genealogical entity as a Rust struct.
///
/// # Syntax
/// ```ignore
/// entity!(
///     EntityName (display = "...", description = "...") {
///         plain_field: SomeType,
///         optional_field: Option<SomeType>,
///         ref ref_field: TargetEntity,
///         ref vec_ref_field: Vec<TargetEntity>,
///     }
/// );
/// ```
///
/// # What is generated
/// - A `#[derive(Serialize, Deserialize, Debug, Clone)]` struct with
///   `#[serde(rename_all = "camelCase")]`.
/// - `ref` fields become `Ref<TargetEntity>` or `Vec<Ref<TargetEntity>>`.
/// - [`Identifiable`] is implemented using the required
///   `identifiers: Vec1<Ref<Identifier>>` field.
/// - [`RefLink<TargetEntity>`] is implemented for each single `ref` field.
///   For `Vec` ref fields a `NameTargetRefView<'a>` newtype is generated
///   instead, pairing an owner reference with a single `&Ref<T>`.
///
/// # Requirements
/// The entity body **must** include:
/// ```ignore
/// identifiers: Vec1<Ref<Identifier>>,
/// ```
/// as a plain (non-`ref`) field.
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

    // ── normalise whitespace injected by crabtime stringify! ─────────────────
    // `Vec < Foo >` → `Vec<Foo>`, `Option < Bar >` → `Option<Bar>` etc.

    fn normalise(s: &str) -> String {
        s.split_whitespace().collect::<Vec<_>>().join("")
    }

    // ── field parsing ─────────────────────────────────────────────────────────

    #[derive(Debug)]
    enum FieldKind {
        Plain,
        Ref,
    }

    #[derive(Debug)]
    struct Field {
        kind:       FieldKind,
        name:       String,
        /// Plain: the full Rust type string.
        /// Ref:   the target entity type (without Vec wrapper).
        inner_type: String,
        /// True when declared as `Vec<TargetType>`.
        is_vec:     bool,
    }

    fn parse_fields(input: &str) -> Vec<Field> {
        let mut fields = Vec::new();
        let input = input.trim();
        if input.is_empty() { return fields; }

        // Top-level split on `,` respecting `<>` and `()` depth.
        let mut tokens: Vec<String> = Vec::new();
        let mut current = String::new();
        let mut depth = 0usize;

        for ch in input.chars() {
            match ch {
                '<' | '(' => { depth += 1; current.push(ch); }
                '>' | ')' => {
                    if depth > 0 { depth -= 1; }
                    current.push(ch);
                }
                ',' if depth == 0 => {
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

            if token.starts_with("ref ") {
                // ── ref field: `ref name : TargetType` ───────────────────────
                let rest = token["ref ".len()..].trim().to_string();
                if let Some(colon) = rest.find(':') {
                    let field_name = rest[..colon].trim().to_string();
                    let type_str   = normalise(rest[colon + 1..].trim());

                    let (is_vec, inner_type) =
                        if type_str.starts_with("Vec<") && type_str.ends_with('>') {
                            let inner = type_str[4..type_str.len() - 1].trim().to_string();
                            (true, inner)
                        } else {
                            (false, type_str)
                        };

                    fields.push(Field {
                        kind: FieldKind::Ref,
                        name: field_name,
                        inner_type,
                        is_vec,
                    });
                }
            } else if let Some(colon) = token.find(':') {
                // ── plain field ───────────────────────────────────────────────
                let field_name = token[..colon].trim().to_string();
                let type_str   = normalise(token[colon + 1..].trim());
                fields.push(Field {
                    kind:       FieldKind::Plain,
                    name:       field_name,
                    inner_type: type_str,
                    is_vec:     false,
                });
            }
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
    let display     = meta_map.get("display").unwrap_or(&"");
    let description = meta_map.get("description").unwrap_or(&"");

    // ── struct field declarations ─────────────────────────────────────────────

    let mut struct_fields = Vec::new();
    for field in &fields {
        let fname = &field.name;
        let rust_type = match field.kind {
            FieldKind::Plain => field.inner_type.clone(),
            FieldKind::Ref   => {
                let target = &field.inner_type;
                if field.is_vec {
                    format!("Vec<Ref<{target}>>")
                } else {
                    format!("Ref<{target}>")
                }
            }
        };
        struct_fields.push(format!("    pub {fname}: {rust_type}"));
    }
    let struct_fields_str = struct_fields.join(",\n");

    // ── RefLink impls ─────────────────────────────────────────────────────────

    let mut reflink_impls = String::new();
    for field in fields.iter().filter(|f| matches!(f.kind, FieldKind::Ref)) {
        let target = &field.inner_type;
        let fname  = &field.name;

        if field.is_vec {
            // Vec<Ref<T>>: generate a RefView newtype so each element can
            // be queried with its owning entity as the source.
            reflink_impls.push_str(&format!(
r#"
/// Couples a single [`Ref<{target}>`] from `{name}` with its owner,
/// enabling [`RefLink`] resolution without a back-pointer on the ref itself.
pub struct {name}{target}RefView<'a> {{
    pub owner: &'a {name},
    pub r#ref: &'a Ref<{target}>,
}}

impl<'a> RefLink<{target}> for {name}{target}RefView<'a> {{
    fn source(&self) -> &Identifier {{
        &self.owner.primary().identifier
    }}
    fn target(&self) -> &Identifier {{
        &self.r#ref.identifier
    }}
}}
"#
            ));
        } else {
            // Single Ref<T>: implement RefLink directly on the parent struct.
            reflink_impls.push_str(&format!(
r#"
impl RefLink<{target}> for {name} {{
    fn source(&self) -> &Identifier {{
        &self.primary().identifier
    }}
    fn target(&self) -> &Identifier {{
        &self.{fname}.identifier
    }}
}}
"#
            ));
        }
    }

    // ── doc comment ───────────────────────────────────────────────────────────

    let doc = if !description.is_empty() {
        format!("#[doc = \"{description}\"]\n")
    } else {
        String::new()
    };

    // ── final output ──────────────────────────────────────────────────────────

    format!(
r#"
{doc}#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct {name} {{
{struct_fields_str}
}}

impl Identifiable for {name} {{
    fn identifiers(&self) -> &Vec1<Ref<Identifier>> {{
        &self.identifiers
    }}
}}
{reflink_impls}
"#
    )
}

#[cfg(test)]
mod test {
    use super::*;

    entity!(
        Agent (display = "Agent", description = "A person, organisation, or software acting on genealogical data.") {
            identifiers: Vec1<Ref<Identifier>>,
            name: String,
        }
    );

    entity!(
        Note (display = "Note", description = "A textual annotation attached to a resource.") {
            identifiers: Vec1<Ref<Identifier>>,
            text: String,
            ref attributed_to: Agent,
        }
    );

    entity!(
        MediaReference (display = "Media Reference", description = "The intellectual entity of a source document.") {
            identifiers: Vec1<Ref<Identifier>>,
            title: String,
            ref authors: Vec<Agent>,
            ref mediator: Agent,
        }
    );

    #[test]
    fn primary_identifier() {
        let id = Identifier {
            r#type: Some(IdentifierType::Primary),
            value: "https://example.com/agent/1".parse().unwrap(),
        };
        let agent = Agent {
            identifiers: Vec1::new(Ref::new(id, RefType::Test)),
            name: "Jane Doe".to_string(),
        };
        assert!(matches!(
            agent.primary().identifier.r#type,
            Some(IdentifierType::Primary)
        ));
    }

    #[test]
    fn reflink_single() {
        let owner_id = Identifier {
            r#type: Some(IdentifierType::Primary),
            value: "https://example.com/note/1".parse().unwrap(),
        };
        let target_id = Identifier {
            r#type: Some(IdentifierType::Primary),
            value: "https://example.com/agent/1".parse().unwrap(),
        };
        let note = Note {
            identifiers: Vec1::new(Ref::new(owner_id, RefType::Test)),
            text: "A note".to_string(),
            attributed_to: Ref::new(target_id, RefType::Test),
        };
        assert_eq!(note.source().value.as_str(), "https://example.com/note/1");
        assert_eq!(note.target().value.as_str(), "https://example.com/agent/1");
    }
}