/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! This library implements a variant of the [GEDCOM X Conceptual Model](https://github.com/FamilySearch/gedcomx/blob/master/specifications/conceptual-model-specification.md).
//!
//! The changes made to the specification are document in the file `GEDCOMX-CHANGES.md` found in the root of this project.

use serde::{Serialize, Deserialize, Serializer, Deserializer};
use fluent_uri::Uri;
use language_tags::LanguageTag;
use vec1::Vec1;
use gedcomx_date::DateRepr;

/// Represents hierarchial type information which can be serialized.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeDescriptor {
    pub name: String,
    pub display: String,
    pub description: String,
    pub exhaustive: bool,
    pub children: Vec<TypeDescriptor>,
}

/// Implemented for enumerated values to provide access to its type hierarchy.
pub trait HasDescriptor {
    /// Returns the type description for a Rust type.
    fn descriptor() -> TypeDescriptor;
    
    /// Returns the type description for an instance of a Rust type.
    fn get_descriptor(&self) -> TypeDescriptor {
        Self::descriptor()
    }
}

#[crabtime::function]
fn crab_types(
    pattern!($name:ident, $opts:tt, $children:tt): _
) {
    #[derive(Debug, Clone)]
    struct TypeOptions {
        display: Option<String>,
        description: Option<String>,
        exhaustive: bool,
    }

    #[derive(Debug, Clone)]
    struct TypeDesc {
        name: String,
        options: TypeOptions,
        children: Vec<TypeDesc>,
        has_braces: bool, // Track whether this was declared with {} or not
    }

    /// Parse bracketed options like `[exhaustive, display = "Test", description = "foo"]`
    /// Now properly handles commas inside quoted strings
    fn parse_bracketed_opts(opts_str: &str) -> TypeOptions {
        let trimmed = opts_str.trim();
        let inner = trimmed
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(trimmed);

        let mut display = None;
        let mut description = None;
        let mut exhaustive = false;

        // Split by commas, but respect quotes
        let parts = split_respecting_quotes(inner, ',');

        for opt in parts {
            let opt = opt.trim();
            if opt.is_empty() { continue; }

            if opt == "exhaustive" {
                exhaustive = true;
            } else if let Some(val) = opt.strip_prefix("display =") {
                let trimmed = val.trim();
                // Remove surrounding quotes if present
                let unquoted = if trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2 {
                    &trimmed[1..trimmed.len()-1]
                } else {
                    trimmed
                };
                display = Some(unquoted.to_string());
            } else if let Some(val) = opt.strip_prefix("description =") {
                let trimmed = val.trim();
                // Remove surrounding quotes if present  
                let unquoted = if trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2 {
                    &trimmed[1..trimmed.len()-1]
                } else {
                    trimmed
                };
                description = Some(unquoted.to_string());
            }
        }

        TypeOptions { display, description, exhaustive }
    }

    /// Split a string by delimiter, but respect quoted strings
    fn split_respecting_quotes(s: &str, delimiter: char) -> Vec<String> {
        let mut result = vec![];
        let mut current = String::new();
        let mut in_quotes = false;
        let mut chars = s.chars().peekable();

        while let Some(c) = chars.next() {
            if c == '"' {
                in_quotes = !in_quotes;
                current.push(c);
            } else if c == delimiter && !in_quotes {
                if !current.trim().is_empty() {
                    result.push(current.clone());
                }
                current.clear();
            } else {
                current.push(c);
            }
        }

        if !current.trim().is_empty() {
            result.push(current);
        }

        result
    }

    /// Recursively parse children token string into TypeDesc tree
    fn parse_children(children_str: &str) -> Vec<TypeDesc> {
        let children_tokens = children_str
            .trim()
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(children_str);

        if children_tokens.is_empty() {
            return vec![];
        }

        // First, remove comments from the input
        let mut cleaned = String::new();
        let mut chars = children_tokens.chars().peekable();
        
        while let Some(c) = chars.next() {
            if c == '/' {
                if let Some(&'/') = chars.peek() {
                    // Found //, skip until end of line
                    chars.next(); // consume second /
                    while let Some(nc) = chars.next() {
                        if nc == '\n' {
                            cleaned.push('\n'); // preserve newline
                            break;
                        }
                    }
                    continue;
                }
            }
            cleaned.push(c);
        }

        let mut result = vec![];
        let mut current = String::new();
        let mut parens = 0;
        let mut braces = 0;
        let mut in_quotes = false;

        // Split tokens at commas, ignoring commas inside () or {} or ""
        for c in cleaned.chars() {
            match c {
                '"' => {
                    in_quotes = !in_quotes;
                    current.push(c);
                }
                '(' => { 
                    parens += 1; 
                    current.push(c); 
                }
                ')' => { 
                    parens -= 1; 
                    current.push(c); 
                }
                '{' => { 
                    braces += 1; 
                    current.push(c); 
                }
                '}' => { 
                    braces -= 1; 
                    current.push(c); 
                }
                ',' => {
                    if parens == 0 && braces == 0 && !in_quotes {
                        let token = current.trim();
                        if !token.is_empty() {
                            result.push(token.to_string());
                        }
                        current.clear();
                    } else {
                        current.push(c);
                    }
                }
                _ => current.push(c),
            }
        }

        if !current.trim().is_empty() {
            result.push(current.trim().to_string());
        }

        // Parse each child token
        result.into_iter().map(|token| {
            let token = token.trim();

            // Name is everything before '(' or '{'
            let name_end = token.find('(')
                .or_else(|| token.find('{'))
                .unwrap_or(token.len());
            let name = token[..name_end].trim().to_string();

            // Check if this token has braces (even if empty)
            let has_braces = token.contains('{');

            // Options inside parentheses - need to find MATCHING closing paren
            let options = if let Some(start) = token.find('(') {
                // Find the matching ')' by counting parens, respecting quotes
                let mut paren_count = 0;
                let mut in_quotes = false;
                let mut end_pos = None;
                
                for (i, c) in token[start..].char_indices() {
                    match c {
                        '"' => in_quotes = !in_quotes,
                        '(' if !in_quotes => paren_count += 1,
                        ')' if !in_quotes => {
                            paren_count -= 1;
                            if paren_count == 0 {
                                end_pos = Some(start + i);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                
                if let Some(end) = end_pos {
                    parse_bracketed_opts(&token[start + 1..end])
                } else {
                    TypeOptions { display: None, description: None, exhaustive: false }
                }
            } else {
                TypeOptions { display: None, description: None, exhaustive: false }
            };

            // Nested children inside braces
            let children = if let Some(start) = token.find('{') {
                if let Some(end) = token.rfind('}') {
                    parse_children(&token[start + 1..end])
                } else {
                    vec![]
                }
            } else {
                vec![]
            };

            TypeDesc { name, options, children, has_braces }
        }).collect()
    }

    // Parse parent
    let parent_name = stringify!($name);
    let parent_options = parse_bracketed_opts(&stringify!($opts));
    let children = parse_children(&stringify!($children));

    let parent = TypeDesc {
        name: parent_name.to_string(),
        options: parent_options,
        children,
        has_braces: true, // Root always has braces
    };

    fn generate_enums(desc: &TypeDesc, is_root: bool) -> String {
        let mut output = String::new();

        // 1️⃣ Generate enums for all children first (bottom-up)
        for child in &desc.children {
            output.push_str(&generate_enums(child, false));
        }

        // 2️⃣ Determine if this node should generate an enum
        // - TRUE LEAVES (no braces): Don't generate enum (e.g., CharacterRegion)
        // - EMPTY BRANCHES (empty braces {}): Generate empty enum with just Other (e.g., Degree {})
        // - NON-EMPTY BRANCHES: Generate enum with children
        // - ROOT TYPES: Always generate (even if no children)
        
        let is_true_leaf = desc.children.is_empty() && !desc.has_braces && !is_root;
        
        if is_true_leaf {
            return output; // Skip true leaves
        }

        // 3️⃣ Generate enum for this node
        let enum_name = format!("{}Type", desc.name);

        let description = desc.options.description.as_deref().unwrap_or("");
        let display = desc.options.display.as_deref().unwrap_or("");
        let exhaustive = desc.options.exhaustive;
        let mut derives = vec!["Clone", "Debug"];
        if exhaustive {
            derives.push("Serialize");
            derives.push("Deserialize");
        }
        let derives = derives.join(",");

        let variants_code = if exhaustive {
            // Exhaustive: variants without Other
            if desc.children.is_empty() {
                // Empty exhaustive enum - this might be an error case, but generate empty enum
                String::new()
            } else {
                desc.children.iter().map(|child| {
                    let doc = child.options.description.as_deref().unwrap_or("");
                    let doc_comment = if doc.is_empty() {
                        String::new()
                    } else {
                        format!("/// {}\n        ", doc)
                    };
                    // Only include child type if it has braces (is a branch, not a leaf)
                    let variant = if child.has_braces {
                        let child_type_name = format!("{}Type", child.name);
                        format!("{}({})", child.name, child_type_name)
                    } else {
                        child.name.clone()
                    };
                    format!("{}{}", doc_comment, variant)
                }).collect::<Vec<_>>().join(",\n        ")
            }
        } else {
            // Non-exhaustive: add Other(String) at the end
            if desc.children.is_empty() {
                // Empty type - just Other variant
                "/// Catch-all variant for user-defined values.\n        Other(String)".to_string()
            } else {
                let mut variant_strings = desc.children.iter().map(|child| {
                    let doc = child.options.description.as_deref().unwrap_or("");
                    let doc_comment = if doc.is_empty() {
                        String::new()
                    } else {
                        format!("/// {}\n        ", doc)
                    };
                    // Only include child type if it has braces (is a branch, not a leaf)
                    let variant = if child.has_braces {
                        let child_type_name = format!("{}Type", child.name);
                        format!("{}({})", child.name, child_type_name)
                    } else {
                        child.name.clone()
                    };
                    format!("{}{}", doc_comment, variant)
                }).collect::<Vec<_>>();

                variant_strings.push("/// Catch-all variant for user-defined values.\n        Other(String)".to_string());
                variant_strings.join(",\n        ")
            }
        };

        // 4️⃣ Generate child descriptors recursively
        let child_descriptors: Vec<String> = desc.children.iter().map(|child| {
            if !child.has_braces {
                // True leaf → just describe the leaf
                let display_escaped = child.options.display.as_deref().unwrap_or("").replace("\\", "\\\\").replace("\"", "\\\"");
                let description_escaped = child.options.description.as_deref().unwrap_or("").replace("\\", "\\\\").replace("\"", "\\\"");
                format!(
                    "TypeDescriptor {{ name: \"{}\".to_string(), display: \"{}\".to_string(), description: \"{}\".to_string(), exhaustive: {}, children: vec![] }}",
                    child.name,
                    display_escaped,
                    description_escaped,
                    child.options.exhaustive
                )
            } else {
                // Branch (even if empty) → call descriptor recursively
                let child_type_name = format!("{}Type", child.name);
                format!("{}::descriptor()", child_type_name)
            }
        }).collect();

        let children_str = child_descriptors.join(", ");

        let description_escaped = description.replace("\\", "\\\\").replace("\"", "\\\"");
        let display_escaped = display.replace("\\", "\\\\").replace("\"", "\\\"");

        output.push_str(&format!(
            r#"
                /// {description}
                #[derive({derives})]
                pub enum {enum_name} {{
        {variants_code}
    }}

                impl HasDescriptor for {enum_name} {{
                    fn descriptor() -> TypeDescriptor {{
                        TypeDescriptor {{
                            name: "{enum_name}".to_string(),
                            display: "{display_escaped}".to_string(),
                            description: "{description_escaped}".to_string(),
                            exhaustive: {exhaustive},
                            children: vec![{children_str}]
                        }}
                    }}
                }}
            "#,
            description = description,
            derives = derives,
            enum_name = enum_name,
            variants_code = variants_code,
            display_escaped = display_escaped,
            description_escaped = description_escaped,
            exhaustive = exhaustive,
            children_str = children_str,
        ));

        // Add custom Serialize/Deserialize impls for non-exhaustive enums
        if !exhaustive {
            // Build match arms - need to handle both simple and tuple variants
            let known_matches = desc.children.iter()
                .map(|child| {
                    if !child.has_braces {
                        format!(r#""{}" => Ok({enum_name}::{}),"#, child.name, child.name, enum_name=enum_name)
                    } else {
                        // For nested types, we can't deserialize them from a simple string
                        // This is actually a problem - we need nested deserialization
                        format!(r#""{}" => Err(serde::de::Error::custom("Nested type deserialization not supported via string")),"#, child.name)
                    }
                })
                .collect::<Vec<_>>()
                .join("\n                                        ");

            output.push_str(&format!(
                r#"
                    impl serde::Serialize for {enum_name} {{
                        fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
                        where S: Serializer {{
                            match self {{
                                {enum_name}::Other(s) => serializer.serialize_str(s),
                                _ => {{
                                    // For debug representation, format the variant
                                    let debug_str = format!("{{:?}}", self);
                                    serializer.serialize_str(&debug_str)
                                }}
                            }}
                        }}
                    }}

                    impl<'de> serde::Deserialize<'de> for {enum_name} {{
                        fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
                        where D: Deserializer<'de> {{
                            struct EnumVisitor;
                            impl<'de> serde::de::Visitor<'de> for EnumVisitor {{
                                type Value = {enum_name};

                                fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {{
                                    formatter.write_str("a string or known variant")
                                }}

                                fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
                                where E: serde::de::Error {{
                                    match v {{
                                        {known_matches}
                                        other => Ok({enum_name}::Other(other.to_string())),
                                    }}
                                }}
                            }}
                            deserializer.deserialize_str(EnumVisitor)
                        }}
                    }}
            "#,
                enum_name = enum_name,
                known_matches = known_matches
            ));
        }

        // Return generated code
        output
    }

    let enum_code = generate_enums(&parent, true);

    crabtime::output! {
        {{enum_code}}
    }
}

macro_rules! types {
    // Node with children
    ($name:ident ($($opts:tt)*) { $( $child:ident $( ( $($copts:tt)* ) )? $( { $($grand:tt)* } )? ),* $(,)? }) => {
        // Pass full child info as children
        crab_types!($name, [$($opts)*], [ $( $child $( ( $($copts)* ) )? $( { $($grand)* } )? ),* ]);
    };
}

types!(
    Identifier (display = "Identifier Types") {
        Primary (display = "test", description = "A primary identifier for a genealogical resource."),
        Authority (description = "An identifier for a resource in an external system."),
        Deprecated (description = "An identifier which has been replaced but remains valid for a genealogical resource.")
    }
);

/// Represents the identifier of a genealogical resource.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Identifier {
    pub r#type: IdentifierType,
    pub value: Uri<String>
}

/// Represents a literal text value with cultural context.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct TextValue {
    pub lang: Option<LanguageTag>,
    pub value: String,
}

types!(
    Qualifier (display = "Qualifiers") {
        // Exhaustive because each requires a custom format to be accepted by the application. There is no way to allow the user to define how to accept additional qualifiers here.
        SourceReferenceQualifier (display = "Source Reference Qualifiers", exhaustive) {
            CharacterRegion (display = "Character Region", description = "A region of text in a digital document."),
            RectangleRegion (display = "Rectangle Region", description = "A rectangular region of a digital image."),
            TimeRegion (display = "Time Region", description = "An interval of time in a digital audio or video recording."),
            Page (description = "A single page in a document, referencing the absolute page number, disregarding any custom pagination in the document.")
        },
        // Exhaustive because each requires a different sort of value: age is a number, cause is a ConstrainedValue, religion is a ConstrainedValue, transport might be a ConstrainedValue, and NonConsenual is a flag.
        FactQualifier (display = "Fact Qualifiers", exhaustive) {
            Age (description = "The age of the person at the event described by the fact."),
            Cause (description = "The cause of a fact, for example a cause of death."),
            Religion (description = "The religion associated with this fact, especially for baptism, confirmation, etc."),
            Transport (description = "The type of transportation associated with a fact which describes a move."),
            NonConsensual (name = "Non-consensual", description = "An indicator that the event occurred non-consensually, for example under enslavement.")
        },
        // Non-exhaustive because it does not matter to the application as, besides RootName, each is a flag. User-defined qualifiers obviously can only add additional flags.
        NamePartQualifier (display = "Name Part Qualifiers") {
            Title (description = "A designator for honorifics (Dr., Rev., His Majesty), ranks (Colonel, President, Governor, Senator), positions (Chief, King), and other titles (PhD, MD)."),
            Primary (description = "A designator for the name of most prominence among names of that type."),
            Secondary (description = "A designator for the names of non-primary importance among names of that type."),
            Middle (description = "A designator for a middle name in cultures which utilize the concept."),
            Familiar (description = "A designator for a familiar name or nick name."),
            Religious (description = "A designator for a name given for religious purposes."),
            Family (description = "A designator for a name associated with a particular family, clan, tribe, etc."),
            Maiden (description = "A designator given for a woman's original surname after adopting a new surname upon marriage."),
            Patronymic (description = "A designator for a name derived from that of the father or other paternal ancestor."),
            Matronymic (description = "A designator for a name derived from that of the mother or other maternal ancestor."),
            Geographic (description = "A designator for a name derived from associated geography."),
            Occupational (description = "A designator for a name derived from one's occupation."),
            Characteristic (description = "A designator for a name derived from a characteristic."),
            Postnom (description = "A name mandated by law for populations from Congo Free State / Belgian Congo / Congo / Democratic Republic of Congo (formerly Zaire)."),
            Particle (description = "A grammatical designation for articles (a, the, dem, las, el, etc.), prepositions (of, from, aus, zu, op, etc.), initials, annotations (e.g. twin, wife of, infant, unknown), comparators (e.g. Junior, Senior, younger, little), ordinals (e.g. III, eighth), descendancy words (e.g. ben, ibn, bat, bin, bint, bar), and conjunctions (e.g. and, or, nee, ou, y, o, ne, &)."),
            RootName (display = "Root Name", description = "The \"root\" of a name part as distinguished from prefixes or suffixes. For example, the root of the Polish name \"Wilkówna\" is \"Wilk\". Note that the [`Qualifier`] value **must** be set to this root.")
        }
    }
);

/// Represents additional data, annotations, or tags to other data.
///
/// Generic parameter `T` **must** be in the [`QualifierType`] hierarchy.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Qualifier<T> {
    pub r#type: T,
    pub value: Option<String>,
}

/// Represents an account on an online service.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct OnlineAccount {
    pub service_homepage: Uri<String>,
    pub account_name: String,
}

