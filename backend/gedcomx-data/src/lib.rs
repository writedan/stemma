use serde::{Serialize, Deserialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeDef {
    pub name: String,
    pub display: Option<String>,
    pub description: Option<String>,
    pub exhaustive: bool,
    pub children: HashMap<String, TypeDef>,
}

// ============================================================================
// Macro 1: Extract metadata fields from attribute lists
// ============================================================================
macro_rules! extract_meta {
    ($field:literal [ $( $meta_key:ident = $meta_val:expr ),* ]) => {{
        #[allow(unused)]
        let mut val: Option<String> = None;
        $(
            if stringify!($meta_key) == $field {
                val = Some($meta_val.to_string());
            }
        )*
        val
    }};
}

// ============================================================================
// Macro 2: Generate enum type definition (with or without Other variant)
// ============================================================================
macro_rules! generate_enum_type {
    // Exhaustive variant (no Other)
    ($type_name:ident (exhaustive) { $($variant_name:ident),* }) => {
        #[derive(Debug, Clone)]
        pub enum $type_name {
            $($variant_name,)*
        }
    };
    
    // Non-exhaustive variant (with Other)
    ($type_name:ident { $($variant_name:ident),* }) => {
        #[derive(Debug, Clone)]
        pub enum $type_name {
            $($variant_name,)*
            Other(String),
        }
    };
}

// ============================================================================
// Macro 3: Generate Serialize implementation
// ============================================================================
macro_rules! generate_serialize {
    // Exhaustive variant
    ($type_name:ident (exhaustive) { $($variant_name:ident),* }) => {
        impl Serialize for $type_name {
            fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
            where S: serde::Serializer
            {
                let s = match self {
                    $(Self::$variant_name => stringify!($variant_name),)*
                };
                serializer.serialize_str(s)
            }
        }
    };
    
    // Non-exhaustive variant
    ($type_name:ident { $($variant_name:ident),* }) => {
        impl Serialize for $type_name {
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
    };
}

// ============================================================================
// Macro 4: Generate Deserialize implementation
// ============================================================================
macro_rules! generate_deserialize {
    // Exhaustive variant (returns error for unknown)
    ($type_name:ident (exhaustive) { $($variant_name:ident),* }) => {
        impl<'de> Deserialize<'de> for $type_name {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where D: serde::Deserializer<'de>
            {
                let s = String::deserialize(deserializer)?;
                match s.as_str() {
                    $(stringify!($variant_name) => Ok(Self::$variant_name),)*
                    other => Err(serde::de::Error::custom(
                        format!("Unknown {} variant: {}", stringify!($type_name), other)
                    )),
                }
            }
        }
    };
    
    // Non-exhaustive variant (accepts unknown as Other)
    ($type_name:ident { $($variant_name:ident),* }) => {
        impl<'de> Deserialize<'de> for $type_name {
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
    };
}

// ============================================================================
// Macro 5: Generate TypeDef definition() method
// ============================================================================
macro_rules! generate_definition {
    ($type_name:ident $is_exhaustive:tt { 
        $($variant_name:ident [ $( $meta_key:ident = $meta_val:expr ),* ]),* 
    }) => {
        impl $type_name {
            pub fn definition() -> TypeDef {
                let mut children = HashMap::new();
                $(
                    children.insert(
                        stringify!($variant_name).to_string(),
                        TypeDef {
                            name: stringify!($variant_name).to_string(),
                            display: extract_meta!("display" [ $( $meta_key = $meta_val ),* ]),
                            description: extract_meta!("description" [ $( $meta_key = $meta_val ),* ]),
                            exhaustive: $is_exhaustive,
                            children: HashMap::new(),
                        }
                    );
                )*
                TypeDef {
                    name: stringify!($type_name).to_string(),
                    display: None,
                    description: None,
                    exhaustive: $is_exhaustive,
                    children,
                }
            }
        }
    };
}

// ============================================================================
// Macro 6: Generate complete leaf enum (combines type, serialize, deserialize, definition)
// ============================================================================
macro_rules! generate_leaf_enum {
    // Exhaustive leaf enum
    ($type_name:ident (exhaustive) { 
        $($variant_name:ident [ $( $meta_key:ident = $meta_val:expr ),* ]),* $(,)? 
    }) => {
        generate_enum_type!($type_name (exhaustive) { $($variant_name),* });
        generate_serialize!($type_name (exhaustive) { $($variant_name),* });
        generate_deserialize!($type_name (exhaustive) { $($variant_name),* });
        generate_definition!($type_name true { $($variant_name [ $( $meta_key = $meta_val ),* ]),* });
    };
    
    // Non-exhaustive leaf enum
    ($type_name:ident { 
        $($variant_name:ident [ $( $meta_key:ident = $meta_val:expr ),* ]),* $(,)? 
    }) => {
        generate_enum_type!($type_name { $($variant_name),* });
        generate_serialize!($type_name { $($variant_name),* });
        generate_deserialize!($type_name { $($variant_name),* });
        generate_definition!($type_name false { $($variant_name [ $( $meta_key = $meta_val ),* ]),* });
    };
}

// ============================================================================
// Macro 7: Generate wrapper enum for nested types
// ============================================================================
macro_rules! generate_wrapper_enum {
    ($type_name:ident [$($child_name:ident),+]) => {
        #[derive(Debug, Clone, Serialize, Deserialize)]
        pub enum $type_name {
            $(
                $child_name($child_name),
            )+
            Other(String),
        }

        impl $type_name {
            pub fn definition() -> TypeDef {
                let mut children = HashMap::new();
                $(
                    children.insert(
                        stringify!($child_name).to_string(),
                        $child_name::definition()
                    );
                )+
                TypeDef {
                    name: stringify!($type_name).to_string(),
                    display: None,
                    description: None,
                    exhaustive: false,
                    children,
                }
            }
        }
    };
}

// ============================================================================
// Macro 8: Process individual type declarations
// ============================================================================
macro_rules! process_type {
    // Process a type with nested children
    (@check_content $type_name:ident $(($exhaustive:ident))? [$($collected:tt)*]
        { $nested_name:ident $(($nested_exhaustive:ident))? { $($nested_content:tt)* } $(, $($rest:tt)*)? }
    ) => {
        process_type!($nested_name $(($nested_exhaustive))? { $($nested_content)* });
        process_type!(@check_content $type_name $(($exhaustive))? 
            [$($collected)* $nested_name,] 
            { $($($rest)*)? }
        );
    };

    // Process a leaf variant
    (@check_content $type_name:ident $(($exhaustive:ident))? [$($collected:tt)*]
        { $variant_name:ident [ $($variant_content:tt)* ] $(, $($rest:tt)*)? }
    ) => {
        process_type!(@check_content $type_name $(($exhaustive))? 
            [$($collected)* $variant_name [ $($variant_content)* ],]
            { $($($rest)*)? }
        );
    };

    // Done - generate wrapper enum for nested types
    (@check_content $type_name:ident $(($exhaustive:ident))? 
        [$($child_names:ident,)+] 
        { }
    ) => {
        generate_wrapper_enum!($type_name [$($child_names),+]);
    };

    // Done - generate leaf enum
    (@check_content $type_name:ident $(($exhaustive:ident))? 
        [$($variants:tt)*] 
        { }
    ) => {
        generate_leaf_enum!($type_name $(($exhaustive))? { $($variants)* });
    };

    // Entry point for processing a type
    ($type_name:ident $(($exhaustive:ident))? { $($content:tt)* }) => {
        process_type!(@check_content $type_name $(($exhaustive))? [] { $($content)* });
    };
}

// ============================================================================
// Macro 9: Process all types recursively
// ============================================================================
macro_rules! process_all_types {
    // Process one type and continue with the rest
    (
        $type_name:ident $(($exhaustive:ident))? { $($content:tt)* } $(, $($rest:tt)*)?
    ) => {
        process_type!($type_name $(($exhaustive))? { $($content)* });
        $(process_all_types!($($rest)*);)?
    };

    // Base case: no more types
    () => {};
}

// ============================================================================
// Macro 10: Generate top-level wrapper
// ============================================================================
macro_rules! generate_top_wrapper {
    ($wrapper_name:ident [
        $($type_name:ident $(($exhaustive:ident))? { $($variants:tt)* }),* $(,)?
    ]) => {
        #[derive(Debug, Clone, Serialize, Deserialize)]
        pub enum $wrapper_name {
            $(
                $type_name($type_name),
            )*
            Other(String),
        }

        impl $wrapper_name {
            pub fn definition() -> TypeDef {
                let mut children = HashMap::new();
                $(
                    children.insert(
                        stringify!($type_name).to_string(),
                        $type_name::definition()
                    );
                )*
                TypeDef {
                    name: stringify!($wrapper_name).to_string(),
                    display: None,
                    description: None,
                    exhaustive: false,
                    children,
                }
            }
        }
    };
}

// ============================================================================
// Macro 11: Main types! macro (orchestrates everything)
// ============================================================================
macro_rules! types {
    (
        $wrapper_name:ident {
            $($body:tt)*
        }
    ) => {
        process_all_types!($($body)*);
        generate_top_wrapper!($wrapper_name [$($body)*]);
    };
}

// ============================================================================
// Usage example
// ============================================================================
types!(
    Fact {
        PersonFact (exhaustive) {
            BirthFact (exhaustive) {
                Location [display="Place", description="where"]
            }
        },
        CoupleFact {
            Marriage [display="Marriage", description="Marriage of a couple"],
            Divorce [display="Divorce", description="Divorce of a couple"]
        }
    }
);

#[test]
fn test() {
    println!("{:#?}", Fact::definition());
}