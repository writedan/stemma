use serde::{Serialize, Deserialize};
use pastey::paste;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeDesc {
    pub name: String,
    pub display: String,
    pub description: String,
    pub exhaustive: bool,
    pub children: Vec<TypeDesc>,
}

pub trait Describable {
    fn descriptor() -> TypeDesc;
}

// ============================
// Metadata helpers
// ============================

macro_rules! extract_meta {
    ($field:literal [ $( $meta_item:tt )* ]) => {{
        let mut val: String = String::new();
        extract_meta!(@process val $field $( $meta_item )*);
        val
    }};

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

    (@process $val:ident $field:literal exhaustive, $($rest:tt)*) => {
        extract_meta!(@process $val $field $($rest)*);
    };

    (@process $val:ident $field:literal exhaustive) => {};
}

macro_rules! extract_description_literal {
    (description = $desc:literal $(, $($rest:tt)*)?) => { $desc };
    ($first:tt, $($rest:tt)+) => { extract_description_literal!($($rest)+) };
    ($first:tt $($rest:tt)+) => { extract_description_literal!($($rest)+) };
    ($($rest:tt)*) => { "" };
}

// ============================
// Leaf enum generation (USED ONLY FOR NON-TOP-LEVEL)
// ============================

macro_rules! generate_leaf_enum {
    ($type_name:ident [ $( $type_meta:tt )* ] {
        $($variant_name:ident [ $( $variant_meta:tt )* ]),* $(,)?
    }) => {
        paste! {
            #[doc = extract_description_literal!($( $type_meta )*)]
            #[derive(Debug, Clone, Serialize, Deserialize)]
            #[non_exhaustive]
            pub enum [<$type_name Type>] {
                $(
                    #[doc = extract_description_literal!($( $variant_meta )*)]
                    $variant_name,
                )*
                Other(String),
            }

            impl Describable for [<$type_name Type>] {
                fn descriptor() -> TypeDesc {
                    let mut children = Vec::new();
                    $(
                        children.push(TypeDesc {
                            name: stringify!($variant_name).to_string(),
                            display: extract_meta!("display" [ $( $variant_meta )* ]),
                            description: extract_meta!("description" [ $( $variant_meta )* ]),
                            exhaustive: false,
                            children: Vec::new(),
                        });
                    )*

                    TypeDesc {
                        name: stringify!($type_name).to_string(),
                        display: extract_meta!("display" [ $( $type_meta )* ]),
                        description: extract_meta!("description" [ $( $type_meta )* ]),
                        exhaustive: false,
                        children,
                    }
                }
            }
        }
    };
}

// ============================
// Branch enum (USED FOR NESTED TYPES ONLY)
// ============================

macro_rules! generate_branch_enum {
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
                    let mut children = Vec::new();
                    $(
                        children.push([<$child_name Type>]::descriptor());
                    )+

                    TypeDesc {
                        name: stringify!($type_name).to_string(),
                        display: extract_meta!("display" [ $( $type_meta )* ]),
                        description: extract_meta!("description" [ $( $type_meta )* ]),
                        exhaustive: false,
                        children,
                    }
                }
            }
        }
    };
}

// ============================
// Nested type processor
// ============================

macro_rules! process_type {
    // Nested type
    (@collect $type_name:ident [ $( $type_meta:tt )* ] [$($kids:ident,)*]
        { $nested:ident [ $( $nested_meta:tt )* ] { $($nested_body:tt)* } $(, $($rest:tt)*)? }
    ) => {
        process_type!($nested [ $( $nested_meta )* ] { $($nested_body)* });
        process_type!(@collect $type_name [ $( $type_meta )* ]
            [$($kids,)* $nested,]
            { $($($rest)*)? }
        );
    };

    // Leaf variant
    (@collect $type_name:ident [ $( $type_meta:tt )* ] [$($kids:ident,)*]
        { $leaf:ident [ $($leaf_meta:tt)* ] $(, $($rest:tt)*)? }
    ) => {
        process_type!(@collect $type_name [ $( $type_meta )* ]
            [$($kids,)* $leaf,]
            { $($($rest)*)? }
        );
    };

    // Done → branch
    (@collect $type_name:ident [ $( $type_meta:tt )* ]
        [$($kids:ident,)+] { }
    ) => {
        generate_branch_enum!($type_name [ $( $type_meta )* ] [$($kids),+]);
    };

    // Done → leaf enum
    (@collect $type_name:ident [ $( $type_meta:tt )* ]
        [] { }
    ) => {
        generate_leaf_enum!($type_name [ $( $type_meta )* ] { });
    };

    // Entry
    ($type_name:ident [ $( $type_meta:tt )* ] { $($body:tt)* }) => {
        process_type!(@collect $type_name [ $( $type_meta )* ] [] { $($body)* });
    };
}

// ============================
// Top-level orchestration
// ============================

macro_rules! process_all_types {
    // REAL type (has body)
    (
        $type_name:ident [ $( $type_meta:tt )* ] { $($body:tt)* }
        $(, $($rest:tt)*)?
    ) => {
        process_type!($type_name [ $( $type_meta )* ] { $($body)* });
        $(process_all_types!($($rest)*);)?
    };

    // Top-level leaf → wrapper-only (NO TYPE GENERATED)
    (
        $type_name:ident [ $( $type_meta:tt )* ]
        $(, $($rest:tt)*)?
    ) => {
        $(process_all_types!($($rest)*);)?
    };

    () => {};
}

// ============================
// Top-level wrapper ONLY supports wrapper-leaves
// ============================

macro_rules! generate_top_wrapper {
    (
        $wrapper_name:ident [ $( $wrapper_meta:tt )* ] [
            $($type_name:ident [ $( $type_meta:tt )* ]),* $(,)?
        ]
    ) => {
        paste! {
            #[doc = extract_description_literal!($( $wrapper_meta )*)]
            #[derive(Debug, Clone, Serialize, Deserialize)]
            #[non_exhaustive]
            pub enum [<$wrapper_name Type>] {
                $(
                    $type_name,
                )*
                Other(String),
            }

            impl Describable for [<$wrapper_name Type>] {
                fn descriptor() -> TypeDesc {
                    let mut children = Vec::new();
                    $(
                        children.push(TypeDesc {
                            name: stringify!($type_name).to_string(),
                            display: extract_meta!("display" [ $( $type_meta )* ]),
                            description: extract_meta!("description" [ $( $type_meta )* ]),
                            exhaustive: false,
                            children: Vec::new(),
                        });
                    )*

                    TypeDesc {
                        name: stringify!($wrapper_name).to_string(),
                        display: extract_meta!("display" [ $( $wrapper_meta )* ]),
                        description: extract_meta!("description" [ $( $wrapper_meta )* ]),
                        exhaustive: false,
                        children,
                    }
                }
            }
        }
    };
}

macro_rules! types {
    (
        $wrapper_name:ident [ $( $wrapper_meta:tt )* ] {
            $($body:tt)*
        }
    ) => {
        process_all_types!($($body)*);
        generate_top_wrapper!($wrapper_name [ $( $wrapper_meta )* ] [
            $($body)*
        ]);
    };
}

// ============================
// TEST
// ============================

types!(
    Identifier [exhaustive, description = "Represents the types of [`Identifier`]."] {
        Primary [display = "Primary", description = "A primary [`Identifier`]."]
    }
);

#[test]
fn test() {
    println!("{:#?}", IdentifierType::descriptor());
}