/// Represents a street or postal address.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Address {
    pub value: Option<String>,
    pub city: Option<String>,
    pub country: Option<String>,
    pub postal_code: Option<String>,
    pub state_or_province: Option<String>,
    pub street: Option<String>,
    pub street2: Option<String>,
    pub street3: Option<String>,
    pub street4: Option<String>,
    pub street5: Option<String>,
    pub street6: Option<String>,
}

types!(
    Gender () {
        Male,
        Female,
        Intersex,
        Unknown
    }
);

/// Represents the gender of a person.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Gender {
    pub r#type: GenderType,
    pub conclusion: Box<Conclusion>,
}

types!(
    Name (display = "Name Types") {
        BirthName (display = "Birth Name", description = "A name given at birth."),
        MarriedName (display = "Married Name", description = "A name adopted at marriage."),
        AlsoKnownAs (display = "Also Known As"),
        Nickname,
        AdoptiveName (display = "Adoptive Name", description = "Name given at adoption."),
        FormalName (display = "Formal Name", description = "A formal or governmental name, as distinguished from a name more commonly used."),
        ReligiousName (display = "Religious Name", description = "A name given at a religious rite or ceremony.")
    }
);

types!(
    NamePart (display = "Name Part Types") {
        Prefix,
        Suffix,
        Given,
        Surname
    }
);

