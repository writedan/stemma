/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/
use crate::*;

//////// TYPE GENERATION ////////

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

#[macro_export]
#[doc(hidden)]
macro_rules! types {
    (
        $name:ident
        $(($($meta:tt)*))?
        {
            $($body:tt)*
        }
    ) => {
        type_generator!($name, [$($($meta)*)?], [$($body)*]);
    };
}

#[macro_export]
#[doc(hidden)]
#[crabtime::function]
fn type_generator(pattern!($name:ident, [$($meta:tt)*], [$($body:tt)*]): _) -> String {

    // ------------------------------------------------------------------ //
    //  Data model                                                          //
    // ------------------------------------------------------------------ //

    #[derive(Debug)]
    struct EnumInfo {
        name: &'static str,
        meta: Vec<(&'static str, &'static str)>,
        variants: Vec<VariantInfo>,
    }

    #[derive(Debug)]
    enum VariantInfo {
        /// A leaf variant, optionally carrying named fields.
        Variant {
            name: &'static str,
            meta: Vec<(&'static str, &'static str)>,
            fields: Vec<(&'static str, &'static str)>,
        },
        /// A group variant whose value is a nested enum.
        Group {
            name: &'static str,
            meta: Vec<(&'static str, &'static str)>,
            children: Vec<VariantInfo>,
        },
    }

    // ------------------------------------------------------------------ //
    //  Tokenizer                                                           //
    // ------------------------------------------------------------------ //

    /// Tokenize a stringify!-produced string into a flat list of tokens.
    ///
    /// Rules:
    /// - `{`, `}`, `[`, `]`, `,`, `=`, `:` are always single-token delimiters
    ///   (unless inside a paren-depth > 0 region used for tuple types).
    /// - `(` / `)` are single-token delimiters at depth 0; at depth > 0 (or
    ///   immediately after `:`) they are included in the current token to
    ///   preserve tuple-type syntax like `(usize, usize)`.
    /// - `r#ident` raw identifiers are emitted as a single token.
    /// - `<` and `>` are NOT delimiters — they stay glued to the surrounding
    ///   text, which means generic types like `Vec<Ref<Fact>>` may arrive as
    ///   one token or as `Vec`, `<`, `Ref`, `<`, `Fact`, `>`, `>` depending
    ///   on whether stringify! inserted spaces. Both forms are handled by
    ///   `parse_field_tokens` using depth tracking.
    /// - Whitespace is a delimiter (splits current token) but is not emitted.
    fn tokenize(input: &str) -> Vec<String> {
        let mut tokens: Vec<String> = Vec::new();
        let mut current = String::new();
        let mut in_string = false;
        let mut paren_depth: usize = 0;
        let chars: Vec<char> = input.chars().collect();
        let mut i = 0;

        macro_rules! flush {
            () => {
                let t = current.trim().to_string();
                if !t.is_empty() { tokens.push(t); }
                current.clear();
            };
        }

        while i < chars.len() {
            let ch = chars[i];

            if in_string {
                current.push(ch);
                if ch == '"' { in_string = false; }
                i += 1;
                continue;
            }

            match ch {
                '"' => { in_string = true; current.push(ch); }

                '(' => {
                    let prev_is_colon = tokens.last().map(String::as_str) == Some(":");
                    if paren_depth > 0 || prev_is_colon {
                        paren_depth += 1;
                        current.push(ch);
                    } else {
                        flush!();
                        tokens.push("(".to_string());
                    }
                }

                ')' => {
                    if paren_depth > 0 {
                        paren_depth -= 1;
                        current.push(ch);
                    } else {
                        flush!();
                        tokens.push(")".to_string());
                    }
                }

                '{' | '}' | '[' | ']' | ',' | '=' | ':' if paren_depth == 0 => {
                    flush!();
                    tokens.push(ch.to_string());
                }

                c if c.is_whitespace() && paren_depth == 0 => { flush!(); }

                _ => { current.push(ch); }
            }

            i += 1;
        }

        flush!();

        // Post-process: stringify! emits `r # ident` as three separate tokens.
        // Merge them back into a single `r#ident` token.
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

    // ------------------------------------------------------------------ //
    //  Meta parser                                                         //
    // ------------------------------------------------------------------ //

    /// Parse a comma-separated `key = "value"` / `key` meta string into
    /// a vec of `(key, value)` pairs.  Respects quoted strings.
    fn parse_meta(input: &str) -> Vec<(&'static str, &'static str)> {
        let mut result = Vec::new();
        let input = input.trim();
        if input.is_empty() { return result; }

        // Split by top-level commas (respecting quoted strings)
        let mut parts: Vec<String> = Vec::new();
        let mut current = String::new();
        let mut in_quotes = false;
        for ch in input.chars() {
            match ch {
                '"' => { in_quotes = !in_quotes; current.push(ch); }
                ',' if !in_quotes => {
                    let t = current.trim().to_string();
                    if !t.is_empty() { parts.push(t); }
                    current.clear();
                }
                _ => { current.push(ch); }
            }
        }
        let t = current.trim().to_string();
        if !t.is_empty() { parts.push(t); }

        for part in parts {
            if part == "exhaustive" {
                result.push((
                    Box::leak("exhaustive".to_string().into_boxed_str()) as &'static str,
                    Box::leak("true".to_string().into_boxed_str()) as &'static str,
                ));
            } else if let Some(eq) = part.find('=') {
                let key = part[..eq].trim().to_string();
                let val = part[eq + 1..].trim().trim_matches('"').to_string();
                result.push((
                    Box::leak(key.into_boxed_str()) as &'static str,
                    Box::leak(val.into_boxed_str()) as &'static str,
                ));
            }
        }

        result
    }

    // ------------------------------------------------------------------ //
    //  Field list parser                                                   //
    // ------------------------------------------------------------------ //

    /// Parse a `[ field: Type, field: Type ]` field list from `tokens`
    /// starting at `*i` (which should point just past the opening `[`).
    /// Advances `*i` past the closing `]`.
    ///
    /// Generic types like `Vec<Ref<Fact>>` are handled by tracking `<>`
    /// depth so that inner `>` tokens don't prematurely end the type.
    fn parse_field_tokens(tokens: &[String], i: &mut usize) -> Vec<(&'static str, &'static str)> {
        let mut fields = Vec::new();

        while *i < tokens.len() && tokens[*i] != "]" {
            // Skip commas between fields
            if tokens[*i] == "," {
                *i += 1;
                continue;
            }

            let field_name = tokens[*i].clone();
            *i += 1;

            // Expect `:`
            if *i >= tokens.len() || tokens[*i] != ":" {
                continue;
            }
            *i += 1;

            // Collect type tokens, respecting `<>` depth
            let mut type_tokens: Vec<String> = Vec::new();
            let mut depth: usize = 0;

            while *i < tokens.len() {
                let tok = tokens[*i].as_str();
                if (tok == "," || tok == "]") && depth == 0 {
                    break;
                }
                match tok {
                    "<" => { depth += 1; type_tokens.push(tokens[*i].clone()); *i += 1; }
                    ">" => { if depth > 0 { depth -= 1; } type_tokens.push(tokens[*i].clone()); *i += 1; }
                    // stringify! sometimes emits `>>` as one token; expand to two.
                    ">>" => {
                        if depth > 0 { depth -= 1; }
                        type_tokens.push(">".to_string());
                        if depth > 0 { depth -= 1; }
                        type_tokens.push(">".to_string());
                        *i += 1;
                    }
                    _ => { type_tokens.push(tokens[*i].clone()); *i += 1; }
                }
            }

            // Reconstruct type string, collapsing stringify!-injected spaces
            // around `<` and `>`.
            let raw = type_tokens.join("");
            let field_type = normalize_angle_spaces(&raw);

            fields.push((
                Box::leak(field_name.into_boxed_str()) as &'static str,
                Box::leak(field_type.into_boxed_str()) as &'static str,
            ));
        }

        // Consume the closing `]`
        if *i < tokens.len() && tokens[*i] == "]" {
            *i += 1;
        }

        fields
    }

    /// Strip spaces injected by stringify! around `<` and `>` so that
    /// `Vec < Ref < Fact > >` becomes `Vec<Ref<Fact>>`.
    fn normalize_angle_spaces(s: &str) -> String {
        let bytes = s.as_bytes();
        let mut out = String::with_capacity(s.len());
        let mut i = 0;
        while i < bytes.len() {
            let c = bytes[i] as char;
            match c {
                ' ' => {
                    // Skip spaces that are immediately before `<` or `>`
                    let mut j = i + 1;
                    while j < bytes.len() && bytes[j] == b' ' { j += 1; }
                    let next = bytes.get(j).copied().unwrap_or(0) as char;
                    if next != '<' && next != '>' {
                        out.push(' ');
                    }
                }
                '<' => {
                    out.push('<');
                    i += 1;
                    // Skip spaces immediately after `<`
                    while i < bytes.len() && bytes[i] == b' ' { i += 1; }
                    continue;
                }
                _ => { out.push(c); }
            }
            i += 1;
        }
        out
    }

    // ------------------------------------------------------------------ //
    //  Variant parser                                                      //
    // ------------------------------------------------------------------ //

    fn parse_variant_tokens(
        tokens: &[String],
        i: &mut usize,
        parse_meta: &dyn Fn(&str) -> Vec<(&'static str, &'static str)>,
        parse_field_tokens: &dyn Fn(&[String], &mut usize) -> Vec<(&'static str, &'static str)>,
    ) -> Vec<VariantInfo> {
        let mut variants = Vec::new();

        while *i < tokens.len() && tokens[*i] != "}" {
            if tokens[*i] == "," {
                *i += 1;
                continue;
            }

            let name = tokens[*i].clone();
            if name.is_empty() { *i += 1; continue; }
            *i += 1;

            // Optional meta: `VariantName (key = "val", ...)`
            let meta = if *i < tokens.len() && tokens[*i] == "(" {
                *i += 1; // consume `(`
                let mut meta_str = String::new();
                let mut depth = 1usize;
                while *i < tokens.len() && depth > 0 {
                    match tokens[*i].as_str() {
                        "(" => { depth += 1; }
                        ")" => {
                            depth -= 1;
                            if depth == 0 { break; }
                        }
                        _ => {}
                    }
                    if !meta_str.is_empty() { meta_str.push(' '); }
                    meta_str.push_str(&tokens[*i]);
                    *i += 1;
                }
                if *i < tokens.len() && tokens[*i] == ")" { *i += 1; } // consume `)`
                parse_meta(&meta_str)
            } else {
                vec![]
            };

            if *i < tokens.len() && tokens[*i] == "=" {
                // Leaf variant with fields: `Name = [ field: Type, ... ]`
                *i += 1;
                if *i < tokens.len() && tokens[*i] == "[" {
                    *i += 1; // consume `[`
                    let fields = parse_field_tokens(tokens, i);
                    variants.push(VariantInfo::Variant {
                        name: Box::leak(name.into_boxed_str()),
                        meta,
                        fields,
                    });
                }
            } else if *i < tokens.len() && tokens[*i] == "{" {
                // Group variant: `Name { ... }`
                *i += 1; // consume `{`
                let children = parse_variant_tokens(tokens, i, parse_meta, parse_field_tokens);
                if *i < tokens.len() && tokens[*i] == "}" { *i += 1; } // consume `}`
                variants.push(VariantInfo::Group {
                    name: Box::leak(name.into_boxed_str()),
                    meta,
                    children,
                });
            } else {
                // Plain leaf variant: `Name`
                variants.push(VariantInfo::Variant {
                    name: Box::leak(name.into_boxed_str()),
                    meta,
                    fields: vec![],
                });
            }
        }

        variants
    }

    fn parse_variants(
        input: &str,
        parse_meta: &dyn Fn(&str) -> Vec<(&'static str, &'static str)>,
        parse_field_tokens: &dyn Fn(&[String], &mut usize) -> Vec<(&'static str, &'static str)>,
    ) -> Vec<VariantInfo> {
        if input.trim().is_empty() { return vec![]; }
        let tokens = tokenize(input);
        let mut i = 0;
        parse_variant_tokens(&tokens, &mut i, parse_meta, parse_field_tokens)
    }

    // ------------------------------------------------------------------ //
    //  Code generator                                                      //
    // ------------------------------------------------------------------ //

    fn leak(s: String) -> &'static str {
        Box::leak(s.into_boxed_str())
    }

    fn meta_map<'a>(meta: &'a [(&'static str, &'static str)]) -> std::collections::HashMap<&'a str, &'a str> {
        meta.iter().copied().collect()
    }

    /// Generate the enum definition, trait impls, and `HasDescriptor` impl
    /// for a single flat enum.
    fn generate_enum(
        type_name: &str,
        variants: &[VariantInfo],
        display: &str,
        description: &str,
        exhaustive: bool,
        extra_trait_impls: &[String],
    ) -> String {
        // --- Variant definitions ---
        let mut variant_defs: Vec<String> = Vec::new();
        for v in variants {
            match v {
                VariantInfo::Variant { name, meta, fields } => {
                    let m = meta_map(meta);
                    let doc = m.get("description").filter(|s| !s.is_empty())
                        .map(|d| format!("#[doc = \"{d}\"]\n    "))
                        .unwrap_or_default();
                    let body = if fields.is_empty() {
                        name.to_string()
                    } else {
                        let fs: Vec<String> = fields.iter()
                            .map(|(n, t)| format!("{n}: {t}"))
                            .collect();
                        format!("{name} {{ {} }}", fs.join(", "))
                    };
                    variant_defs.push(format!("{doc}{body}"));
                }
                VariantInfo::Group { name, meta, .. } => {
                    let m = meta_map(meta);
                    let doc = m.get("description").filter(|s| !s.is_empty())
                        .map(|d| format!("#[doc = \"{d}\"]\n    "))
                        .unwrap_or_default();
                    variant_defs.push(format!("{doc}{name}({name}Type)"));
                }
            }
        }
        if !exhaustive {
            variant_defs.push("Other { name: String, value: Option<String> }".to_string());
        }

        // --- TypeDescriptor children ---
        let mut children: Vec<String> = Vec::new();
        for v in variants {
            match v {
                VariantInfo::Variant { name, meta, fields } => {
                    let m = meta_map(meta);
                    let vdisplay = m.get("display").unwrap_or(&"");
                    let vdesc = m.get("description").unwrap_or(&"");
                    let fields_code = if fields.is_empty() {
                        "Vec::new()".to_string()
                    } else {
                        let fds: Vec<String> = fields.iter().map(|(n, t)| {
                            format!("FieldDescriptor {{ name: \"{n}\".to_string(), field_type: \"{t}\".to_string() }}")
                        }).collect();
                        format!("vec![{}]", fds.join(", "))
                    };
                    children.push(format!(
                        "TypeDescriptor {{ name: \"{name}\".to_string(), display: \"{vdisplay}\".to_string(), description: \"{vdesc}\".to_string(), exhaustive: true, fields: {fields_code}, children: Vec::new() }}"
                    ));
                }
                VariantInfo::Group { name, meta, .. } => {
                    let m = meta_map(meta);
                    let vdisplay = m.get("display").unwrap_or(&"");
                    let vdesc = m.get("description").unwrap_or(&"");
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
            format!("#[doc = \"{description}\"]\n")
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
             \t\t\tdisplay: \"{display}\".to_string(),\n\
             \t\t\tdescription: \"{description}\".to_string(),\n\
             \t\t\texhaustive: {exhaustive},\n\
             \t\t\tfields: Vec::new(),\n\
             \t\t\tchildren: {children_str}\n\
             \t\t}}\n\
             \t}}\n\
             }}\n"
        )
    }

    /// Recursively generate nested group enums (depth-first), then the root.
    fn generate_all(
        type_name: &str,
        variants: &[VariantInfo],
        display: &str,
        description: &str,
        exhaustive: bool,
        inherited_traits: &[String],
    ) -> String {
        let mut output = String::new();

        // Generate children first (depth-first)
        for v in variants {
            if let VariantInfo::Group { name, meta, children } = v {
                let m = meta_map(meta);
                let child_type_name = format!("{name}Type");
                let child_display = m.get("display").unwrap_or(&"");
                let child_desc = m.get("description").unwrap_or(&"");
                let child_exhaustive = m.get("exhaustive").map(|&v| v == "true").unwrap_or(false);

                // Children inherit current type's trait plus all ancestors
                let mut child_inherited = inherited_traits.to_vec();
                child_inherited.push(format!("{type_name}Trait"));

                output.push_str(&generate_all(
                    &child_type_name,
                    children,
                    child_display,
                    child_desc,
                    child_exhaustive,
                    &child_inherited,
                ));
            }
        }

        // Generate this enum
        output.push_str(&generate_enum(
            type_name,
            variants,
            display,
            description,
            exhaustive,
            inherited_traits,
        ));

        output
    }

    // ------------------------------------------------------------------ //
    //  Entry point                                                         //
    // ------------------------------------------------------------------ //

    let name = stringify!($name);
    let meta_str = stringify!($($meta)*);
    let body_str = stringify!($($body)*);

    let meta = parse_meta(meta_str);
    let variants = parse_variants(body_str, &parse_meta, &parse_field_tokens);

    let meta_m: std::collections::HashMap<&str, &str> = meta.iter().copied().collect();
    let display = meta_m.get("display").unwrap_or(&"");
    let description = meta_m.get("description").unwrap_or(&"");
    let exhaustive = meta_m.get("exhaustive").map(|&v| v == "true").unwrap_or(false);
    let type_name = format!("{name}Type");

    eprintln!("=== TYPE ENUM: {name} ===");
    eprintln!("{:#?}", variants);
    eprintln!("======================");

    let output = generate_all(&type_name, &variants, display, description, exhaustive, &[]);

    eprintln!("=== GENERATED: {name} ===");
    eprintln!("{}", output);
    eprintln!("=========================");

    output
}

#[cfg(test)]
mod test {
    use super::*;

    types!(
        Example (display = "...", description = "...", exhaustive) {
            A (display = "Example A", description = "Description for A") = [field1: i32, field2: String],
            B {
                C = [x: f64],
                D {
                    F = [limit: (usize, usize)]
                }
            },
            E (exhaustive)
        }
    );

    #[test]
    fn main() {
        println!("{:#?}", ExampleType::descriptor());
    }
}