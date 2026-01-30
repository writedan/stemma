/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/
use serde::{Serialize, Deserialize};
use std::collections::HashMap;
use pastey::paste;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeDesc {
    pub name: String,
    pub display: String,
    pub description: String,
    pub exhaustive: bool,
    pub children: HashMap<String, TypeDesc>,
}

pub trait Describable {
    fn descriptor() -> TypeDesc;
}

/// Transform the attribute list into useable variables
macro_rules! extract_meta {
    // Extract string metadata fields
    ($field:literal [ $( $meta_item:tt )* ]) => {{
        #[allow(unused)]
        let mut val: String = String::new();
        extract_meta!(@process val $field $( $meta_item )*);
        val
    }};
    
    // Process each metadata item
    (@process $val:ident $field:literal) => {};
    
    (@process $val:ident $field:literal $meta_key:ident = $meta_val:expr, $($rest:tt)*) => {
        if stringify!($meta_key) == $field {
            $val = $meta_val.to_string();
        }
        extract_meta!(@process $val $field $($rest)*);
    };
    
    (@process $val:ident $field:literal $meta_key:ident = $meta_val:expr) => {
        if stringify!($meta_key) == $field {
            $val = $meta_val.to_string();
        }
    };
    
    // Ignore exhaustive flag
    (@process $val:ident $field:literal exhaustive, $($rest:tt)*) => {
        extract_meta!(@process $val $field $($rest)*);
    };
    
    (@process $val:ident $field:literal exhaustive) => {};
}

/// Extract description literal for doc comment
macro_rules! extract_description_literal {
    // Match description at the beginning
    (description = $desc:literal $(, $($rest:tt)*)?) => {
        $desc
    };
    
    // Match description after display
    (display = $disp:literal, description = $desc:literal $(, $($rest:tt)*)?) => {
        $desc
    };
    
    // Match description before display
    (description = $desc:literal, display = $disp:literal $(, $($rest:tt)*)?) => {
        $desc
    };
    
    // Match description after exhaustive
    (exhaustive, description = $desc:literal $(, $($rest:tt)*)?) => {
        $desc
    };
    
    // Match description after exhaustive and display
    (exhaustive, display = $disp:literal, description = $desc:literal $(, $($rest:tt)*)?) => {
        $desc
    };
    
    // Match description before display with exhaustive
    (exhaustive, description = $desc:literal, display = $disp:literal $(, $($rest:tt)*)?) => {
        $desc
    };
    
    // Match display after exhaustive, then description
    (display = $disp:literal, exhaustive, description = $desc:literal $(, $($rest:tt)*)?) => {
        $desc
    };
    
    // Match description after display and exhaustive (any order)
    (display = $disp:literal, description = $desc:literal, exhaustive $(, $($rest:tt)*)?) => {
        $desc
    };
    
    // Match description, then exhaustive
    (description = $desc:literal, exhaustive $(, $($rest:tt)*)?) => {
        $desc
    };
    
    // Continue searching - skip first item
    ($first:tt, $($rest:tt)+) => {
        extract_description_literal!($($rest)+)
    };
    
    // Continue searching - skip first item without comma
    ($first:tt $($rest:tt)+) => {
        extract_description_literal!($($rest)+)
    };
    
    // No description found - use empty string
    ($($rest:tt)*) => {
        ""
    };
}

/// Generate enum type
macro_rules! generate_enum_type {
    // Exhaustive variant (no Other) - with variant metadata
    ($type_name:ident (exhaustive) [ $( $type_meta:tt )* ] { $($variant_name:ident [ $( $variant_meta:tt )* ]),* }) => {
        paste! {
            #[doc = extract_description_literal!($( $type_meta )*)]
            #[derive(Debug, Clone)]
            pub enum [<$type_name Type>] {
                $(
                    #[doc = extract_description_literal!($( $variant_meta )*)]
                    $variant_name,
                )*
            }
        }
    };
    
    // Non-exhaustive variant (with Other) - with variant metadata
    ($type_name:ident [ $( $type_meta:tt )* ] { $($variant_name:ident [ $( $variant_meta:tt )* ]),* }) => {
        paste! {
            #[doc = extract_description_literal!($( $type_meta )*)]
            #[derive(Debug, Clone)]
            #[non_exhaustive]
            pub enum [<$type_name Type>] {
                $(
                    #[doc = extract_description_literal!($( $variant_meta )*)]
                    $variant_name,
                )*
                Other(String),
            }
        }
    };
}

