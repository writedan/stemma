use serde::{Serialize, Deserialize, Serializer, Deserializer};
use serde::de::{self, Visitor};
use std::fmt;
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
    
    fn get_descriptor(&self) -> TypeDesc {
        Self::descriptor()
    }
}

// ──────────────────────────────────────────────
// Metadata extractors
// ──────────────────────────────────────────────

macro_rules! extract_display {
    (display = $val:literal $($rest:tt)*) => { $val };
    ($head:tt $($rest:tt)*) => { extract_display!($($rest)*) };
    () => { "" };
}

macro_rules! extract_description {
    (description = $val:literal $($rest:tt)*) => { $val };
    ($head:tt $($rest:tt)*) => { extract_description!($($rest)*) };
    () => { "" };
}

macro_rules! is_exhaustive {
    (exhaustive $($rest:tt)*) => { true };
    ($head:tt $($rest:tt)*) => { is_exhaustive!($($rest)*) };
    () => { false };
}

// ──────────────────────────────────────────────
// Top-level macro (unambiguous single arm)
// ──────────────────────────────────────────────

macro_rules! types {
    ($root:ident ($($root_meta:tt)*) { $($body:tt)* }) => {
        types_helper!(@gen_children $($body)* );
        types_helper!(@start_collect $root ($($root_meta)*) [] [] [] [] $($body)* );
    };
}

// ──────────────────────────────────────────────
// Internal helper macro (handles recursion without ambiguity)
// ──────────────────────────────────────────────

