/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

#![recursion_limit = "10000"]

use serde::{Serialize, Deserialize, Serializer, Deserializer};
use fluent_uri::Uri;
use language_tags::LanguageTag;
use vec1::Vec1;
use stemma_date::DateRepr;

type timestamp = isize;

//////// TYPE DESCRIPTION-GENERATION ////////

/// Hierarchial type description metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeDescriptor {
    pub name: String,
    pub display: String,
    pub description: String,
    pub exhaustive: bool,
    pub children: Vec<TypeDescriptor>,
}

/// Accessor for [`TypeDescriptor`] given a type or instance of a type.
pub trait HasDescriptor {
    /// Returns the type description for a Rust type.
    fn descriptor() -> TypeDescriptor;
    
    /// Returns the type description for an instance of a Rust type.
    fn get_descriptor(&self) -> TypeDescriptor {
        Self::descriptor()
    }
}

macro_rules! types {
    // Entry
    (
        $name:ident
        $(($($meta:tt)*))?
        {
            $($body:tt)*
        }
    ) => {
        {
            println!("Enum-like: {}", stringify!($name));

            $(
                types!(@parse_meta $($meta)*);
            )?

            types!(@variants $name ; $($body)*);
        }
    };

    // Metadata parsers
    (@parse_meta display = $disp:literal , description = $desc:literal , exhaustive) => {
        println!("  → display:     {}", $disp);
        println!("  → description: {}", $desc);
        println!("  → exhaustive:  true");
    };
    (@parse_meta display = $disp:literal , description = $desc:literal) => {
        println!("  → display:     {}", $disp);
        println!("  → description: {}", $desc);
    };
    (@parse_meta exhaustive) => {
        println!("  → exhaustive:  true");
    };
    (@parse_meta display = $disp:literal) => {
        println!("  → display:     {}", $disp);
    };
    (@parse_meta) => {};

    // 1. variant (meta) = [fields] 
    (@variants $enum_name:ident ;
        $variant:ident ($($meta:tt)*) = [ $($fields:tt)* ]
        $(,)?
        $($rest:tt)*
    ) => {
        println!("\nVariant: {}", stringify!($variant));
        types!(@parse_meta $($meta)*);
        types!(@fields $($fields)*);
        types!(@variants $enum_name ; $($rest)*);
    };

    // 2. variant (meta) { nested }
    (@variants $enum_name:ident ;
        $variant:ident ($($meta:tt)*) {
            $($inner:tt)*
        }
        $(,)?
        $($rest:tt)*
    ) => {
        println!("\nGroup variant (with meta): {}", stringify!($variant));
        types!(@parse_meta $($meta)*);
        println!("  → contains nested variants:");
        types!(@variants $enum_name ; $($inner)*);
        types!(@variants $enum_name ; $($rest)*);
    };

    // 3. variant (meta)  
    (@variants $enum_name:ident ;
        $variant:ident ($($meta:tt)*)
        $(,)?
        $($rest:tt)*
    ) => {
        println!("\nVariant: {}", stringify!($variant));
        types!(@parse_meta $($meta)*);
        println!("  → (unit variant)");
        types!(@variants $enum_name ; $($rest)*);
    };

    // 4. variant = [fields]
    (@variants $enum_name:ident ;
        $variant:ident = [ $($fields:tt)* ]
        $(,)?
        $($rest:tt)*
    ) => {
        println!("\nVariant: {}", stringify!($variant));
        types!(@fields $($fields)*);
        types!(@variants $enum_name ; $($rest)*);
    };

    // 5. variant { nested }
    (@variants $enum_name:ident ;
        $variant:ident {
            $($inner:tt)*
        }
        $(,)?
        $($rest:tt)*
    ) => {
        println!("\nGroup variant: {}", stringify!($variant));
        println!("  → contains nested variants:");
        types!(@variants $enum_name ; $($inner)*);
        types!(@variants $enum_name ; $($rest)*);
    };

    // 6. bare variant 
    (@variants $enum_name:ident ;
        $variant:ident
        $(,)?
        $($rest:tt)*
    ) => {
        println!("\nVariant: {}", stringify!($variant));
        println!("  → (unit variant)");
        types!(@variants $enum_name ; $($rest)*);
    };

    (@variants $enum_name:ident ; ) => {};

    // Allow trailing comma by recursing
    (@variants $enum_name:ident ; , $($rest:tt)*) => {
        types!(@variants $enum_name ; $($rest)*);
    };

    (@fields ) => {};
    (@fields $fname:ident : $ftype:ty $(,)? ) => {
        println!("  field: {} : {}", stringify!($fname), stringify!($ftype));
    };
    (@fields $fname:ident : $ftype:ty , $($more:tt)* ) => {
        println!("  field: {} : {}", stringify!($fname), stringify!($ftype));
        types!(@fields $($more)*);
    };
}

#[test]
fn main() {
    types!(
        Example (display = "...", description = "...", exhaustive) {
            A (display = "Example A", description = "Description for A") = [field1: i32, field2: String]
            B {
                C = [x: f64]
                D {
                    F = [limit: (usize, usize)]
                }
            }
            E (exhaustive)
        }
    );
}

//////// SECOND-ORDER COMPONENTS ////////

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct TextValue {
    pub lang: LanguageTag,
    pub value: String
}

