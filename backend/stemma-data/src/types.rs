use crate::*;

//////// TYPE GENERATION ////////

/// Field descriptor for typed fields.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldDescriptor {
    pub name: String,
    pub field_type: String,
}

/// Hierarchial type description metadata.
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
    /// Returns the type description for a Rust type.
    fn descriptor() -> TypeDescriptor;
    
    /// Returns the type description for an instance of a Rust type.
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
    #[derive(Debug)]
    struct EnumInfo {
        name: &'static str,
        meta: Vec<(&'static str, &'static str)>,
        variants: Vec<VariantInfo>,
    }

    #[derive(Debug)]
    enum VariantInfo {
        Variant {
            name: &'static str,
            meta: Vec<(&'static str, &'static str)>,
            fields: Vec<(&'static str, &'static str)>,
        },
        GroupVariant {
            name: &'static str,
            meta: Vec<(&'static str, &'static str)>,
            sub_variants: Vec<VariantInfo>,
        },
    }

    fn parse_meta(input: &str) -> Vec<(&'static str, &'static str)> {
        let mut result = Vec::new();
        let input = input.trim();
        
        if input.is_empty() {
            return result;
        }
        
        // Split by commas, but respect quoted strings
        let mut parts = Vec::new();
        let mut current = String::new();
        let mut in_quotes = false;
        
        for ch in input.chars() {
            match ch {
                '"' => {
                    in_quotes = !in_quotes;
                    current.push(ch);
                }
                ',' if !in_quotes => {
                    if !current.trim().is_empty() {
                        parts.push(current.trim().to_string());
                    }
                    current.clear();
                }
                _ => {
                    current.push(ch);
                }
            }
        }
        if !current.trim().is_empty() {
            parts.push(current.trim().to_string());
        }
        
        for part in parts {
            if part == "exhaustive" {
                result.push((
                    Box::leak("exhaustive".to_string().into_boxed_str()) as &'static str,
                    Box::leak("true".to_string().into_boxed_str()) as &'static str,
                ));
            } else if let Some(eq_pos) = part.find('=') {
                let key = part[..eq_pos].trim();
                let value = part[eq_pos + 1..].trim().trim_matches('"');
                result.push((
                    Box::leak(key.to_string().into_boxed_str()) as &'static str,
                    Box::leak(value.to_string().into_boxed_str()) as &'static str,
                ));
            }
        }
        
        result
    }

    fn tokenize(input: &str) -> Vec<String> {
        let mut tokens = Vec::new();
        let mut current = String::new();
        let mut in_string = false;
        let mut paren_depth = 0;
        let mut chars = input.chars().peekable();
        
        while let Some(ch) = chars.next() {
            match ch {
                '"' => {
                    in_string = !in_string;
                    current.push(ch);
                }
                '(' if !in_string => {
                    // Check if the previous token was a colon (meaning this is a type annotation)
                    let prev_is_colon = !tokens.is_empty() && tokens.last() == Some(&":".to_string());
                    
                    // If we're in a tuple type or this starts a type annotation, include the paren
                    if paren_depth > 0 || prev_is_colon {
                        paren_depth += 1;
                        current.push(ch);
                    } else {
                        // This is a metadata or grouping paren
                        if !current.trim().is_empty() {
                            tokens.push(current.trim().to_string());
                            current.clear();
                        }
                        tokens.push(ch.to_string());
                    }
                }
                ')' if !in_string => {
                    if paren_depth > 0 {
                        paren_depth -= 1;
                        current.push(ch);
                    } else {
                        if !current.trim().is_empty() {
                            tokens.push(current.trim().to_string());
                            current.clear();
                        }
                        tokens.push(ch.to_string());
                    }
                }
                '{' | '}' | '[' | ']' | ',' | '=' | ':' if !in_string && paren_depth == 0 => {
                    if !current.trim().is_empty() {
                        tokens.push(current.trim().to_string());
                        current.clear();
                    }
                    tokens.push(ch.to_string());
                }
                c if c.is_whitespace() && !in_string && paren_depth == 0 => {
                    if !current.trim().is_empty() {
                        tokens.push(current.trim().to_string());
                        current.clear();
                    }
                }
                _ => {
                    current.push(ch);
                }
            }
        }
        
        if !current.trim().is_empty() {
            tokens.push(current.trim().to_string());
        }
        
        tokens
    }

    fn parse_field_tokens(tokens: &[String], i: &mut usize) -> Vec<(&'static str, &'static str)> {
        let mut fields = Vec::new();

        while *i < tokens.len() && tokens[*i] != "]" {
            if tokens[*i] == "," {
                *i += 1;
                continue;
            }

            let field_name = tokens[*i].clone();
            *i += 1;

            if *i < tokens.len() && tokens[*i] == ":" {
                *i += 1;

                // Collect all tokens that form the field type, respecting
                // `<>` depth so that `Vec < Ref < Fact > >` is consumed
                // as one unit and not split on the inner tokens.
                let mut type_tokens: Vec<String> = Vec::new();
                let mut depth = 0usize;

                while *i < tokens.len() {
                    let tok = &tokens[*i];
                    if (tok == "," || tok == "]") && depth == 0 {
                        break;
                    }
                    match tok.as_str() {
                        "<" => { depth += 1; type_tokens.push(tok.clone()); *i += 1; }
                        ">" => {
                            type_tokens.push(tok.clone());
                            if depth > 0 { depth -= 1; }
                            *i += 1;
                        }
                        _ => { type_tokens.push(tok.clone()); *i += 1; }
                    }
                }

                // Reconstruct the type string, stripping spaces that
                // stringify! injects around `<` and `>`.
                // Since tokenize() does not split on `<` and `>`, generic
                // types like `Vec<Ref<Fact>>` arrive as a single token and
                // the depth tracking never fires. The `]` that closes the
                // field list therefore ends up appended as a bare token.
                // Strip it (and any trailing whitespace) from the last token.
                if let Some(last) = type_tokens.last_mut() {
                    *last = last.trim_end_matches(']').trim().to_string();
                }
                type_tokens.retain(|t| !t.is_empty());
                let raw = type_tokens.join("");
                let field_type = {
                    let bytes = raw.as_bytes();
                    let mut s = String::with_capacity(raw.len());
                    let mut idx = 0;
                    while idx < bytes.len() {
                        let c = bytes[idx] as char;
                        if c == ' ' {
                            // Drop space before `<`
                            let mut j = idx + 1;
                            while j < bytes.len() && bytes[j] == b' ' { j += 1; }
                            let next = bytes.get(j).copied().unwrap_or(0) as char;
                            if next == '<' || next == '>' {
                                idx += 1;
                                continue;
                            }
                            s.push(' ');
                        } else if c == '<' {
                            s.push('<');
                            idx += 1;
                            // Drop spaces immediately after `<`
                            while idx < bytes.len() && bytes[idx] == b' ' { idx += 1; }
                            continue;
                        } else if c == '>' {
                            // Drop spaces immediately before `>` (already handled above)
                            s.push('>');
                        } else {
                            s.push(c);
                        }
                        idx += 1;
                    }
                    s
                };

                fields.push((
                    Box::leak(field_name.into_boxed_str()) as &'static str,
                    Box::leak(field_type.into_boxed_str()) as &'static str,
                ));
            }
        }

        if *i < tokens.len() && tokens[*i] == "]" {
            *i += 1;
        }

        fields
    }

    fn parse_variant_tokens(
        tokens: &[String], 
        i: &mut usize, 
        variants: &mut Vec<VariantInfo>, 
        parse_meta: &dyn Fn(&str) -> Vec<(&'static str, &'static str)>, 
        parse_field_tokens: &dyn Fn(&[String], &mut usize) -> Vec<(&'static str, &'static str)>
    ) {
        while *i < tokens.len() {
            // Stop if we hit a closing brace
            if tokens[*i] == "}" {
                break;
            }
            
            if tokens[*i] == "," {
                *i += 1;
                continue;
            }
            
            let variant_name = tokens[*i].clone();
            if variant_name.is_empty() {
                *i += 1;
                continue;
            }
            
            *i += 1;
            
            let meta = if *i < tokens.len() && tokens[*i] == "(" {
                *i += 1;
                let mut meta_str = String::new();
                let mut depth = 1;
                while *i < tokens.len() && depth > 0 {
                    if tokens[*i] == "(" {
                        depth += 1;
                    } else if tokens[*i] == ")" {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    if !meta_str.is_empty() {
                        meta_str.push(' ');
                    }
                    meta_str.push_str(&tokens[*i]);
                    *i += 1;
                }
                if *i < tokens.len() && tokens[*i] == ")" {
                    *i += 1;
                }
                parse_meta(&meta_str)
            } else {
                vec![]
            };
            
            if *i < tokens.len() && tokens[*i] == "=" {
                *i += 1;
                if *i < tokens.len() && tokens[*i] == "[" {
                    *i += 1;
                    let fields = parse_field_tokens(tokens, i);
                    variants.push(VariantInfo::Variant {
                        name: Box::leak(variant_name.into_boxed_str()) as &'static str,
                        meta,
                        fields,
                    });
                }
            } else if *i < tokens.len() && tokens[*i] == "{" {
                *i += 1;
                let mut sub_variants = Vec::new();
                parse_variant_tokens(tokens, i, &mut sub_variants, parse_meta, parse_field_tokens);
                if *i < tokens.len() && tokens[*i] == "}" {
                    *i += 1;
                }
                variants.push(VariantInfo::GroupVariant {
                    name: Box::leak(variant_name.into_boxed_str()) as &'static str,
                    meta,
                    sub_variants,
                });
            } else {
                variants.push(VariantInfo::Variant {
                    name: Box::leak(variant_name.into_boxed_str()) as &'static str,
                    meta,
                    fields: vec![],
                });
            }
        }
    }

    fn parse_variants(
        input: &str, 
        parse_meta: &dyn Fn(&str) -> Vec<(&'static str, &'static str)>, 
        parse_field_tokens: &dyn Fn(&[String], &mut usize) -> Vec<(&'static str, &'static str)>
    ) -> Vec<VariantInfo> {
        let mut variants = Vec::new();
        let input = input.trim();
        
        if input.is_empty() {
            return variants;
        }
        
        let tokens = tokenize(input);
        parse_variant_tokens(&tokens, &mut 0, &mut variants, parse_meta, parse_field_tokens);
        
        variants
    }

    fn type_gen(info: EnumInfo) -> String {
        let mut output = String::new();
        
        // Collect all parent trait names in the hierarchy
        fn collect_parent_traits(variants: &[VariantInfo], parents: &mut Vec<String>) {
            for variant in variants {
                if let VariantInfo::GroupVariant { name, sub_variants, .. } = variant {
                    parents.push(format!("{name}TypeTrait"));
                    collect_parent_traits(sub_variants, parents);
                }
            }
        }
        
        fn generate_single_enum(
            type_name: &str,
            variants: &[VariantInfo],
            display: &str,
            description: &str,
            exhaustive: bool,
            parent_traits: &[String]
        ) -> String {
            // Generate variant definitions for the enum
            let mut variant_defs = Vec::new();
            for variant in variants {
                match variant {
                    VariantInfo::Variant { name, fields, meta } => {
                        let meta_map: std::collections::HashMap<&str, &str> = meta.iter().copied().collect();
                        let var_description = meta_map.get("description").unwrap_or(&"");
                        
                        let doc_attr = if !var_description.is_empty() {
                            format!("#[doc = \"{var_description}\"]\n    ")
                        } else {
                            String::new()
                        };
                        
                        let variant_def = if fields.is_empty() {
                            format!("{name}")
                        } else {
                            let field_list: Vec<String> = fields.iter()
                                .map(|(fname, ftype)| format!("{fname}: {ftype}"))
                                .collect();
                            format!("{name} {{ {} }}", field_list.join(", "))
                        };
                        
                        variant_defs.push(format!("{doc_attr}{variant_def}"));
                    }
                    VariantInfo::GroupVariant { name, meta, .. } => {
                        let meta_map: std::collections::HashMap<&str, &str> = meta.iter().copied().collect();
                        let var_description = meta_map.get("description").unwrap_or(&"");
                        
                        let doc_attr = if !var_description.is_empty() {
                            format!("#[doc = \"{var_description}\"]\n    ")
                        } else {
                            String::new()
                        };
                        
                        variant_defs.push(format!("{doc_attr}{name}({name}Type)"));
                    }
                }
            }

            if !exhaustive {
                variant_defs.push("Other {name: String, value: Option<String>}".to_string());
            }
            
            let variants_str = variant_defs.join(",\n    ");
            
            // Generate children TypeDescriptors
            let mut children_code = Vec::new();
            for variant in variants {
                match variant {
                    VariantInfo::Variant { name, meta, fields } => {
                        let meta_map: std::collections::HashMap<&str, &str> = meta.iter().copied().collect();
                        let var_display = meta_map.get("display").unwrap_or(&"");
                        let var_description = meta_map.get("description").unwrap_or(&"");
                        
                        // Generate fields vector
                        let fields_code = if fields.is_empty() {
                            "Vec::new()".to_string()
                        } else {
                            let field_descriptors: Vec<String> = fields.iter()
                                .map(|(fname, ftype)| {
                                    format!(
                                        "FieldDescriptor {{\n                    name: \"{fname}\".to_string(),\n                    field_type: \"{ftype}\".to_string()\n                }}"
                                    )
                                })
                                .collect();
                            format!("vec![\n                {}\n            ]", field_descriptors.join(",\n                "))
                        };
                        
                        children_code.push(format!(
                            "TypeDescriptor {{\n                name: \"{name}\".to_string(),\n                display: \"{var_display}\".to_string(),\n                description: \"{var_description}\".to_string(),\n                exhaustive: true,\n                fields: {fields_code},\n                children: Vec::new()\n            }}"
                        ));
                    }
                    VariantInfo::GroupVariant { name, meta, .. } => {
                        let meta_map: std::collections::HashMap<&str, &str> = meta.iter().copied().collect();
                        let var_display = meta_map.get("display").unwrap_or(&"");
                        let var_description = meta_map.get("description").unwrap_or(&"");
                        let var_exhaustive = meta_map.get("exhaustive").map(|&v| v == "true").unwrap_or(false);
                        
                        // GroupVariants reference their nested type's descriptor
                        children_code.push(format!(
                            "TypeDescriptor {{\n                name: \"{name}\".to_string(),\n                display: \"{var_display}\".to_string(),\n                description: \"{var_description}\".to_string(),\n                exhaustive: {var_exhaustive},\n                fields: Vec::new(),\n                children: {name}Type::descriptor().children\n            }}"
                        ));
                    }
                }
            }
            
            let children_str = if children_code.is_empty() {
                "Vec::new()".to_string()
            } else {
                format!("vec![\n            {}\n        ]", children_code.join(",\n            "))
            };
            
            let enum_doc = if !description.is_empty() {
                format!("#[doc = \"{description}\"]\n")
            } else {
                String::new()
            };
            
            let trait_name = type_name.to_string() + "Trait";
            let base_name = type_name.trim_end_matches("Type");
            
            // Generate parent trait implementations
            let parent_trait_impls = if parent_traits.is_empty() {
                String::new()
            } else {
                parent_traits.iter()
                    .map(|parent_trait| format!("impl {parent_trait} for {type_name} {{}}"))
                    .collect::<Vec<_>>()
                    .join("\n")
                    + "\n\n"
            };
            
            format!(
                r#"
#[derive(Serialize, Deserialize, Debug, Clone)]
{enum_doc}pub enum {type_name} {{
    {variants_str}
}}

pub(crate) trait {trait_name} {{}}
impl {trait_name} for {type_name} {{}}

{parent_trait_impls}impl HasDescriptor for {type_name} {{
    fn descriptor() -> TypeDescriptor {{
        TypeDescriptor {{
            name: "{base_name}".to_string(),
            display: "{display}".to_string(),
            description: "{description}".to_string(),
            exhaustive: {exhaustive},
            fields: Vec::new(),
            children: {children_str}
        }}
    }}
}}
"#
            )
        }
        
        // Generate nested enums first (depth-first) and collect parent traits
        fn generate_nested_enums(
            variants: &[VariantInfo], 
            output: &mut String,
            parent_traits: &[String]
        ) {
            for variant in variants {
                if let VariantInfo::GroupVariant { name, meta, sub_variants } = variant {
                    // Add current trait to parent traits for children
                    let mut current_parents = parent_traits.to_vec();
                    current_parents.push(format!("{name}TypeTrait"));
                    
                    // Recursively generate nested enums with accumulated parent traits
                    generate_nested_enums(sub_variants, output, &current_parents);
                    
                    // Generate this group's enum with the parent traits it inherited
                    let type_name = format!("{name}Type");
                    let meta_map: std::collections::HashMap<&str, &str> = meta.iter().copied().collect();
                    let display = meta_map.get("display").unwrap_or(&"");
                    let description = meta_map.get("description").unwrap_or(&"");
                    let exhaustive = meta_map.get("exhaustive").map(|&v| v == "true").unwrap_or(false);
                    
                    output.push_str(&generate_single_enum(&type_name, sub_variants, display, description, exhaustive, parent_traits));
                }
            }
        }
        
        // Generate nested enums first
        let root_trait = format!("{}TypeTrait", info.name);
        let parent_traits = vec![root_trait];
        generate_nested_enums(&info.variants, &mut output, &parent_traits);
        
        // Generate the main enum
        let map: std::collections::HashMap<&str, &str> = info.meta.into_iter().collect();
        let display = map.get("display").unwrap_or(&"");
        let description = map.get("description").unwrap_or(&"");
        let exhaustive = map.get("exhaustive").map(|&v| v == "true").unwrap_or(false);
        let type_name = format!("{}Type", info.name);
        
        output.push_str(&generate_single_enum(&type_name, &info.variants, display, description, exhaustive, &[]));
        
        output
    }

    let name = stringify!($name);
    let meta_str = stringify!($($meta)*);
    let body_str = stringify!($($body)*);
    
    let meta = parse_meta(meta_str);
    let variants = parse_variants(body_str, &parse_meta, &parse_field_tokens);
    
    let enum_info = EnumInfo {
        name,
        meta,
        variants,
    };

    eprintln!("=== PARSED ENUM INFO ===");
    eprintln!("{:#?}", enum_info);
    eprintln!("========================");
    
    let output = type_gen(enum_info);
    eprintln!("=== GENERATED OUTPUT ===");
    eprintln!("{}", output);
    eprintln!("========================");
    output
}

#[cfg(test)]
mod test {
    use super::*;

    types!(
        Example (display = "...", description = "...", exhaustive) {
            A (display = "Example A", description = "Description for A") = [field1: i32, field2: String]
            B {
                C = [x: f64]
                D {
                    F = [limit: (usize, usize)]
                }
            }
            E (exhaustive)
        }
    );

    #[test]
    fn main() {
        println!("{:#?}", ExampleType::descriptor());
    }
}