/// Models a portion of a full name.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct NamePart {
    pub r#type: Option<NamePartType>,
    pub value: String,
    pub qualifiers: Vec<Qualifier<NamePartQualifierType>>,
}

/// Represents a representation of a full name within a given cultural context.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct NameForm {
    pub lang: Option<LanguageTag>,
    pub full_text: Option<String>,
    pub parts: Vec<NamePart>,
}

/// Represents a single variant of a person's name made up of [`NameForm`]s which represent the same name in different contexts.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Name {
    pub r#type: Option<NameType>,
    pub name_forms: Vec1<NameForm>,
    pub date: Option<Date>,
    #[serde(flatten)]
    pub conclusion: Conclusion,
}

types!(
    PlaceDescription (display = "Place Description Types") {}
);

/// Describes a place in a given snapshot of time.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PlaceDescription {
    pub names: Vec1<TextValue>,
    pub r#type: Option<PlaceDescriptionType>,
    pub place: Option<Uri<String>>,
    pub jurisdiction: Option<Box<PlaceDescription>>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub address: Option<Address>,
    pub temporal_description: Option<Date>,
    pub spatial_description: Option<Uri<String>>,
    #[serde(flatten)]
    pub subject: Subject,
}

types!(
    Fact (display = "Fact Types") {
        PersonFact (display = "Personal Fact Types") {
            Adoption,
            AdultChristening (display = "Adult Christening"),
            Amnesty,
            AncestralHall (display = "Ancestral Hall", description = "An ancestral hall refers to a location where the early ancestors of a person originated."),
            AncestralPoem (display = "Ancestral Poem", description = "An ancestral poem comprises the \"generation characters\" which are shared between members of the same generation."),
            Apprenticeship,
            Arrest,
            Award,
            Baptism,
            BarMitzvah (display = "Bar Mitzvah"),
            BatMitzvah (display = "Bat Mitzvah"),
            Birth,
            BirthNotice (display = "Birth Notice"),
            Blessing,
            Branch,
            Burial,
            Caste,
            Census,
            Christening,
            Circumcision,
            Clan,
            Confirmation,
            Court,
            Cremation,
            Death,
            Education,
            EducationEnrollment (display = "Education Enrollment"),
            Emigration,
            Enslavement,
            Ethnicity,
            Excommunication,
            FirstCommunion (display = "First Communion"),
            Funeral,
            GenderChange (display = "Gender Change"),
            GenerationNumber (display = "Generation Number"),
            Graduation,
            Heimat,
            Immigration,
            Imprisonment,
            Inquest,
            LandTranscation (display = "Land Transaction"),
            Language,
            Living (description = "The manner in which a person earns a living."),
            MaritalStatus (display = "Marital Status"),
            Medical,
            MilitaryAward (display = "Military Award"),
            MilitaryDischarge (display = "Military Discharge"),
            MilitaryDraftRegistration (display = "Military Draft Registration"),
            MilitaryInduction (display = "Military Induction"),
            MilitaryService (display = "Military Service"),
            Mission,
            MoveFrom (display = "Move From"),
            MoveTo (display = "Move To"),
            MultipleBirth (display = "Multiple Birth", description = "Denotes this person was a twin, triple, etc."),
            NationalId (display = "National ID", description = "For example, a Social Security Number."),
            Nationality,
            Naturalization,
            NumberOfChildren (display = "Number of Children"),
            NumberOfMarriages (display = "Number of Marriages"),
            Obituary,
            OfficialPosition (display = "Official Position"),
            Occupation,
            Ordination,
            Pardon,
            PhysicalDescription (display = "Physical Description"),
            Probate,
            Property,
            Race,
            Religion,
            Residence,
            Retirement,
            Stillbirth,
            TaxAssessment (display = "Tax Assessment"),
            Tribe,
            Will,
            Visit,
            Yahrzeit
        },
        RelationshipFact () {
            CoupleFact () {
                Annulment,
                CommonLawMarriage (display = "Common Law Marriage"),
                CivilUnion (display = "Civil Union"),
                Divorce,
                DivorceFiling (display = "Divorce Filing"),
                DomesticPartnership (display = "Domestic Partnership"),
                Engagement,
                Marriage,
                MarriageBanns (display = "Marriage Banns"),
                MarriageContract (display = "Marriage Contract"),
                MarriageLicense (display = "Marriage License"),
                MarriageNotice (display = "Marriage Notice"),
                Separation
            },
            ParentChildFact () {
                AdoptiveParent (display = "Adoptive Parent"),
                BiologicalParent (display = "Biological Parent"),
                ChildOrder (display = "Child Order", description = "The number child this is for the parent."),
                EnteringHeir (display = "Entering Heir"),
                ExitingHeir (display = "Exiting Heir"),
                FosterParent (display = "Foster Parent"),
                GuardianParent (display = "Guardian Parent"),
                StepParent (display = "Step-parent"),
                SociologicalParent (display = "Sociological Parent"),
                SurrogateParent (display = "Surrogate Parent")
            }
        }
    }
);

