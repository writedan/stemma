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

// -----------------------------
// Small metadata helpers that scan a `meta! { ... }` token list.
// They accept `;` separated entries but also tolerate no semicolons.
// -----------------------------
macro_rules! extract_display {
    (display : $val:literal ; $($rest:tt)*) => { $val };
    (display : $val:literal $($rest:tt)*) => { $val };
    ($head:tt $($rest:tt)*) => { extract_display!($($rest)*) };
    () => { "" };
}
macro_rules! extract_description {
    (description : $val:literal ; $($rest:tt)*) => { $val };
    (description : $val:literal $($rest:tt)*) => { $val };
    ($head:tt $($rest:tt)*) => { extract_description!($($rest)*) };
    () => { "" };
}
macro_rules! is_exhaustive {
    (exhaustive ; $($rest:tt)*) => { true };
    (exhaustive $($rest:tt)*) => { true };
    ($head:tt $($rest:tt)*) => { is_exhaustive!($($rest)*) };
    () => { false };
}

// -----------------------------
// Main macro: semicolon-based, meta! + children! syntax.
// Variant grammar (top-level list):
//
// VariantName {
//     meta! { ... }?        // optional metadata block
//     children! { ... }?    // optional children block
// };
//
// Every variant MUST finish with a semicolon at the top-level list (or child list).
// -----------------------------
macro_rules! types {
    // ENTRY: top-level
    (
        $parent:ident {
            $($variants:tt)*
        }
    ) => {
        // 1) generate nested child enums first
        types!(@gen_children $($variants)* );

        // 2) collect variant tokens & child descriptors and then emit final code
        types!(@collect [] [] $parent { $($variants)* } );
    };

    // -----------------------------
    // (1) Generate nested child enums
    //
    // Match forms:
    // - Variant { meta! { ... } children! { ... } } ;
    // - Variant { children! { ... } } ;
    // - Variant { meta! { ... } } ;
    // - Variant { } ;
    // -----------------------------
    (@gen_children
        $variant:ident {
            meta! { $($meta:tt)* }
            children! { $($children:tt)* }
        } ; $($rest:tt)*
    ) => {
        // Define nested child enum before the parent references it.
        paste! {
            types! { [<$variant Type>] { $($children)* } }
        }
        types!(@gen_children $($rest)*);
    };

    (@gen_children
        $variant:ident {
            children! { $($children:tt)* }
        } ; $($rest:tt)*
    ) => {
        paste! {
            types! { [<$variant Type>] { $($children)* } }
        }
        types!(@gen_children $($rest)*);
    };

    // variant with metadata only or empty
    (@gen_children
        $variant:ident { $($meta:tt)* } ; $($rest:tt)*
    ) => {
        types!(@gen_children $($rest)*);
    };

    // last element (no trailing semicolon) - children + meta
    (@gen_children
        $variant:ident {
            meta! { $($meta:tt)* }
            children! { $($children:tt)* }
        }
    ) => {
        paste! {
            types! { [<$variant Type>] { $($children)* } }
        }
    };

    // last element - children only
    (@gen_children
        $variant:ident {
            children! { $($children:tt)* }
        }
    ) => {
        paste! {
            types! { [<$variant Type>] { $($children)* } }
        }
    };

    // last element - meta only or empty
    (@gen_children
        $variant:ident { $($meta:tt)* }
    ) => {};

    (@gen_children) => {};

    // -----------------------------
    // (2) Collector accumulates tokens for the final emission.
    // We keep two accumulators:
    //   - $acc_vars: token trees for the enum body (literal tokens,
    //                including [<X Type>] markers to expand inside paste!)
    //   - $acc_descs: expressions to go into children: vec![ ... ]
    //
    // We treat 4 input shapes (with/without meta, with/without children).
    // Each top-level variant is terminated by `;` (except possibly the final one).
    // -----------------------------

    // variant: with meta! and children! and trailing semicolon
    (@collect [$($acc_vars:tt)*] [$($acc_descs:tt)*] $parent:ident {
        $variant:ident {
            meta! { $($meta:tt)* }
            children! { $($children:tt)* }
        } ; $($rest:tt)*
    }) => {
        types!(@collect
            [
                $($acc_vars)*
                // store a literal token sequence that will be valid inside paste!
                $variant([<$variant Type>]),
            ]
            [
                $($acc_descs)*
                // call nested descriptor for children
                [<$variant Type>]::descriptor(),
            ]
            $parent {
                $($rest)*
            }
        );
    };

    // variant: children only, trailing semicolon
    (@collect [$($acc_vars:tt)*] [$($acc_descs:tt)*] $parent:ident {
        $variant:ident {
            children! { $($children:tt)* }
        } ; $($rest:tt)*
    }) => {
        types!(@collect
            [
                $($acc_vars)*
                $variant([<$variant Type>]),
            ]
            [
                $($acc_descs)*
                [<$variant Type>]::descriptor(),
            ]
            $parent {
                $($rest)*
            }
        );
    };

    // variant: meta only (leaf), trailing semicolon
    (@collect [$($acc_vars:tt)*] [$($acc_descs:tt)*] $parent:ident {
        $variant:ident {
            meta! { $($meta:tt)* }
        } ; $($rest:tt)*
    }) => {
        types!(@collect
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
            $parent {
                $($rest)*
            }
        );
    };

    // variant: empty block, trailing semicolon
    (@collect [$($acc_vars:tt)*] [$($acc_descs:tt)*] $parent:ident {
        $variant:ident { } ; $($rest:tt)*
    }) => {
        types!(@collect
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
            $parent {
                $($rest)*
            }
        );
    };

    // --- same four but for last variant (no trailing semicolon) ---

    (@collect [$($acc_vars:tt)*] [$($acc_descs:tt)*] $parent:ident {
        $variant:ident {
            meta! { $($meta:tt)* }
            children! { $($children:tt)* }
        }
    }) => {
        types!(@collect
            [
                $($acc_vars)*
                $variant([<$variant Type>]),
            ]
            [
                $($acc_descs)*
                [<$variant Type>]::descriptor(),
            ]
            $parent { }
        );
    };

    (@collect [$($acc_vars:tt)*] [$($acc_descs:tt)*] $parent:ident {
        $variant:ident {
            children! { $($children:tt)* }
        }
    }) => {
        types!(@collect
            [
                $($acc_vars)*
                $variant([<$variant Type>]),
            ]
            [
                $($acc_descs)*
                [<$variant Type>]::descriptor(),
            ]
            $parent { }
        );
    };

    (@collect [$($acc_vars:tt)*] [$($acc_descs:tt)*] $parent:ident {
        $variant:ident {
            meta! { $($meta:tt)* }
        }
    }) => {
        types!(@collect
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
            $parent { }
        );
    };

    (@collect [$($acc_vars:tt)*] [$($acc_descs:tt)*] $parent:ident {
        $variant:ident { }
    }) => {
        types!(@collect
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
            $parent { }
        );
    };

    // -----------------------------
    // Termination: emit final enum + impl within paste! to expand [<...>]
    // -----------------------------
    (@collect [$($acc_vars:tt)*] [$($acc_descs:tt)*] $parent:ident { }) => {
        paste! {
            #[derive(Debug, Clone, Serialize, Deserialize)]
            #[non_exhaustive]
            pub enum $parent {
                $($acc_vars)*
                Other(String),
            }

            impl Describable for $parent {
                fn descriptor() -> TypeDesc {
                    TypeDesc {
                        name: stringify!($parent).to_string(),
                        display: "".to_string(),
                        description: "".to_string(),
                        exhaustive: false,
                        children: vec![
                            $($acc_descs)*
                        ],
                    }
                }
            }
        }
    };
}

types! {
    IdentifierType {
        Primary {
            meta! {
                display: "Primary";
                description: "A primary identifier";
            }
        };
        Authority {
            meta! {
                display: "Authority";
                description: "From external authority";
                exhaustive;
            }
            children! {
                Example1 {
                    meta! { display: "First Example"; }
                };
                Example2 { };
            }
        };
        Deprecated {
            meta! {
                display: "Deprecated";
                description: "Deprecated identifier";
            }
            children! {
                Merged {
                    meta! { display: "Merged into another"; }
                };
            }
        };
    }
}

#[test]
fn dump() {
    println!("{:#?}", IdentifierType::descriptor());
    println!("{:#?}", AuthorityType::descriptor());
}