/// Generate a serializer for enum
macro_rules! generate_serialize {
    // Exhaustive variant
    ($type_name:ident (exhaustive) { $($variant_name:ident [ $( $variant_meta:tt )* ]),* }) => {
        paste! {
            impl Serialize for [<$type_name Type>] {
                fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
                where S: serde::Serializer
                {
                    let s = match self {
                        $(Self::$variant_name => stringify!($variant_name),)*
                    };
                    serializer.serialize_str(s)
                }
            }
        }
    };
    
    // Non-exhaustive variant
    ($type_name:ident { $($variant_name:ident [ $( $variant_meta:tt )* ]),* }) => {
        paste! {
            impl Serialize for [<$type_name Type>] {
                fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
                where S: serde::Serializer
                {
                    let s = match self {
                        $(Self::$variant_name => stringify!($variant_name),)*
                        Self::Other(s) => s.as_str(),
                    };
                    serializer.serialize_str(s)
                }
            }
        }
    };
}

/// Generate deserializer for enum
macro_rules! generate_deserialize {
    // Exhaustive variant (returns error for unknown)
    ($type_name:ident (exhaustive) { $($variant_name:ident [ $( $variant_meta:tt )* ]),* }) => {
        paste! {
            impl<'de> Deserialize<'de> for [<$type_name Type>] {
                fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
                where D: serde::Deserializer<'de>
                {
                    let s = String::deserialize(deserializer)?;
                    match s.as_str() {
                        $(stringify!($variant_name) => Ok(Self::$variant_name),)*
                        other => Err(serde::de::Error::custom(
                            format!("Unknown {} variant: {}", stringify!([<$type_name Type>]), other)
                        )),
                    }
                }
            }
        }
    };
    
    // Non-exhaustive variant (accepts unknown as Other)
    ($type_name:ident { $($variant_name:ident [ $( $variant_meta:tt )* ]),* }) => {
        paste! {
            impl<'de> Deserialize<'de> for [<$type_name Type>] {
                fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
                where D: serde::Deserializer<'de>
                {
                    let s = String::deserialize(deserializer)?;
                    match s.as_str() {
                        $(stringify!($variant_name) => Ok(Self::$variant_name),)*
                        other => Ok(Self::Other(other.to_string())),
                    }
                }
            }
        }
    };
}

//// Implement Describable::descriptor
macro_rules! generate_definition {
    ($type_name:ident $is_exhaustive:tt [ $( $type_meta:tt )* ] { 
        $($variant_name:ident [ $( $meta_item:tt )* ]),* 
    }) => {
        paste! {
            impl Describable for [<$type_name Type>] {
                fn descriptor() -> TypeDesc {
                    let mut children = HashMap::new();
                    $(
                        children.insert(
                            stringify!($variant_name).to_string(),
                            TypeDesc {
                                name: stringify!($variant_name).to_string(),
                                display: extract_meta!("display" [ $( $meta_item )* ]),
                                description: extract_meta!("description" [ $( $meta_item )* ]),
                                exhaustive: $is_exhaustive,
                                children: HashMap::new(),
                            }
                        );
                    )*
                    TypeDesc {
                        name: stringify!($type_name).to_string(),
                        display: extract_meta!("display" [ $( $type_meta )* ]),
                        description: extract_meta!("description" [ $( $type_meta )* ]),
                        exhaustive: $is_exhaustive,
                        children,
                    }
                }
            }
        }
    };
}