/// Represents something which is held to be true about a particular [`Subject`].
///
/// Generic parameter `T` **must** be in the [`FactType`] hierarchy.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Fact<T> {
    pub r#type: T,
    pub date: Option<Date>,
    pub place: Option<PlaceReference>,
    pub value: Option<String>,
    pub qualifiers: Vec<Qualifier<FactQualifierType>>,
    #[serde(flatten)]
    pub conclusion: Conclusion,
}

/// Describes a particular person.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub private: Option<bool>,
    pub sex: Option<Gender>,
    pub names: Vec<Name>,
    pub facts: Vec<Fact<PersonFactType>>,
    pub subject: Box<Subject>,
}

/// Represents a person or organization which curates genealogical data.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Agent {
    pub id: Option<String>,
    pub identifiers: Vec1<Identifier>,
    pub names: Vec<TextValue>,
    pub homepage: Option<Uri<String>>,
    pub openid: Option<Uri<String>>,
    pub accounts: Vec<OnlineAccount>,
    pub emails: Vec<Uri<String>>,
    pub phones: Vec<Uri<String>>,
    pub addresses: Vec<Address>,
    pub person: Option<Box<Person>>,
}

/// Represents a genealogical date.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Date {
    /// How this date appears in the original source or claim.
    pub original: Option<String>,
    /// A normalization of this date according to the GEDCOM X Date Model. See [`gedcomx_date`] for details.
    pub formal: Option<DateRepr>,
}