macro_rules! types_helper {
    // ─── Generate nested child enums ───
    (@gen_children $variant:ident ($($meta:tt)*) { $($children:tt)* } $($rest:tt)*) => {
        types!($variant ($($meta)*) { $($children)* });
        types_helper!(@gen_children $($rest)*);
    };

    (@gen_children $variant:ident { $($children:tt)* } $($rest:tt)*) => {
        types!($variant () { $($children)* });
        types_helper!(@gen_children $($rest)*);
    };

    (@gen_children $variant:ident ($($meta:tt)*) $($rest:tt)*) => {
        types_helper!(@gen_children $($rest)*);
    };

    (@gen_children $variant:ident $($rest:tt)*) => {
        types_helper!(@gen_children $($rest)*);
    };

    (@gen_children , $($rest:tt)*) => { types_helper!(@gen_children $($rest)*); };
    (@gen_children ) => {};

    // ─── Start collection by checking if exhaustive ───
    (@start_collect $parent:ident (exhaustive $($parent_meta:tt)*) $($rest:tt)*) => {
        types_helper!(@collect_exhaustive
            [$($rest)*]
            $parent
            (exhaustive $($parent_meta)*)
        );
    };

    (@start_collect $parent:ident ($($parent_meta:tt)*) $($rest:tt)*) => {
        types_helper!(@check_exhaustive_in_rest
            ($($parent_meta)*)
            $parent
            ($($parent_meta)*)
            [$($rest)*]
        );
    };

    // ─── Check remaining tokens for exhaustive ───
    (@check_exhaustive_in_rest (exhaustive $($rest_meta:tt)*) $parent:ident ($($parent_meta:tt)*) [$($rest:tt)*]) => {
        types_helper!(@collect_exhaustive [$($rest)*] $parent ($($parent_meta)*));
    };

    (@check_exhaustive_in_rest ($head:tt $($rest_meta:tt)*) $parent:ident ($($parent_meta:tt)*) [$($rest:tt)*]) => {
        types_helper!(@check_exhaustive_in_rest ($($rest_meta)*) $parent ($($parent_meta)*) [$($rest)*]);
    };

    (@check_exhaustive_in_rest () $parent:ident ($($parent_meta:tt)*) [$($rest:tt)*]) => {
        types_helper!(@collect_non_exhaustive [$($rest)*] $parent ($($parent_meta)*));
    };

    // ─── Extract accumulated data ───
    (@collect_exhaustive [[$($acc_vars:tt)*] [$($acc_descs:tt)*] [$($acc_ser:tt)*] [$($acc_de:tt)*] $($rest:tt)*] $parent:ident ($($parent_meta:tt)*)) => {
        types_helper!(@collect_with_flag
            (true)
            [$($acc_vars)*]
            [$($acc_descs)*]
            [$($acc_ser)*]
            [$($acc_de)*]
            $parent
            ($($parent_meta)*)
            $($rest)*
        );
    };

    (@collect_non_exhaustive [[$($acc_vars:tt)*] [$($acc_descs:tt)*] [$($acc_ser:tt)*] [$($acc_de:tt)*] $($rest:tt)*] $parent:ident ($($parent_meta:tt)*)) => {
        types_helper!(@collect_with_flag
            (false)
            [$($acc_vars)*]
            [$($acc_descs)*]
            [$($acc_ser)*]
            [$($acc_de)*]
            $parent
            ($($parent_meta)*)
            $($rest)*
        );
    };

    // ─── Collector with exhaustive flag (true case) ───
    (@collect_with_flag (true) [$($acc_vars:tt)*] [$($acc_descs:tt)*] [$($acc_ser:tt)*] [$($acc_de:tt)*] $parent:ident ($($parent_meta:tt)*) ) => {
        paste! {
            #[derive(Debug, Clone, Serialize, Deserialize)]
            pub enum [<$parent Type>] {
                $($acc_vars)*
            }

            impl Describable for [<$parent Type>] {
                fn descriptor() -> TypeDesc {
                    TypeDesc {
                        name: stringify!($parent).to_string(),
                        display: extract_display!($($parent_meta)*).to_string(),
                        description: extract_description!($($parent_meta)*).to_string(),
                        exhaustive: true,
                        children: vec![
                            $($acc_descs)*
                        ],
                    }
                }
            }
        }
    };

    // ─── Collector with exhaustive flag (false case) ───
    (@collect_with_flag (false) [$($acc_vars:tt)*] [$($acc_descs:tt)*] [$($acc_ser:tt)*] [$($acc_de:tt)*] $parent:ident ($($parent_meta:tt)*) ) => {
        paste! {
            #[derive(Debug, Clone)]
            #[non_exhaustive]
            pub enum [<$parent Type>] {
                $($acc_vars)*
                Other(String),
            }

            impl Serialize for [<$parent Type>] {
                fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
                where
                    S: Serializer,
                {
                    match self {
                        $($acc_ser)*
                        [<$parent Type>]::Other(s) => serializer.serialize_str(s),
                    }
                }
            }

            impl<'de> Deserialize<'de> for [<$parent Type>] {
                fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
                where
                    D: Deserializer<'de>,
                {
                    struct [<$parent TypeVisitor>];

                    impl<'de> Visitor<'de> for [<$parent TypeVisitor>] {
                        type Value = [<$parent Type>];

                        fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                            formatter.write_str(concat!("a string representing ", stringify!($parent)))
                        }

                        fn visit_str<E>(self, value: &str) -> Result<[<$parent Type>], E>
                        where
                            E: de::Error,
                        {
                            match value {
                                $($acc_de)*
                                other => Ok([<$parent Type>]::Other(other.to_string())),
                            }
                        }
                    }

                    deserializer.deserialize_str([<$parent TypeVisitor>])
                }
            }

            impl Describable for [<$parent Type>] {
                fn descriptor() -> TypeDesc {
                    TypeDesc {
                        name: stringify!($parent).to_string(),
                        display: extract_display!($($parent_meta)*).to_string(),
                        description: extract_description!($($parent_meta)*).to_string(),
                        exhaustive: false,
                        children: vec![
                            $($acc_descs)*
                        ],
                    }
                }
            }
        }
    };

    // ─── Continue collecting variants ───
    
    // Nested variant with meta and children
    (@collect_with_flag ($exhaustive:tt) [$($acc_vars:tt)*] [$($acc_descs:tt)*] [$($acc_ser:tt)*] [$($acc_de:tt)*] $parent:ident ($($parent_meta:tt)*)
        $variant:ident ($($meta:tt)*) { $($children:tt)* }
        $($rest:tt)*
    ) => {
        paste! {
            types_helper!(@collect_with_flag
                ($exhaustive)
                [
                    $($acc_vars)*
                    $variant([<$variant Type>]),
                ]
                [
                    $($acc_descs)*
                    {
                        let mut __d = [<$variant Type>]::descriptor();
                        __d.name = stringify!($variant).to_string();
                        __d.display = extract_display!($($meta)*).to_string();
                        __d.description = extract_description!($($meta)*).to_string();
                        __d.exhaustive = is_exhaustive!($($meta)*);
                        __d
                    },
                ]
                [
                    $($acc_ser)*
                    [<$parent Type>]::$variant(inner) => inner.serialize(serializer),
                ]
                [
                    $($acc_de)*
                ]
                $parent ($($parent_meta)*)
                $($rest)*
            );
        }
    };

    // Nested variant with only children
    (@collect_with_flag ($exhaustive:tt) [$($acc_vars:tt)*] [$($acc_descs:tt)*] [$($acc_ser:tt)*] [$($acc_de:tt)*] $parent:ident ($($parent_meta:tt)*)
        $variant:ident { $($children:tt)* }
        $($rest:tt)*
    ) => {
        paste! {
            types_helper!(@collect_with_flag
                ($exhaustive)
                [
                    $($acc_vars)*
                    $variant([<$variant Type>]),
                ]
                [
                    $($acc_descs)*
                    [<$variant Type>]::descriptor(),
                ]
                [
                    $($acc_ser)*
                    [<$parent Type>]::$variant(inner) => inner.serialize(serializer),
                ]
                [
                    $($acc_de)*
                ]
                $parent ($($parent_meta)*)
                $($rest)*
            );
        }
    };

    // Leaf variant with meta
    (@collect_with_flag ($exhaustive:tt) [$($acc_vars:tt)*] [$($acc_descs:tt)*] [$($acc_ser:tt)*] [$($acc_de:tt)*] $parent:ident ($($parent_meta:tt)*)
        $variant:ident ($($meta:tt)*)
        $($rest:tt)*
    ) => {
        paste! {
            types_helper!(@collect_with_flag
                ($exhaustive)
                [
                    $($acc_vars)*
                    $variant,
                ]
                [
                    $($acc_descs)*
                    TypeDesc {
                        name: stringify!($variant).to_string(),
                        display: extract_display!($($meta)*).to_string(),
                        description: extract_description!($($meta)*).to_string(),
                        exhaustive: is_exhaustive!($($meta)*),
                        children: vec![],
                    },
                ]
                [
                    $($acc_ser)*
                    [<$parent Type>]::$variant => serializer.serialize_str(stringify!($variant)),
                ]
                [
                    $($acc_de)*
                    stringify!($variant) => Ok([<$parent Type>]::$variant),
                ]
                $parent ($($parent_meta)*)
                $($rest)*
            );
        }
    };

    // Leaf variant empty
    (@collect_with_flag ($exhaustive:tt) [$($acc_vars:tt)*] [$($acc_descs:tt)*] [$($acc_ser:tt)*] [$($acc_de:tt)*] $parent:ident ($($parent_meta:tt)*)
        $variant:ident
        $($rest:tt)*
    ) => {
        paste! {
            types_helper!(@collect_with_flag
                ($exhaustive)
                [
                    $($acc_vars)*
                    $variant,
                ]
                [
                    $($acc_descs)*
                    TypeDesc {
                        name: stringify!($variant).to_string(),
                        display: "".to_string(),
                        description: "".to_string(),
                        exhaustive: false,
                        children: vec![],
                    },
                ]
                [
                    $($acc_ser)*
                    [<$parent Type>]::$variant => serializer.serialize_str(stringify!($variant)),
                ]
                [
                    $($acc_de)*
                    stringify!($variant) => Ok([<$parent Type>]::$variant),
                ]
                $parent ($($parent_meta)*)
                $($rest)*
            );
        }
    };

    // Skip comma
    (@collect_with_flag ($exhaustive:tt) [$($acc_vars:tt)*] [$($acc_descs:tt)*] [$($acc_ser:tt)*] [$($acc_de:tt)*] $parent:ident ($($parent_meta:tt)*)
        ,
        $($rest:tt)*
    ) => {
        types_helper!(@collect_with_flag ($exhaustive) [$($acc_vars)*] [$($acc_descs)*] [$($acc_ser)*] [$($acc_de)*] $parent ($($parent_meta)*) $($rest)* );
    };
}

