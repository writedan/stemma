/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

use serde::{Serialize, Deserialize, Serializer, Deserializer};
use fluent_uri::Uri;
use language_tags::LanguageTag;
use vec1::Vec1;
use stemma_date::DateRepr;

type timestamp = isize;

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Identifier {
    pub r#type: Option<IdentifierType>,
    pub value: Uri<String>
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum IdentifierType {
    Primary, Deprecated
}

/// A form of media which has been uploaded into the application.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Media {
    pub r#type: MediaType,
    pub mime: String,
    pub lang: LanguageTag,
    pub attribution: Attribution,
    pub data: Vec<u8>
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum MediaType {
    /// A short summary of another [`Media`] instance.
    Abstract,
    /// A transcription of another audio [`Media`] instance.
    Transcription,
    /// A translation of another audio or textual [`Media`] instance from one language into another.
    Translation,
    /// The original form of a [`Media`] instance.
    ///
    /// When several [`Media`] instances are grouped in one [`MediaReference`] only one at most may be designated original.
    ///
    /// Not every type of media may be conducive to a digital representation or perhaps does not exist digitally. However, just because the media cannot be directly represented does not mean the other types do not apply.
    Original,
    /// A generic representation of otherwise unrepresentable media such as physical artifacts.
    ///
    /// This may be, in the same example, images of the artifact, or a 3D model thereof; or a DNA sequence, or anything else which encodes an otherwise ineffable reality.
    Representation
}

/// A collection of [`Media`] representing the same original.
///
/// If no media is actually available on a system then it must at least include information on where to locate it.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct MediaReference {
    pub identifiers: Vec1<Identifier>,
    pub title: String,
    pub notes: Vec<Note>,
    pub media: Vec<Media>,
    pub attribution: Attribution,
    /// A URI for the resource.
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

/// The full source of a genealogical conclusion.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    /// A reference to the [`Media`] which backs this source.
    pub media: MediaReference,
    /// The spatial or temporal range covered by this source.
    ///
    /// For example, a journal may cover a set of dates; a recording might showcase a location.
    pub coverage: Option<Coverage>,
    pub attribution: Attribution,
}

/// A particular part of a [`Source`] being cited towards a genealogical conclusion.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SourceCitation {
    pub source: Source,
    pub identifiers: Vec1<Identifier>,
    pub attribution: Attribution,
    /// The regions of the [`Media`] particularly included in this citation. Leave empty if the entire source is cited.
    ///
    /// Qualifiers refer to the [`MediaType::Original`] media and should not be included if intended to reference regions of included media.
    pub qualifiers: Vec<SourceReferenceQualifiers>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Conclusion {
    pub confidence: ConfidenceLevel,
    pub evidence: Vec<SourceCitation>,
    pub notes: Vec<Note>,
    pub attribution: Attribution,
    /// An analysis of the source comporting to the Genealogical Proof Standard connecting a claim to documentation.
    /// 
    /// Must be of the type [`MediaType::Abstract`]. Should not encode any other documents.
    pub analysis: Option<MediaReference>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum ConfidenceLevel {
    High, Medium, Low
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum SourceReferenceQualifiers {
    /// A region of text in a digital document running from `a` to `b` where `a` is the index of the start character and `b` is the index of the end character.
    CharacterRegion(usize, usize),
    /// A rectangular region defined as the area between `(x_1, y_1)` and `(x_2, y_2)`.
    RectangleRegion {
        point1: (usize, usize),
        point2: (usize, usize)
    },
    /// A region of time where `a` is the start time in miliseconds and `b` is the end time in miliseconds.
    TimeRegion(usize, usize),
    /// A region of pages in a multi-page document.
    PageRegion(usize, usize)
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Attribution {
    pub contributor: Agent,
    pub last_modified: timestamp,
    pub change_message: Option<String>,
    pub creator: Agent,
    pub created: timestamp
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub lang: Option<LanguageTag>,
    pub subject: Option<String>,
    pub text: String,
    pub attribution: Attribution
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Coverage {
    // TODO implement Coverage
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Agent {
    // TODO fill out agent
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct TextValue {
    pub lang: LanguageTag,
    pub value: String
}