/// Represents any information interpreted from sources.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Conclusion {
    pub id: Option<String>,
    pub lang: Option<LanguageTag>,
    pub sources: Vec<SourceReference>,
    pub analysis: Option<Box<Document>>,
    pub notes: Vec<Note>,
    pub confidence: Option<ConfidenceType>,
    pub attribution: Option<Attribution>,
}

/// Defines a reference to a [`SourceDescription`].
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SourceReference {
    pub description: Box<SourceDescription>,
    pub attribution: Option<Attribution>,
    pub qualifiers: Vec<Qualifier<SourceReferenceQualifierType>>,
}

/// Represents a source of genealogical information.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SourceDescription {
    pub id: Option<String>,
    pub resource_type: Option<ResourceType>,
    pub citations: Vec1<SourceCitation>,
    pub media_type: Option<String>,
    pub about: Option<Uri<String>>,
    pub mediator: Option<Agent>,
    pub publisher: Option<Agent>,
    pub authors: Vec<Agent>,
    pub sources: Vec<SourceReference>,
    pub analysis: Option<Document>,
    pub component_of: Option<SourceReference>,
    pub titles: Vec<TextValue>,
    pub notes: Vec<Note>,
    pub attribution: Option<Attribution>,
    pub rights: Vec<Uri<String>>,
    pub coverage: Option<Coverage>,
    pub descriptions: Vec<TextValue>,
    pub identifiers: Vec1<Identifier>,
    pub created: Option<isize>,
    pub modified: Option<isize>,
    pub published: Option<isize>,
    pub repository: Option<Agent>,
}

