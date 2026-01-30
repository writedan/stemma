/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! This library provides implementations for a variant of the [GEDCOM X Conceptual Model](https://github.com/FamilySearch/gedcomx/blob/master/specifications/conceptual-model-specification.md). Changes have been noted where they occur. 
//!
//! The original specification is copyright under the [Creative Commons Attribution-ShareAlike license](https://creativecommons.org/licenses/by-sa/3.0/). Some of its terminology has been lifted verbatim into this documentation; others have been modified either to fit Rust convention or to represent the variant of the model here implemented.

use fluent_uri::Uri;
use language_tags::LanguageTag;
use vec1::Vec1;

use serde::{Serialize, Deserialize, Serializer, Deserializer};
use serde::de::{Error as DeError};

macro_rules! types {
    // Entry point
    (
        $wrapper_name:ident {
            $($body:tt)*
        }
    ) => {
        types!(@process_all $($body)*);
        types!(@generate_wrapper $wrapper_name [$($body)*]);
    };

    // Process each type definition (could be a leaf or have nested children)
    (@process_all 
        $type_name:ident $(($exhaustive:ident))? { $($content:tt)* } $(, $($rest:tt)*)?
    ) => {
        types!(@process_one $type_name $(($exhaustive))? { $($content)* });
        $(types!(@process_all $($rest)*);)?
    };

    // Base case: nothing left to process
    (@process_all) => {};

    // Process a single type - check if it has nested types or variants
    (@process_one $type_name:ident $(($exhaustive:ident))? { $($content:tt)* }) => {
        types!(@check_content $type_name $(($exhaustive))? [] { $($content)* });
    };

    // Check if content contains nested types (identifier followed by optional (exhaustive) and {})
    // If we find a nested type, recursively process
    (@check_content $type_name:ident $(($exhaustive:ident))? [$($collected:tt)*]
        { $nested_name:ident $(($nested_exhaustive:ident))? { $($nested_content:tt)* } $(, $($rest:tt)*)? }
    ) => {
        // This is a wrapper type with nested children
        types!(@process_one $nested_name $(($nested_exhaustive))? { $($nested_content)* });
        types!(@check_content $type_name $(($exhaustive))? 
            [$($collected)* $nested_name,] 
            { $($($rest)*)? }
        );
    };

    // Check if content is a leaf variant (identifier followed by [...])
    (@check_content $type_name:ident $(($exhaustive:ident))? [$($collected:tt)*]
        { $variant_name:ident [ $($variant_content:tt)* ] $(, $($rest:tt)*)? }
    ) => {
        // Continue collecting variants
        types!(@check_content $type_name $(($exhaustive))? 
            [$($collected)* $variant_name [ $($variant_content)* ],]
            { $($($rest)*)? }
        );
    };

    // Done checking content - determine if it's a wrapper or enum
    (@check_content $type_name:ident $(($exhaustive:ident))? 
        [$($child_names:ident,)+] 
        { }
    ) => {
        // Has child type names - generate wrapper
        types!(@generate_wrapper_enum $type_name [$($child_names),+]);
    };

    (@check_content $type_name:ident $(($exhaustive:ident))? 
        [$($variants:tt)*] 
        { }
    ) => {
        // Has variant definitions - generate leaf enum
        types!(@generate_enum $type_name $(($exhaustive))? { $($variants)* });
    };

    // Generate wrapper enum for types with nested children
    (@generate_wrapper_enum $type_name:ident [$($child_name:ident),+]) => {
        #[derive(Debug, Clone, Serialize, Deserialize)]
        pub enum $type_name {
            $(
                $child_name($child_name),
            )+
            Other(String),
        }
    };

    // Generate the top-level wrapper enum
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
    };

    // Generate exhaustive leaf enum
    (@generate_enum $type_name:ident (exhaustive) { $($variant_name:ident [ $( $meta_key:ident = $meta_val:expr ),* ] ),* $(,)? }) => {
        #[derive(Debug, Clone)]
        pub enum $type_name {
            $(
                $variant_name { $( $meta_key: &'static str, )* },
            )*
        }

        impl Serialize for $type_name {
            fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
            where
                S: Serializer
            {
                let s = match self {
                    $(Self::$variant_name { .. } => stringify!($variant_name),)*
                };
                serializer.serialize_str(s)
            }
        }

        impl<'de> Deserialize<'de> for $type_name {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: Deserializer<'de>
            {
                let s = String::deserialize(deserializer)?;
                match s.as_str() {
                    $(stringify!($variant_name) => Ok(Self::$variant_name { $( $meta_key: $meta_val, )* }),)*
                    other => Err(D::Error::custom(format!("Unknown {} variant: {}", stringify!($type_name), other))),
                }
            }
        }
    };

    // Generate non-exhaustive leaf enum
    (@generate_enum $type_name:ident { $($variant_name:ident [ $( $meta_key:ident = $meta_val:expr ),* ] ),* $(,)? }) => {
        #[derive(Debug, Clone)]
        pub enum $type_name {
            $(
                $variant_name { $( $meta_key: &'static str, )* },
            )*
            Other(String),
        }

        impl Serialize for $type_name {
            fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
            where
                S: Serializer
            {
                let s = match self {
                    $(Self::$variant_name { .. } => stringify!($variant_name),)*
                    Self::Other(s) => s.as_str(),
                };
                serializer.serialize_str(s)
            }
        }

        impl<'de> Deserialize<'de> for $type_name {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: Deserializer<'de>
            {
                let s = String::deserialize(deserializer)?;
                match s.as_str() {
                    $(stringify!($variant_name) => Ok(Self::$variant_name { $( $meta_key: $meta_val, )* }),)*
                    other => Ok(Self::Other(other.to_string())),
                }
            }
        }
    };
}

types!(
    Fact {
        PersonFact {
            BirthFact {
                Location [display="Place", description="where"]
            }
        },
        CoupleFact {
            Marriage [display="Marriage", description="Marriage of a couple"],
            Divorce [display="Divorce", description="Divorce of a couple"]
        }
    }
);