/// Generate leaf enum
macro_rules! generate_leaf_enum {
    // With metadata attributes
    ($type_name:ident [ $( $type_meta:tt )* ] { 
        $($variant_name:ident [ $( $variant_meta:tt )* ]),* $(,)? 
    }) => {
        // Check for exhaustive flag by trying to match it
        generate_leaf_enum!(@detect_exhaustive $type_name [ $( $type_meta )* ] 
            { $($variant_name [ $( $variant_meta )* ]),* }
            $( $type_meta )*
        );
    };
    
    // Match exhaustive at the beginning
    (@detect_exhaustive $type_name:ident [ $( $type_meta:tt )* ] 
        { $($variants:tt)* } 
        exhaustive $($rest:tt)*
    ) => {
        generate_leaf_enum!(@make_exhaustive $type_name [ $( $type_meta )* ] { $($variants)* });
    };
    
    // Match exhaustive after comma
    (@detect_exhaustive $type_name:ident [ $( $type_meta:tt )* ] 
        { $($variants:tt)* }
        $first:tt, exhaustive $($rest:tt)*
    ) => {
        generate_leaf_enum!(@make_exhaustive $type_name [ $( $type_meta )* ] { $($variants)* });
    };
    
    // Continue searching
    (@detect_exhaustive $type_name:ident [ $( $type_meta:tt )* ] 
        { $($variants:tt)* }
        $first:tt $($rest:tt)*
    ) => {
        generate_leaf_enum!(@detect_exhaustive $type_name [ $( $type_meta )* ] 
            { $($variants)* }
            $($rest)*
        );
    };
    
    // No exhaustive found - make non-exhaustive
    (@detect_exhaustive $type_name:ident [ $( $type_meta:tt )* ] 
        { $($variants:tt)* }
    ) => {
        generate_leaf_enum!(@make_non_exhaustive $type_name [ $( $type_meta )* ] { $($variants)* });
    };
    
    // Make exhaustive enum
    (@make_exhaustive $type_name:ident [ $( $type_meta:tt )* ] { 
        $($variant_name:ident [ $( $variant_meta:tt )* ]),* 
    }) => {
        generate_enum_type!($type_name (exhaustive) [ $( $type_meta )* ] { $($variant_name [ $( $variant_meta )* ]),* });
        generate_serialize!($type_name (exhaustive) { $($variant_name [ $( $variant_meta )* ]),* });
        generate_deserialize!($type_name (exhaustive) { $($variant_name [ $( $variant_meta )* ]),* });
        generate_definition!($type_name true [ $( $type_meta )* ]
            { $($variant_name [ $( $variant_meta )* ]),* }
        );
    };
    
    // Make non-exhaustive enum
    (@make_non_exhaustive $type_name:ident [ $( $type_meta:tt )* ] { 
        $($variant_name:ident [ $( $variant_meta:tt )* ]),* 
    }) => {
        generate_enum_type!($type_name [ $( $type_meta )* ] { $($variant_name [ $( $variant_meta )* ]),* });
        generate_serialize!($type_name { $($variant_name [ $( $variant_meta )* ]),* });
        generate_deserialize!($type_name { $($variant_name [ $( $variant_meta )* ]),* });
        generate_definition!($type_name false [ $( $type_meta )* ]
            { $($variant_name [ $( $variant_meta )* ]),* }
        );
    };
}

/// Generate branch enum
macro_rules! generate_wrapper_enum {
    ($type_name:ident [ $( $type_meta:tt )* ] [$($child_name:ident),+]) => {
        paste! {
            #[doc = extract_description_literal!($( $type_meta )*)]
            #[derive(Debug, Clone, Serialize, Deserialize)]
            #[non_exhaustive]
            pub enum [<$type_name Type>] {
                $(
                    $child_name([<$child_name Type>]),
                )+
                Other(String),
            }

            impl Describable for [<$type_name Type>] {
                fn descriptor() -> TypeDesc {
                    let mut children = HashMap::new();
                    $(
                        children.insert(
                            stringify!($child_name).to_string(),
                            [<$child_name Type>]::descriptor()
                        );
                    )+
                    
                    // Detect exhaustive at runtime by checking metadata
                    let is_exhaustive = generate_wrapper_enum!(@check_exhaustive $( $type_meta )*);
                    
                    TypeDesc {
                        name: stringify!($type_name).to_string(),
                        display: extract_meta!("display" [ $( $type_meta )* ]),
                        description: extract_meta!("description" [ $( $type_meta )* ]),
                        exhaustive: is_exhaustive,
                        children,
                    }
                }
            }
        }
    };
    
    // Check for exhaustive flag
    (@check_exhaustive) => { false };
    (@check_exhaustive exhaustive $($rest:tt)*) => { true };
    (@check_exhaustive $first:tt, exhaustive $($rest:tt)*) => { true };
    (@check_exhaustive $first:tt $($rest:tt)*) => {
        generate_wrapper_enum!(@check_exhaustive $($rest)*)
    };
}