types!(
    Resource (display = "Resource Types") {
        Collection (description = "A collection of genealogical resources. A collection may contain physical artifacts (such as a collection of books in a library), records (such as the 1940 U.S. Census), or digital artifacts (such as an online genealogical application)."),
        PhysicalArtifact (display = "Physical Artifact"),
        DigitalArtifact (display = "Digital Artifact")
    }
);

/// Represents a source citation.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SourceCitation {
    pub lang: Option<LanguageTag>,
    /// A full bibliographic citation.
    pub value: String,
}

/// Models data which represents genealogical documents.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    #[serde(flatten)]
    pub conclusion: Conclusion,
    pub r#type: Option<DocumentType>,
    pub extracted: Option<bool>,
    pub text_type: Option<String>,
    pub text: String,
    pub attribution: Option<Attribution>,
}

types!(
    Document (display = "Document Types") {
        Abstract (description = "An abstract or summary of a document."),
        Transcription (description = "A transcription of a non-textual source."),
        Translation (description = "A translation of another document."),
        Analysis (description = "An analysis performed by a genealogical researcher.")
    }
);

/// Defines a note left by an [`Agent`].
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub lang: Option<LanguageTag>,
    pub subject: Option<String>,
    pub text: String,
    pub attribution: Option<Attribution>,
}