// ──────────────────────────────────────────────
// Example usage
// ──────────────────────────────────────────────
types!(
    Identifier (display = "Identifier", description = "Identifies resources", exhaustive) {
        Primary (display = "Primary", description = "Primary identifier"),
        Authority (display = "Authority", description = "Identified resource on an external authority") {
            Example (display = "Example", description = "Let's find out", exhaustive) {
                Example1,
                Example2
            }
        },
        Deprecated (display = "Deprecated", description = "Deprecated identifier", exhaustive) {
            Merged
        }
    }
);

#[test]
fn dump() {
    println!("{:#?}", IdentifierType::descriptor());
    println!("{:#?}", AuthorityType::descriptor());
    println!("{:#?}", DeprecatedType::descriptor());
}

#[test]
fn test_serialization() {
    // Test exhaustive type (IdentifierType)
    let id = IdentifierType::Primary;
    let json = serde_json::to_string(&id).unwrap();
    println!("Primary: {}", json);
    assert_eq!(json, "\"Primary\"");
    
    // Test non-exhaustive type (AuthorityType)
    let auth = AuthorityType::Example;
    let json = serde_json::to_string(&auth).unwrap();
    println!("Example: {}", json);
    assert_eq!(json, "\"Example\"");
    
    let other = AuthorityType::Other("CustomAuthority".to_string());
    let json = serde_json::to_string(&other).unwrap();
    println!("Other: {}", json);
    assert_eq!(json, "\"CustomAuthority\"");
    
    // Test deserialization
    let parsed: AuthorityType = serde_json::from_str("\"Example\"").unwrap();
    println!("Parsed Example: {:?}", parsed);
    
    let parsed: AuthorityType = serde_json::from_str("\"CustomAuthority\"").unwrap();
    println!("Parsed CustomAuthority: {:?}", parsed);
    assert!(matches!(parsed, AuthorityType::Other(s) if s == "CustomAuthority"));
}