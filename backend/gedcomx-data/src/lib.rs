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

macro_rules! types {
    (
        $wrapper_name:ident {
            $($body:tt)*
        }
    ) => {
        types!(@process_all $($body)*);
        types!(@generate_wrapper $wrapper_name [$($body)*]);
    };

    // Recursively process all types
    (@process_all
        $type_name:ident $(($exhaustive:ident))? { $($content:tt)* } $(, $($rest:tt)*)?
    ) => {
        types!(@process_one $type_name $(($exhaustive))? { $($content)* });
        $(types!(@process_all $($rest)*);)?
    };

    (@process_all) => {};

    (@process_one $type_name:ident $(($exhaustive:ident))? { $($content:tt)* }) => {
        types!(@check_content $type_name $(($exhaustive))? [] { $($content)* });
    };

    // Nested type
    (@check_content $type_name:ident $(($exhaustive:ident))? [$($collected:tt)*]
        { $nested_name:ident $(($nested_exhaustive:ident))? { $($nested_content:tt)* } $(, $($rest:tt)*)? }
    ) => {
        types!(@process_one $nested_name $(($nested_exhaustive))? { $($nested_content)* });
        types!(@check_content $type_name $(($exhaustive))? 
            [$($collected)* $nested_name,] 
            { $($($rest)*)? }
        );
    };

    // Leaf variant
    (@check_content $type_name:ident $(($exhaustive:ident))? [$($collected:tt)*]
        { $variant_name:ident [ $($variant_content:tt)* ] $(, $($rest:tt)*)? }
    ) => {
        types!(@check_content $type_name $(($exhaustive))? 
            [$($collected)* $variant_name [ $($variant_content)* ],]
            { $($($rest)*)? }
        );
    };

    // Done checking content
    (@check_content $type_name:ident $(($exhaustive:ident))? 
        [$($child_names:ident,)+] 
        { }
    ) => {
        types!(@generate_wrapper_enum $type_name [$($child_names),+]);
    };

    (@check_content $type_name:ident $(($exhaustive:ident))? 
        [$($variants:tt)*] 
        { }
    ) => {
        types!(@generate_enum $type_name $(($exhaustive))? { $($variants)* });
    };

    // Wrapper enum for nested types
    (@generate_wrapper_enum $type_name:ident [$($child_name:ident),+]) => {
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

    // Top-level wrapper
    (@generate_wrapper $wrapper_name:ident [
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

    // Non-exhaustive leaf enum
    (@generate_enum $type_name:ident { $($variant_name:ident [ $( $meta_key:ident = $meta_val:expr ),* ] ),* $(,)? }) => {
        #[derive(Debug, Clone)]
        pub enum $type_name {
            $(
                $variant_name,
            )*
            Other(String),
        }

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

        impl $type_name {
            pub fn definition() -> TypeDef {
                let mut children = HashMap::new();
                $(
                    children.insert(
                        stringify!($variant_name).to_string(),
                        TypeDef {
                            name: stringify!($variant_name).to_string(),
                            display: {
                                #[allow(unused)]
                                let mut val: Option<String> = None;
                                $(
                                    if stringify!($meta_key) == "display" {
                                        val = Some($meta_val.to_string());
                                    }
                                )*
                                val
                            },
                            description: {
                                #[allow(unused)]
                                let mut val: Option<String> = None;
                                $(
                                    if stringify!($meta_key) == "description" {
                                        val = Some($meta_val.to_string());
                                    }
                                )*
                                val
                            },
                            exhaustive: false,
                            children: HashMap::new(),
                        }
                    );
                )*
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

    // Exhaustive leaf enum
    (@generate_enum $type_name:ident (exhaustive) { $($variant_name:ident [ $( $meta_key:ident = $meta_val:expr ),* ] ),* $(,)? }) => {
        #[derive(Debug, Clone)]
        pub enum $type_name {
            $(
                $variant_name,
            )*
        }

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

        impl<'de> Deserialize<'de> for $type_name {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where D: serde::Deserializer<'de>
            {
                let s = String::deserialize(deserializer)?;
                match s.as_str() {
                    $(stringify!($variant_name) => Ok(Self::$variant_name),)*
                    other => Err(serde::de::Error::custom(format!("Unknown {} variant: {}", stringify!($type_name), other))),
                }
            }
        }

        impl $type_name {
            pub fn definition() -> TypeDef {
                let mut children = HashMap::new();
                $(
                    children.insert(
                        stringify!($variant_name).to_string(),
                        TypeDef {
                            name: stringify!($variant_name).to_string(),
                            display: {
                                #[allow(unused)]
                                let mut val: Option<String> = None;
                                $(
                                    if stringify!($meta_key) == "display" {
                                        val = Some($meta_val.to_string());
                                    }
                                )*
                                val
                            },
                            description: {
                                #[allow(unused)]
                                let mut val: Option<String> = None;
                                $(
                                    if stringify!($meta_key) == "description" {
                                        val = Some($meta_val.to_string());
                                    }
                                )*
                                val
                            },
                            exhaustive: true,
                            children: HashMap::new(),
                        }
                    );
                )*
                TypeDef {
                    name: stringify!($type_name).to_string(),
                    display: None,
                    description: None,
                    exhaustive: true,
                    children,
                }
            }
        }
    };
}

types!(
    Fact {
        PersonFact {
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