/// Models the data necessary to identify who made a contribution and their reasons to genealogical research.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Attribution {
    pub contributor: Option<Agent>,
    pub modified: Option<isize>,
    pub change_message: Option<String>,
    pub creator: Option<Agent>,
    pub created: Option<isize>,
}

/// Models the temporal or spatial coverage of a resource.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Coverage {
    pub spatial: Option<PlaceReference>,
    pub temporal: Option<Date>,
}

/// Defines a reference to a [`PlaceDescription`].
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PlaceReference {
    /// How this data appears in the original source or claim.
    pub original: Option<String>,
    /// The normalization of that data.
    pub description: Option<PlaceDescription>,
}

types!(
    Confidence (display = "Confidence Levels") {
        High,
        Medium,
        Low
    }
);

/// Represents a genealogical subject, such as a research [`Agent`], a [`Person`], or a [`PlaceDescription`].
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Subject {
    pub conclusion: Box<Conclusion>,
    pub extracted: Option<bool>,
    // pub evidence: Vec<EvidenceReference>,
    pub /*media*/ evidence: Vec<SourceReference>,
    pub identifiers: Vec1<Identifier>,
}

// /// Defines a reference to data being used to derive the given instance of [`Subject`].
// #[derive(Serialize, Deserialize, Debug, Clone)]
// #[serde(rename_all = "camelCase")]
// pub struct EvidenceReference {
//     #[serde(flatten)]
//     pub resource: Subject,
//     pub attribution: Option<Attribution>,
// }

