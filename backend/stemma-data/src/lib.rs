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
use crate::types::*;
use crate::entities::{Identifiable, Resolvable};

type Timestamp = isize;

types!(
    GroupRole {}
);

types!(
    EventRole {
        Principal, Participant, Official, Witness
    }
);

types!(
    Relationship {
        Couple, ParentChild, GodparentOf, EnslavedBy
    }
);

/// A URI which uniquely identifies a particular genealogical resource.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Identifier {
    pub r#type: Option<IdentifierType>,
    pub value: Uri<String>
}

types!(
    Identifier (display = "Identifiers") {
        Primary (description = "A primary [`Identifier`] which is valid and currently in use."),
        Deprecated (description = "A deprecated [`Identifier`] which has been superceded but which remains valid."),
        Authority (description = "An identifier which is derived from a resource on an external system.")
    }
);

entity!(
    Media (description = "An uploaded document, image, audio, audiovisual, or other sort of digital resource.") {
        identifiers: [Identifier] ref,
        derived_from: [Media] ref opt,
        lang: LanguageTag opt,
        mime: String,
        r#type: RepresentationType,
        data: [u8] opt,
        attribution: Attribution ref,
    }
);

entity!(
    MediaReference (description = "The intellectual entity of a media resource.") {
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
);

types!(
    Representation {
        SourceCapture (description = "A scan, photo, audio recording"),
        Transcription,
        Translation,
        Abstract,
        Original (description = "The original, digital-native document as presented.")
    }
);

entity!(
    MediaCitation {
        media: Media ref,
        region: RegionQualifierType opt,
    }
);

types!(
    Qualifier {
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
);

entity!(
    Agent {
        identifiers: [Identifier] ref,
        names: [TextValue] ref opt,
        homepage: Uri<String> opt,
        accounts: [OnlineAccount] ref opt,
        emails: [Uri<String>] opt,
        phones: [Uri<String>] opt,
        addresses: [Address] ref opt,
        person: Person ref opt,
    }
);

entity!(
    TextValue {
        lang: LanguageTag opt,
        value: String,
    }
);

entity!(
    Address {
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
);

entity!(
    Note {
        lang: LanguageTag opt,
        title: String opt,
        text: String,
        attribution: Attribution ref opt,
    }
);

entity!(
    Attribution {
        contributor: Agent ref opt,
        modified: Timestamp,
        changeMessage: String opt,
        creator: Agent ref opt,
        created: Timestamp,
    }
);

entity!(
    OnlineAccount {
        serviceHomepage: Uri<String>,
        accountName: String,
    }
);

entity!(
    Conclusion {
        lang: LanguageTag opt,
        sources: [SourceReference] ref opt,
        analyses: [MediaCitation] ref opt,
        notes: [Note] ref opt,
        confidence: ConfidenceType opt,
        attribution: Attribution ref opt,
        identifiers: [Identifier] ref
    }
);

types!(
    Confidence {
        High, Medium, Low
    }
);

entity!(
    Subject {
        conclusion: Conclusion ref flat,
        media: [MediaCitation] ref opt,
        identifiers: [Identifier] ref
    }
);

// ── Reified relationship, and lightweight edge entities ────────────────────
//
// Some references need to carry information about the reference itself —
// a role, a type, a date — that doesn't have its own identity apart from
// that reference. `ParticipatedInEdge` and `MemberOfEdge` below are that:
// plain data (a role/type enum, an optional date or note) alongside a
// `target: T ref flat` field, declared with their own `entity!` call and
// pulled in via a field's `via` modifier (see `entities::entity!`'s docs).
//
// Other references are to something with real standing of its own in the
// vocabulary — something you'd want to cite sources for, attach notes to,
// or reference independently of any one connection it happens to be part
// of. `Relationship` (below) is that case: two people's relationship is
// itself a genealogical claim, with its own evidence and provenance, not
// just a label on an edge. So it's a full entity — with its own
// identifiers and a `Conclusion` — referenced with a plain `ref` field
// from `Person`, rather than a `via` edge.
//
// `Person` is declared further down, but forward references between
// top-level items are fine in Rust — order here doesn't matter, these are
// grouped with Person for readability.

/// A relationship between two [`Person`]s (e.g. Couple, ParentChild).
/// Extends [`Conclusion`] so it can carry its own sources, notes,
/// attribution, and confidence, plus any [`Fact`]s scoped to the
/// relationship itself (e.g. a marriage `Fact`).
///
/// This is a full entity rather than a `via` edge like `ParticipatedInEdge`/
/// `MemberOfEdge` because a relationship is itself a claim with its own
/// evidence — it needs to reference `Fact`s and carry a `Conclusion`, which
/// only makes sense for something with its own identity in the vocabulary.
entity!(
    Relationship (description = "A relationship between two Persons, with its own identifiers, sources, and facts.") {
        conclusion: Conclusion ref flat,
        r#type: RelationshipType,
        facts: [Fact] ref opt,
        person1: Person ref flat,
        person2: Person ref flat,
    }
);

entity!(
    ParticipatedInEdge (description = "The role a [`Person`] played in an [`Event`] (see [`EventRoleType`]). Kept as a lightweight `via` edge rather than a full entity, since it's just a label on the connection, not something with its own standing in the vocabulary.") {
        r#type: EventRoleType,
        details: String opt,
        target: Event ref flat,
    }
);

entity!(
    MemberOfEdge (description = "A [`Person`]'s membership in a [`Group`] (see [`GroupRoleType`]), optionally scoped to a date. Kept as a lightweight `via` edge for the same reason as [`ParticipatedInEdge`] — a label on the connection, not its own vocabulary entity.") {
        r#type: GroupRoleType,
        date: DateRepr opt,
        target: Group ref flat,
    }
);

entity!(
    Person {
        subject: Subject ref flat,
        private: bool,
        gender: Gender ref opt,
        names: [Name] ref opt,
        facts: [Fact] ref opt,
        relationships: [Relationship] ref opt,
        events: [Event] ref opt via ParticipatedInEdge,
        groups: [Group] ref opt via MemberOfEdge
    }
);

entity!(
    Gender {
        conclusion: Conclusion ref flat,
        r#type: GenderType
    }
);

types!(
    Gender {
        Male, Female, Unknown, Intersex
    }
);

entity!(
    Name {
        conclusion: Conclusion ref flat,
        r#type: NameType,
        name_forms: [NameForm] ref,
        date: DateRepr
    }
);

types!(
    Name {
        BirthName,
        MarriedName,
        AlsoKnownAs,
        Nickname,
        AdoptiveName,
        FormalName,
        ReligiousName
    }
);

entity!(
    NameForm {
        full_text: TextValue ref opt,
        parts: [NameFormPart] ref opt
    }
);

entity!(
    NameFormPart {
        r#type: NameFormPartType opt,
        value: String,
        qualifiers: [NamePartQualifierType] opt
    }
);

types!(
    NameFormPart {
        Prefix, Suffix, Given, Surname
    }
);

entity!(
    SourceReference {
        description: SourceDescription ref,
        attribution: Attribution ref opt
    }
);

entity!(
    Fact {
        conclusion: Conclusion ref flat,
        r#type: FactType,
        date: DateRepr opt,
        place: PlaceReference opt ref,
        qualifiers: [FactQualifierType] opt
    }
);

types!(
    Fact {
        Adoption, Birth, Burial, Christening, Death, Residence, Divorce, Marriage
    }
);

entity!(
    PlaceReference {
        original: TextValue ref opt,
        description: PlaceDescription ref opt,
        date: DateRepr opt
    }
);

entity!(
    PlaceDescription {
        subject: Subject ref flat,
        names: [TextValue] ref,
        r#type: PlaceDescriptionType opt,
        jurisdictions: [PlaceDescription] ref opt,
        latitude: f64 opt,
        longitude: f64 opt,
        temporalDescription: DateRepr opt,
        spatialDescription: Uri<String> opt,
        address: Address ref opt
    }
);

types!(
    PlaceDescription {}
);

entity!(
    SourceDescription {
        media: MediaCitation ref opt,
        citations: [SourceCitation] ref,
        sources: [SourceReference] ref opt,
        analyses: [MediaCitation] ref opt,
        component_of: SourceReference ref opt,
        titles: [TextValue] ref opt,
        notes: [Note] ref opt,
        coverage: Coverage ref opt,
        descriptions: [TextValue] ref opt,
        identifiers: [Identifier] ref,
        attribution: Attribution ref opt
    }
);

entity!(
    SourceCitation {
        value: TextValue ref
    }
);

entity!(
    Coverage {
        spatial: PlaceReference opt ref,
        temporal: DateRepr opt
    }
);

entity!(
    Event {
        subject: Subject ref flat,
        r#type: EventType opt,
        date: DateRepr opt,
        place: PlaceReference ref opt
    }
);

types!(
    Event {
        Adoption, Birth, Burial, Census, Christening, Death, Divorce, Marriage
    }
);

entity!(
    Group {
        subject: Subject ref flat,
        names: [TextValue] ref,
        date: DateRepr opt,
        places: [PlaceReference] ref opt
    }
);