/// A URI which uniquely identifies a particular genealogical resource.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Identifier {
    pub r#type: Option<IdentifierType>,
    pub value: Uri<String>
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum IdentifierType {
    /// A primary [`Identifier`] which is valid and currently in use.
    Primary, 
    /// A deprecated [`Identifier`] which is no longer in use or has been superceded but which remains valid.
    Deprecated,
    /// An identifier which points to a resource on an external system.
    Authority
}

/// An uploaded document, image, audio, or audiovisual entity.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct MediaItem {
    pub lang: LanguageTag,
    pub mime: String,
    pub data: Vec<u8>,
    pub attribution: Attribution
}

/// A collection of [`MediaItem`]s which are versions of the same resource.
///
/// For example, an audio recording should have a [`MediaItem`] with a MIME type of `audio/mpeg` which is marked as [`MediaType::Original`] and then might also have a transcription, which is a text document marked as [`MediaType::Transcription`].
///
/// In the case where no [`MediaItem`]s can be produced it is vital that the `about`, `mediator`, `publisher`, and `authors` fields are given. These will be used to generate a citation.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Media {
    pub identifiers: Vec1<Identifier>,
    /// A title for this media as used within the application.
    pub title: String,
    pub notes: Vec<Note>,
    pub attribution: Attribution,
    /// The [`MediaItem`]s contained in this media annotated with their [`MediaType`].
    ///
    /// Please refer there for details on how this is to be interpreted.
    pub media: Vec<(MediaType, MediaItem)>,
    /// A URI for accessing the media. 
    pub about: Option<Uri<String>>, 
    /// The entity which mediates access to the resource. 
    pub mediator: Option<Agent>, 
    /// The entity which makes available the resource. 
    pub publisher: Option<Agent>, 
    /// The entities which authored the resource. 
    pub authors: Vec<Agent>, 
    /// A URI describing the rights or license of the resource. 
    pub rights: Option<Uri<String>>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum MediaType {
    /// The original form of a resource. Any reference to parts of [`Media`] are done in regards to this original.
    ///
    /// Only one [`MediaItem`] marked as original may be included in [`Media`].
    Original,
    /// A summary of a resource, which must be text-based.
    Abstract,
    /// A transcription of an audio resource, which must be text-based.
    Transcription,
    /// A translation of a resource.
    Translation,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum ConfidenceLevel {
    High, Medium, Low
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum RegionQualifier {
    /// A region of text in a digital document beginning from a character index `a` through a character index `b`.
    CharacterRegion(usize, usize),
    /// A rectangular region of a digital image in the bounding box `(x_1, y_1)` through `(x_2, y_2)`.
    RectangleRegion {
        point1: (usize, usize),
        point2: (usize, usize)
    },
    /// A region of time in an audio or audiovisiual recording beginning from a millisecond index `a` through a millisecond index `b`.
    TimeRegion(usize, usize),
    /// A region of pages in a multi-page document beginning from page `a` and going through page `b`. Pages are 1-indexed from the beginning of the document and do not account for any custom numbering in the document.
    PageRegion(usize, usize),
    /// The entire document.
    Whole
}

/// Metadata pertaining to the maintainer and original contributor of genealogical data.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Attribution {
    pub contributor: Option<Agent>,
    pub last_modified: Option<timestamp>,
    pub change_message: Option<String>,
    pub creator: Option<Agent>,
    pub created: Option<timestamp>
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub title: Option<String>,
    pub text: String,
    pub attribution: Attribution
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Date {
    /// The date as it appears in a source.
    pub original: TextValue,
    /// The standardized representation of that date.
    pub formal: DateRepr
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct OnlineAccount {
    pub service_homepage: Uri<String>,
    pub account_name: String
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Address {
    pub street: Option<String>,
    pub street2: Option<String>,
    pub street3: Option<String>,
    pub street4: Option<String>,
    pub street5: Option<String>,
    pub street6: Option<String>,
    pub city: Option<String>,
    pub country: Option<String>,
    pub postal_code: Option<String>,
    pub province: Option<String>
}

//////// GENEALOGICAL DATA ////////

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Subject {
    /// Media resources for this subject besides sources.
    pub media: Vec<(RegionQualifier, Media)>,
    pub identifiers: Vec1<Identifier>,
    #[serde(flatten)]
    pub conclusion: Claim
}

/// Information which has been derived or interpreted from sources.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Claim {
    /// The [`RegionQualifier`] refers to the [`MediaType::Original`] [`MediaItem`], if present. If not, it refers to that of the original media which is unavailable.
    pub sources: Vec<(RegionQualifier, Media)>,
    pub analysis: Option<Media>,
    pub notes: Vec<Note>,
    pub confidence: ConfidenceLevel,
    pub attribution: Attribution
}

//////// FIRST-ORDER DATA ////////

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Agent {
    pub identifiers: Vec1<Identifier>,
    pub names: Vec<TextValue>,
    pub homepage: Option<Uri<String>>,
    pub openid: Option<Uri<String>>,
    pub accounts: Vec<OnlineAccount>,
    pub emails: Vec<Uri<String>>,
    pub phones: Vec<Uri<String>>,
    pub addresses: Vec<Address>,
    pub person: Option<Person>
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
struct Person {}