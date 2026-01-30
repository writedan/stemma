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
        types_helper!(@collect [] [] $root ($($root_meta)*) $($body)* );
    };
}

// ──────────────────────────────────────────────
// Internal helper macro (handles recursion without ambiguity)
// ──────────────────────────────────────────────

macro_rules! types_helper {
    // ─── Generate nested child enums ───
    (@gen_children $variant:ident ($($meta:tt)*) { $($children:tt)* } $($rest:tt)*) => {
        // Fixed: Don't add "Type" here since types! macro will add it
        types!($variant ($($meta)*) { $($children)* });
        types_helper!(@gen_children $($rest)*);
    };

    (@gen_children $variant:ident { $($children:tt)* } $($rest:tt)*) => {
        // Fixed: Don't add "Type" here since types! macro will add it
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

    // ─── Collector for final enum + descriptor ───
    (@collect [$($acc_vars:tt)*] [$($acc_descs:tt)*] $parent:ident ($($parent_meta:tt)*) ) => {
        paste! {
            #[derive(Debug, Clone, Serialize, Deserialize)]
            pub enum [<$parent Type>] {
                $($acc_vars)*
                Other(String),
            }

            impl Describable for [<$parent Type>] {
                fn descriptor() -> TypeDesc {
                    TypeDesc {
                        name: stringify!($parent).to_string(),
                        display: extract_display!($($parent_meta)*).to_string(),
                        description: extract_description!($($parent_meta)*).to_string(),
                        exhaustive: is_exhaustive!($($parent_meta)*),
                        children: vec![
                            $($acc_descs)*
                        ],
                    }
                }
            }
        }
    };

    // Nested variant with meta and children
    (@collect [$($acc_vars:tt)*] [$($acc_descs:tt)*] $parent:ident ($($parent_meta:tt)*)
        $variant:ident ($($meta:tt)*) { $($children:tt)* }
        $($rest:tt)*
    ) => {
        paste! {
            types_helper!(@collect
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
                $parent ($($parent_meta)*)
                $($rest)*
            );
        }
    };

    // Nested variant with only children
    (@collect [$($acc_vars:tt)*] [$($acc_descs:tt)*] $parent:ident ($($parent_meta:tt)*)
        $variant:ident { $($children:tt)* }
        $($rest:tt)*
    ) => {
        paste! {
            types_helper!(@collect
                [
                    $($acc_vars)*
                    $variant([<$variant Type>]),
                ]
                [
                    $($acc_descs)*
                    [<$variant Type>]::descriptor(),
                ]
                $parent ($($parent_meta)*)
                $($rest)*
            );
        }
    };

    // Leaf variant with meta
    (@collect [$($acc_vars:tt)*] [$($acc_descs:tt)*] $parent:ident ($($parent_meta:tt)*)
        $variant:ident ($($meta:tt)*)
        $($rest:tt)*
    ) => {
        types_helper!(@collect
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
            $parent ($($parent_meta)*)
            $($rest)*
        );
    };

    // Leaf variant empty
    (@collect [$($acc_vars:tt)*] [$($acc_descs:tt)*] $parent:ident ($($parent_meta:tt)*)
        $variant:ident
        $($rest:tt)*
    ) => {
        types_helper!(@collect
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
            $parent ($($parent_meta)*)
            $($rest)*
        );
    };

    // Skip comma
    (@collect [$($acc_vars:tt)*] [$($acc_descs:tt)*] $parent:ident ($($parent_meta:tt)*)
        ,
        $($rest:tt)*
    ) => {
        types_helper!(@collect [$($acc_vars)*] [$($acc_descs)*] $parent ($($parent_meta)*) $($rest)* );
    };
}

// ──────────────────────────────────────────────
// Example usage
// ──────────────────────────────────────────────
types!(
    Identifier (display = "Identifier", description = "Identifies resources", exhaustive) {
        Primary (display = "Primary", description = "Primary identifier"),
        Authority (display = "Authority", description = "Identified resource on an external authority") {
            Example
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