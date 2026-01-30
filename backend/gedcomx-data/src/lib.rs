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

// -------------------------
// Helpers
// -------------------------
macro_rules! extract_description {
    (description = $val:literal $($rest:tt)*) => { $val };
    ($head:tt $($rest:tt)*) => { extract_description!($($rest)*) };
    () => { "" };
}

macro_rules! extract_display {
    (display = $val:literal $($rest:tt)*) => { $val };
    ($head:tt $($rest:tt)*) => { extract_display!($($rest)*) };
    () => { "" };
}

macro_rules! is_exhaustive {
    (exhaustive $($rest:tt)*) => { true };
    ($($rest:tt)*) => { false };
}

// -------------------------
// types! macro (fixed)
// -------------------------
macro_rules! types {
    (
        $type_name:ident [$($meta:tt)*] {
            $(
                $variant:ident [$($vmeta:tt)*] $( { $($vchildren:tt)* } )?
            ),* $(,)?
        }
    ) => {
        // Generate child types only for variants that have children
        $(
            types!(@maybe_gen_child $variant [$($vmeta)*] $( { $($vchildren)* } )? );
        )*

        paste! {
            #[doc = extract_description!($($meta)*)]
            #[derive(Debug, Clone, Serialize, Deserialize)]
            #[non_exhaustive]
            pub enum [<$type_name Type>] {
                $(
                    $variant,
                )*
                Other(String),
            }

            impl Describable for [<$type_name Type>] {
                fn descriptor() -> TypeDesc {
                    TypeDesc {
                        name: stringify!($type_name).to_string(),
                        display: extract_display!($($meta)*).to_string(),
                        description: extract_description!($($meta)*).to_string(),
                        exhaustive: is_exhaustive!($($meta)*),
                        children: vec![
                            $(
                                types!(@child_desc $variant $( { $($vchildren)* } )? )
                            ),*
                        ],
                    }
                }
            }
        }
    };

    // If the variant has children: recursively generate nested type
    (@maybe_gen_child $variant:ident [$($vmeta:tt)*] { $($vchildren:tt)* }) => {
        types!($variant [$($vmeta)*] { $($vchildren)* });
    };

    // Leaf variants: do nothing (no extra type)
    (@maybe_gen_child $variant:ident [$($vmeta:tt)*]) => {};

    // Descriptor for child: if has children, use its generated type; otherwise just a leaf TypeDesc
    (@child_desc $variant:ident { $($vchildren:tt)* }) => {
        paste! { [<$variant Type>]::descriptor() }
    };
    (@child_desc $variant:ident) => {
        TypeDesc {
            name: stringify!($variant).to_string(),
            display: "".to_string(),
            description: "".to_string(),
            exhaustive: false,
            children: vec![],
        }
    };
}

// -------------------------
// Example usage
// -------------------------
types!(
    Identifier [exhaustive, description = "Represents the types of [`Identifier`]."] {
        Primary [display = "Primary", description = "A primary [`Identifier`]."],
        Authority [exhaustive, display = "Authority", description = "An [`Identifier`] from an external authority."] {
            Example1 [display = "First Example"],
            Example2 [display = "Second Example"],
        },
        Deprecated [display = "Deprecated", description = "A deprecated identifier."] {
            Merged []
        },
    }
);

#[test]
fn test() {
    println!("{:#?}", IdentifierType::descriptor());
    println!("{:#?}", AuthorityType::descriptor());
}