/// Describes a relationship between two people.
///
/// Note that every relationship besides `Couple` runs from `person1` to `person2`. `Couple` is unique is being bidirectional.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Relationship {
    pub r#type: RelationshipType,
    pub inferred: Option<bool>,
    pub person1: Person,
    pub person2: Person,
    pub facts: Vec<Fact<RelationshipFactType>>,
    #[serde(flatten)]
    pub subject: Subject,
}

types!(
    Relationship (display = "Relationship Types") {
        AncestorDescendent (display = "Ancestor of"),
        Couple,
        EnslavedBy (display = "Enslaved by"),
        Godparent (display = "Godparent of"),
        ParentChild (display = "Parent of")
    }
);

/// Describes a historical event.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    #[serde(flatten)]
    pub subject: Subject,
    pub r#type: Option<EventType>,
    pub date: Option<Date>,
    pub place: Option<PlaceReference>,
    pub roles: Vec<EventRole>,
}

types!(
    Event () {
        Adoption,
        AdultChristening (display = "Adult Christening"),
        Annulment,
        Baptism,
        BarMitzvah (display = "Bar Mitzvah"),
        BatMitzvah (display = "Bat Mitzvah"),
        Birth,
        Blessing,
        Burial,
        Census,
        Christening,
        Circumcision,
        Confirmation,
        Cremation,
        Death,
        Divorce,
        DivorceFiling (display = "Divorce Filing"),
        Education,
        Engagement,
        Emigration,
        Excommunication,
        FirstCommunion (display = "First Communion"),
        Funeral,
        Immigration,
        LandTranscation (display = "Land Transaction"),
        Marriage,
        MilitaryAward (display = "Military Award"),
        MilitaryDischarge (display = "Military Discharge"),
        Mission,
        MoveFrom (display = "Move From"),
        MoveTo (display = "Move To"),
        Naturalization,
        Ordination,
        Retirement
    }
);

/// Describes the role played by a [`Person`] in an [`Event`].
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct EventRole {
    #[serde(flatten)]
    pub conclusion: Conclusion,
    pub person: Person,
    pub r#type: Option<EventRoleType>,
    pub details: Option<String>,
}

types!(
    EventRole (display = "Event Role Types") {
        Principal,
        Participant,
        Official,
        Witness
    }
);

/// Describes a group of persons which may be an institution, military unit, plantation, etc.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    #[serde(flatten)]
    pub subject: Subject,
    pub names: Vec1<TextValue>,
    pub date: Option<Date>,
    pub place: Option<PlaceReference>,
    pub roles: Vec<GroupRole>,
}

/// Describes the role a person played in a [`Group`] and over what time.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct GroupRole {
    #[serde(flatten)]
    pub conclusion: Conclusion,
    pub person: Person,
    pub r#type: Option<GroupRoleType>,
    pub date: Option<Date>,
    pub details: Option<String>,
}

types!(
    GroupRole (display = "Group Role Types") {}
);