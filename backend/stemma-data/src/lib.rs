/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

mod macros;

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

// //////// SECOND-ORDER COMPONENTS ////////

/// A reference to some other datatype which will be converted to an [`Identifier`] on serialization.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Ref<T>(pub T);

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

/// An uploaded document, image, audio, audiovisual, or other sort of digital resource.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Media {
    pub identifiers: Vec1<Identifier>,
    pub derived_from: Vec<Ref<Media>>,
    pub lang: Option<LanguageTag>,
    pub mime: String,
    pub r#type: RepresentationType,
    pub data: Vec<u8>,
    pub attribution: Attribution
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum RepresentationType {
    /// A scan, photo, audio recording
    SourceCapture,
    Transcription,
    Translation,
    Abstract,
    /// The original document as presented. 
    ///
    /// This cannot be used for photographos or audio or visual recordings as the originals are ephemeral. It can only be used for digital-native media.
    Original
}

/// The intellectual entity of a resource.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct MediaReference {
    pub identifiers: Vec1<Identifier>,
    pub title: String,
    pub notes: Vec<Note>,
    pub representations: Vec<Ref<Media>>,
    pub about: Option<Uri<String>>,
    pub mediator: Option<Ref<Agent>>,
    pub publisher: Option<Ref<Agent>>,
    pub authors: Vec<Ref<Agent>>,
    pub rights: Option<Uri<String>>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct MediaCitation {
    pub media: Ref<Media>,
    pub region: Option<RegionQualifier>
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum RegionQualifier {
    CharacterRegion(usize, usize),
    RectangleRegion { point1: (usize, usize), point2: (usize, usize) },
    TimeRegion(usize, usize),
    PageRegion(usize, usize),
}