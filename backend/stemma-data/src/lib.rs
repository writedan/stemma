/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

pub mod scheme;

use serde::{Serialize, Deserialize};
use fluent_uri::Uri;
use language_tags::LanguageTag;
use vec1::Vec1;
use stemma_date::DateRepr;
use crate::scheme::*;

type Timestamp = isize;

/// A URI which uniquely identifies a particular genealogical resource.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Identifier {
    pub r#type: Option<IdentifierType>,
    pub value: Uri<String>
}

scheme!(
    type GroupRole {}

    type EventRole {
        Principal, Participant, Official, Witness
    }

    type Relationship {
        Couple, ParentChild, GodparentOf, EnslavedBy, AncestorDescendant
    }

    type Identifier {
        /// A primary [`Identifier`] which is valid and currently in use.
        Primary,
        /// A deprecated [`Identifier`] which has been superceded but which remains valid.
        Deprecated,
        /// An identifier which is derived from a resource on an external system.
        Authority
    }

    type Representation {
        /// A scan, photo, audio recording, etc.
        SourceCapture,
        Transcription,
        Translation,
        Abstract,
        /// The original, digital-native document as presented.
        Original
    }

    type Qualifier {
        RegionQualifier {
            CharacterRegion = [start: usize, end: usize],
            RectangleRegion = [point1: (usize, usize), point2: (usize, usize)],
            TimeRegion = [start: usize, end: usize],
            PageRegion = [start: usize, end: usize]
        },

        NamePartQualifier {
            Title,
            Primary,
            Secondary,
            Middle,
            Familiar,
            Religious,
            Family,
            Maiden,
            Patronymic,
            Matronymic,
            Geographic,
            Occupational,
            Characteristic,
            Postnom,
            Particle,
            RootName
        },
        FactQualifier {
            Age = [value: usize], Cause, Religion, Transport, NonConsensual
        }
    }

    type Confidence {
        High, Medium, Low
    }

    /// The status of a [`Conclusion`], independent of [`Confidence`] — a conclusion
    /// can be held with high confidence that it is *false* (`Rejected`), so this is
    /// tracked as a separate axis rather than as a fourth confidence value.
    type ConclusionStatus {
        Proposed, Accepted, Rejected
    }

    /// The kind of administrative hierarchy a [`PlaceDescription`] jurisdiction edge
    /// belongs to. A single place commonly sits inside several parallel, non-nested
    /// hierarchies (e.g. civil vs. ecclesiastical vs. judicial), so each jurisdiction
    /// edge is tagged with which hierarchy it walks.
    type Jurisdiction {
        Civil, Ecclesiastical, Judicial, Postal
    }

    type Gender {
        Male, Female, Unknown, Intersex
    }

    type Name {
        BirthName,
        MarriedName,
        AlsoKnownAs,
        Nickname,
        AdoptiveName,
        FormalName,
        ReligiousName
    }

    type NameFormPart {
        Prefix, Suffix, Given, Surname
    }

    type Fact {
        Adoption, Birth, Burial, Christening, Death, Residence, Divorce, Marriage
    }

    type PlaceDescription {}

    type Event {
        Adoption, Birth, Burial, Census, Christening, Death, Divorce, Marriage
    }

    /// An uploaded document, image, audio, audiovisual, or other sort of digital resource.
    entity Media {
        identifiers: [Identifier] ref,
        derived_from: [Media] ref opt,
        lang: LanguageTag opt,
        mime: String,
        r#type: RepresentationType,
        data: [u8] opt,
        attribution: Attribution ref,
    }

    /// The intellectual entity of a media resource.
    entity MediaReference {
        identifiers: [Identifier] ref,
        title: String,
        notes: [Note] ref opt,
        representations: [Media] ref opt,
        about: Uri<String> opt,
        mediator: Agent ref opt,
        publisher: Agent ref opt,
        authors: [Agent] ref opt,
        rights: Uri<String> opt,
    }

    entity MediaCitation {
        media: Media ref,
        region: RegionQualifierType opt,
    }

    entity Agent {
        identifiers: [Identifier] ref,
        names: [TextValue] ref opt,
        homepage: Uri<String> opt,
        accounts: [OnlineAccount] ref opt,
        emails: [Uri<String>] opt,
        phones: [Uri<String>] opt,
        addresses: [Address] ref opt,
        person: Person ref opt,
    }

    entity TextValue {
        lang: LanguageTag opt,
        value: String,
    }

    entity Address {
        city: String opt,
        country: String opt,
        postalCode: String opt,
        stateOrProvince: String opt,
        street: String opt,
        street2: String opt,
        street3: String opt,
        street4: String opt,
        street5: String opt,
        street6: String opt,
    }

    entity Note {
        lang: LanguageTag opt,
        title: String opt,
        text: String,
        attribution: Attribution ref opt,
    }

    entity Attribution {
        contributor: Agent ref opt,
        modified: Timestamp,
        changeMessage: String opt,
        creator: Agent ref opt,
        created: Timestamp,
    }

    entity OnlineAccount {
        serviceHomepage: Uri<String>,
        accountName: String,
    }

    entity Conclusion {
        lang: LanguageTag opt,
        sources: [SourceReference] ref opt,
        notes: [Note] ref opt,
        confidence: ConfidenceType opt,
        status: ConclusionStatusType opt,
        attribution: Attribution ref opt,
        identifiers: [Identifier] ref
    }

    entity Subject {
        conclusion: Conclusion ref flat,
        media: [MediaCitation] ref opt,
        identifiers: [Identifier] ref
    }

    /// A relationship between two Persons, with its own identifiers, sources, and facts.
    entity Relationship {
        conclusion: Conclusion ref flat,
        r#type: RelationshipType,
        facts: [Fact] ref opt,
        person1: Person ref flat,
        person2: Person ref flat,
    }

    /// The role a [`Person`] played in an [`Event`] (see [`EventRoleType`]).
    ///
    /// Kept as a lightweight `via` edge rather than a full entity, since it's just a label on the connection, not something with its own standing in the vocabulary.
    entity ParticipatedInEdge {
        r#type: EventRoleType,
        details: String opt,
        target: Event ref flat,
    }

    /// A [`Person`]'s membership in a [`Group`] (see [`GroupRoleType`]), optionally scoped to a date.
    ///
    /// Kept as a lightweight `via` edge for the same reason as [`ParticipatedInEdge`] — a label on the connection, not its own vocabulary entity.
    entity MemberOfEdge {
        r#type: GroupRoleType,
        date: DateRepr opt,
        target: Group ref flat,
    }

    /// A [`PlaceDescription`]'s membership within a containing place, scoped by
    /// which administrative hierarchy the containment belongs to (see [`JurisdictionType`]).
    ///
    /// Kept as a lightweight `via` edge for the same reason as [`ParticipatedInEdge`] — a
    /// label on the connection, not its own vocabulary entity. This prevents a hierarchy
    /// walk (e.g. "same county") from silently crossing from a civil ancestor into an
    /// ecclesiastical one.
    entity JurisdictionEdge {
        r#type: JurisdictionType,
        target: PlaceDescription ref flat,
    }

    entity Person {
        subject: Subject ref flat,
        private: bool,
        gender: Gender ref opt,
        names: [Name] ref opt,
        facts: [Fact] ref opt,
        relationships: [Relationship] ref opt,
        events: [Event] ref opt via ParticipatedInEdge,
        groups: [Group] ref opt via MemberOfEdge
    }

    entity Gender {
        conclusion: Conclusion ref flat,
        r#type: GenderType
    }

    entity Name {
        conclusion: Conclusion ref flat,
        r#type: NameType,
        name_forms: [NameForm] ref,
        date: DateRepr
    }

    entity NameForm {
        full_text: TextValue ref opt,
        parts: [NameFormPart] ref opt
    }

    entity NameFormPart {
        r#type: NameFormPartType opt,
        value: String,
        qualifiers: [NamePartQualifierType] opt
    }

    entity SourceReference {
        description: SourceDescription ref,
        /// A locator into the source when there is no digitized [`Media`] behind it —
        /// e.g. an unindexed microfilm reel, a phone interview, or a physical book —
        /// where [`MediaCitation`]'s region qualifiers don't apply.
        locator: String opt,
        attribution: Attribution ref opt
    }

    entity PlaceReference {
        original: TextValue ref opt,
        description: PlaceDescription ref opt,
        date: DateRepr opt
    }

    /// A place name bound to the period during which it applied, so that a place's
    /// name history (e.g. Constantinople 1500-1930, Istanbul 1930-present) can be
    /// represented without splitting the place into disconnected entities.
    entity PlaceName {
        name: TextValue ref,
        date: DateRepr opt
    }

    entity PlaceDescription {
        subject: Subject ref flat,
        names: [PlaceName] ref,
        r#type: PlaceDescriptionType opt,
        jurisdictions: [PlaceDescription] ref opt via JurisdictionEdge,
        latitude: f64 opt,
        longitude: f64 opt,
        temporalDescription: DateRepr opt,
        spatialDescription: Uri<String> opt,
        address: Address ref opt
    }

    entity SourceDescription {
        media: MediaReference ref opt,
        citations: [SourceCitation] ref,
        sources: [SourceReference] ref opt,
        component_of: SourceReference ref opt,
        titles: [TextValue] ref opt,
        notes: [Note] ref opt,
        coverage: Coverage ref opt,
        descriptions: [TextValue] ref opt,
        identifiers: [Identifier] ref,
        attribution: Attribution ref opt
    }

    entity SourceCitation {
        value: TextValue ref
    }

    entity Coverage {
        spatial: PlaceReference opt ref,
        temporal: DateRepr opt
    }

    entity Event {
        subject: Subject ref flat,
        r#type: EventType opt,
        date: DateRepr opt,
        place: PlaceReference ref opt
    }

    entity Group {
        subject: Subject ref flat,
        names: [TextValue] ref,
        date: DateRepr opt,
        places: [PlaceReference] ref opt
    }

    entity Fact {
        conclusion: Conclusion ref flat,
        r#type: FactType,
        date: DateRepr opt,
        place: PlaceReference opt ref,
        qualifiers: [FactQualifierType] opt
    }
);