/// Processes a type declaration into enums
macro_rules! process_type {
    // Process a type with nested children
    (@check_content $type_name:ident [ $( $type_meta:tt )* ] [$($collected:tt)*]
        { $nested_name:ident [ $( $nested_meta:tt )* ] { $($nested_content:tt)* } $(, $($rest:tt)*)? }
    ) => {
        process_type!($nested_name [ $( $nested_meta )* ] { $($nested_content)* });
        process_type!(@check_content $type_name [ $( $type_meta )* ]
            [$($collected)* $nested_name,] 
            { $($($rest)*)? }
        );
    };

    // Process a leaf variant
    (@check_content $type_name:ident [ $( $type_meta:tt )* ] [$($collected:tt)*]
        { $variant_name:ident [ $($variant_content:tt)* ] $(, $($rest:tt)*)? }
    ) => {
        process_type!(@check_content $type_name [ $( $type_meta )* ]
            [$($collected)* $variant_name [ $($variant_content)* ],]
            { $($($rest)*)? }
        );
    };

    // Done - generate wrapper enum for nested types
    (@check_content $type_name:ident [ $( $type_meta:tt )* ]
        [$($child_names:ident,)+] 
        { }
    ) => {
        generate_wrapper_enum!($type_name [ $( $type_meta )* ] [$($child_names),+]);
    };

    // Done - generate leaf enum
    (@check_content $type_name:ident [ $( $type_meta:tt )* ]
        [$($variants:tt)*] 
        { }
    ) => {
        generate_leaf_enum!($type_name [ $( $type_meta )* ] { $($variants)* });
    };

    // Entry point for processing a type
    ($type_name:ident [ $( $type_meta:tt )* ] { $($content:tt)* }) => {
        process_type!(@check_content $type_name [ $( $type_meta )* ] [] { $($content)* });
    };
}

/// Recursively generates types
macro_rules! process_all_types {
    // Process one type and continue with the rest
    (
        $type_name:ident [ $( $type_meta:tt )* ] { $($content:tt)* } $(, $($rest:tt)*)?
    ) => {
        process_type!($type_name [ $( $type_meta )* ] { $($content)* });
        $(process_all_types!($($rest)*);)?
    };

    // Base case: no more types
    () => {};
}

/// Generates the root enum
macro_rules! generate_top_wrapper {
    ($wrapper_name:ident [ $( $wrapper_meta:tt )* ] [
        $($type_name:ident [ $( $type_meta:tt )* ] { $($variants:tt)* }),* $(,)?
    ]) => {
        paste! {
            #[doc = extract_description_literal!($( $wrapper_meta )*)]
            #[derive(Debug, Clone, Serialize, Deserialize)]
            #[non_exhaustive]
            pub enum [<$wrapper_name Type>] {
                $(
                    $type_name([<$type_name Type>]),
                )*
                Other(String),
            }

            impl Describable for [<$wrapper_name Type>] {
                fn descriptor() -> TypeDesc {
                    let mut children = HashMap::new();
                    $(
                        children.insert(
                            stringify!($type_name).to_string(),
                            [<$type_name Type>]::descriptor()
                        );
                    )*
                    
                    // Detect exhaustive at runtime by checking metadata
                    let is_exhaustive = generate_top_wrapper!(@check_exhaustive $( $wrapper_meta )*);
                    
                    TypeDesc {
                        name: stringify!($wrapper_name).to_string(),
                        display: extract_meta!("display" [ $( $wrapper_meta )* ]),
                        description: extract_meta!("description" [ $( $wrapper_meta )* ]),
                        exhaustive: is_exhaustive,
                        children,
                    }
                }
            }
        }
    };
    
    // Check for exhaustive flag
    (@check_exhaustive) => { false };
    (@check_exhaustive exhaustive $($rest:tt)*) => { true };
    (@check_exhaustive $first:tt, exhaustive $($rest:tt)*) => { true };
    (@check_exhaustive $first:tt $($rest:tt)*) => {
        generate_top_wrapper!(@check_exhaustive $($rest)*)
    };
}

/// Orchestration
macro_rules! types {
    (
        $wrapper_name:ident [ $( $wrapper_meta:tt )* ] {
            $($body:tt)*
        }
    ) => {
        process_all_types!($($body)*);
        generate_top_wrapper!($wrapper_name [ $( $wrapper_meta )* ] [$($body)*]);
    };
}

types!(
    Fact [description="Top-level fact categories"] {
        PersonFact [exhaustive, display="Person Fact", description="Facts about individuals"] {
            BirthFact [exhaustive, display="Birth Fact", description="Facts about birth"] {
                Location [display="Place", description="where"],
                Date [display="Date", description="when"]
            }
        },
        CoupleFact [display="Couple Fact", description="Facts about couples"] {
            Marriage [display="Marriage", description="Marriage of a couple"],
            Divorce [display="Divorce", description="Divorce of a couple"],
        }
    }
);

#[test]
fn test() {
    println!("{:#?}", FactType::descriptor());
}