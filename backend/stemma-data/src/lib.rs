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
    type Identifier {
        Primary,
        Deprecated,
        Authority
    }

    /// The description of a genealogical person.
    entity Person {
        subject: Subject ref flat,
        names: [Name] ref opt,
        facts: [Fact] ref opt,
        events: [Event] via EventRole opt,
        roles: [Group] via GroupRole opt
    }

    /// The description of a genealogical relationship from `person1` to `person2`.
    entity Relationship {
        subject: Subject ref flat,
        r#type: EventType opt,
        person1: Person ref,
        person2: Person ref,
        facts: [Fact] ref opt
    }

    type Event {
        Adoption,
        AdultChristening,
        Annulment,
        Baptism,
        /// Should be understood as inclusive of a bat mitzvah.
        BarMitzvah,
        Birth,
        Blessing,
        Burial,
        Census,
        Christening,
        Circumcision,
        Confirmation,
        Cremation,
        Death,
        Divorce,
        DivorceFiling,
        Education,
        Engagement,
        Emigration,
        Excommunication,
        FirstCommunion,
        Funeral,
        Immigration,
        LandTransaction,
        Marriage,
        MilitaryAward,
        MilitaryDischarge,
        Mission,
        MoveFrom,
        MoveTo,
        Naturalization,
        Ordination,
        Retirement
    }

    /// The description of a genealogical event.
    entity Event {
        subject: Subject ref flat,
        r#type: EventType opt,
        date: Date opt,
        place: Place ref opt
    }

    /// The description of a genealogical place.
    entity Place {
        subject: Subject ref flat,
        names: [TextValue] ref,
        r#type: PlaceType opt,
        jurisdictions: [PlaceReference] via Jurisdiction opt,
        latitude: f64 opt,
        longitude: f64 opt,
        temporal_description: Date ref opt,
        spatial_description: Uri<String> opt,
        address: Address ref opt
    }

    type Place {}

    /// The description of a group or institution.
    entity Group {
        subject: Subject ref flat,
        names: [TextValue] ref opt,
        date: Date ref opt,
        /// The [`Place`]s associated with this group as bounded by time.
        ///
        /// For example, a parish might have had one location for the first X years and another church for the last Y years.
        places: [PlaceReference] ref opt,
        /// A reference to a containing, parent, or other supervisory body of this group.
        parent: Group ref opt
    }

    /// A digital representation of an [`Artifact`].
    entity Media {
        identifiers: [Identifier] ref,
        lang: LanguageTag opt,
        mime: String,
        r#type: RepresentationType opt,
        data: [u8],
        attribution: Attribution ref opt
    }

    type Representation {
        /// A scan, photo, audio recording, etc.
        SourceCapture,
        Transcription,
        Translation,
        Abstract,
        /// The authoritative representation.
        Canonical
    }

    /// A distinct physical or digital object existing in the world, which may have digital representations.
    entity Artifact {
        identifiers: [Identifier] ref,
        titles: [TextValue] ref opt,
        r#type: ResourceType,
        /// The actual [`Media`] digital encodings of this artifact.
        media: [Media] ref opt,
        attribution: Attribution ref opt
    }

    type Resource {
        Collection, PhysicalArtifact, DigitalArtifact, Record 
    }

    /// An artifact that has been identified as evidence for genealogical research.
    ///
    /// A source is the smallest unit of information a researcher can independently cite. For example, it could be an individual birth record, a census entry, a newspaper article, a photograph, a letter, a video or interview recording, etc. 
    entity Source {
        identifiers: [Identifier] ref,
        about: Uri<String> opt,
        mediator: Agent ref opt,
        publisher: Agent ref opt,
        authors: [Agent] ref opt,
        rights: Uri<String> opt,
        repository: Agent ref opt,
        created: Date ref opt,
        modified: Date ref opt,
        published: Date ref opt,
        titles: [TextValue] ref opt,
        descriptions: [TextValue] ref opt,
        artifact: Artifact ref opt,
        component_of: Source ref opt
    }

    // qualifiers

    type Qualifer {
        RegionQualifier {
            CharacterRegion = [start: usize, end: usize],
            RectangleRegion = [point1: (usize, usize), point2: (usize, usize)],
            TimeRegion = [start: usize, end: usize],
            PageRegion = [start: usize, end: usize]
        },

        NamePartQualifier {
            Title, Primary, Secondary, Middle, Familiar, Religious, Family, Maiden, Patronymic, Matronymic, Geographic, Occupational, Characteristic, Postnom, Particle, RootName = [value: String]
        }
    }

    // ancestral data structures

    entity Subject {
        conclusion: Conclusion ref flat,
        identifiers: [Identifier] ref,
        /// References to media representations of this subject, such as images, videos, audio recordings, but which are *not* evidence or sources for this subject.
        ///
        /// Each [`Reference`] **must** have its `target` as type [`ReferentType::Artifact`].
        media: [Reference] ref opt,

    }

    /// A conclusion is any information that has been interpreted from an original source.
    entity Conclusion {
        lang: LanguageTag opt,
        confidence: ConfidenceType opt,
        attribution: Attribution ref opt,
        /// A list of citations to the sources supporting this conclusion.
        ///
        /// Each [`Reference`] **must** have its `target` as type [`ReferentType::Source`].
        sources: [Reference] opt ref,
        analyses: [Artifact] ref opt,
        notes: [Note] ref opt
    }

    type Confidence {
        High, Medium, Low
    }

    entity Agent {
        identifiers: [Identifier] ref,
        names: [TextValue] ref opt,
        homepage: Uri<String> opt,
        openid: Uri<String> opt,
        accounts: [OnlineAccount] ref opt,
        emails: [Uri<String>] opt,
        phones: [Uri<String>] opt,
        addresses: [Address] ref opt,
        person: Person ref opt
    }

    // component-level data structures

    /// An edge-node connecting a [`Person`] to a particular [`Event`], describing his role in the event.
    edge EventRole {
        conclusion: Conclusion ref flat,
        r#type: EventRoleType opt,
        details: TextValue ref opt,
        /// The proper title for the role this person played in the event.
        title: TextValue ref opt,
    }

    type EventRole {
        Principal,
        Participant,
        Official,
        Witness
    }

    /// An edge-node connecting a [`Place`] to another [`Place`], describing the type of jurisdiction the second is over the first.
    edge Jurisdiction {
        conclusion: Conclusion ref flat,
        r#type: JurisdictionType opt
    }

    type Jurisdiction {
        Civil,
        Ecclesiastical,
        Judicial,
        Postal
    }

    entity Date {
        original: String opt,
        value: DateRepr
    }

    /// An edge-node connecting a [`Person`] to a [`Group`], describing what role he played in that group.
    edge GroupRole {
        conclusion: Conclusion ref flat,
        r#type: GroupRoleType opt,
        date: Date ref opt,
        details: TextValue ref opt,
        /// The proper title for the role this person played in the group.
        title: TextValue ref opt,
    }

    type GroupRole {}

    entity TextValue {
        lang: LanguageTag opt,
        value: String
    }

    /// A reference to a particular part of a canonical [`Media`] representation via either [`Source`] or [`Artifact`].
    entity Reference {
        target: ReferentType,
        attribution: Attribution ref opt,
        /// The qualification is given to the canonical [`Media`] representation.
        qualifiers: [RegionQualifierType] opt
    }

    type Referent (exhaustive) {
        Source = [Source],
        Artifact = [Artifact]
    }

    /// A reference to a [`Place`] bounded by some [`Date`].
    entity PlaceReference {
        /// The date of applicability for this place.
        ///
        /// For example, a [`Place`] may be under the jurisdiction of a particular diocese for one time period, then under another for a different time period.
        date: Date opt ref,
        place: Place ref
    }

    entity OnlineAccount {
        service_homepage: Uri<String>,
        account_name: String
    }

    /// A single variant of a [`Person`]'s name.
    entity Name {
        conclusion: Conclusion ref flat,
        r#type: NameType,
        date: Date opt,
        name_forms: [NameForm] ref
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

    /// A linguistic-cultural representation of a [`Name`].
    entity NameForm {
        lang: LanguageTag opt,
        full_text: String opt,
        parts: [NamePart] ref opt
    }

    entity NamePart {
        r#type: NamePartType,
        value: String,
        qualifiers: NamePartQualifierType
    }

    type NamePart {
        Prefix, Suffix, Given, Surname
    }

    entity Fact {
        conclusion: Conclusion ref flat,
        date: Date opt ref,
        place: PlaceReference ref opt,
        r#type: FactType
        qualifiers: [FactQualifierType] opt
    }

    type Fact {
        PersonalFact {
            Adoption, AdultChristening, Amnesty, AncestralHall, AncestralPoem, Apprenticeship, Arrest, Award, Baptism, 
            /// This should be understood to be inclusive of bat mitzvah.
            BarMitzvah,
            Birth,
            BirthNotice,
            Blessing,
            Branch,
            Burial,
            Caste,
            Census,
            Christening,
            Circumcision,
            Clan,
            Confirmation,
            Court,
            Cremation,
            Death,
            Education,
            EducationEnrollment,
            Emigration,
            Enslavement,
            Ethnicity,
            Excommunication,
            FirstCommunion,
            Funeral,
            Gender,
            GenerationNumber = [u64],
            Graduation = [Group],
            Heimat,
            Immigration,
            Imprisonment,
            Inquest,
            LandTransaction,
            /// Indicates a language spoken by a [`Person`].
            Language = [LanguageTag],
            MaritalStatus,
            Medical,
            MilitaryAward,
            MilitaryDischarge,
            MilitaryDraftRegistration,
            MilitaryInduction,
            MilitaryService,
            Mission,
            MoveFrom = [Place],
            MoveTo = [Place],
            MultipleBirth,
            NationalId = [String],
            Nationality,
            Naturalization,
            NumberOfChildren = [u64],
            NumbrOfMarriages = [u64],
            Obituary,
            OfficialPosition,
            Occupation,
            Ordination,
            Pardon,
            PhysicalDescription,
            Probate,
            Property,
            Race,
            Religion,
            Residence,
            Retirement,
            Stillbirth,
            TaxAssessment,
            Tribe,
            Will, 
            Visit,
            Yahrzeit
        },

        CoupleFact {
            Annulment,
            CommonLawMarriage,
            CivilUnion,
            Divorce,
            DivorceFiling,
            DomesticPartnership,
            Engagement,
            Marriage,
            MarriageBanns,
            MarriageContract,
            MarriageLicense,
            MarriageNotice,
            NumberOfChildren,
            Separation
        },

        ParentChildFact {
            AdoptiveParent,
            BiologicalParent,
            ChildOrder,
            EnteringHeir,
            ExitingHeir,
            FosterParent,
            GuardianParent,
            StepParent,
            SociologicalParent,
            SurrogateParent
        }
    }

    entity Address {
        city: String opt,
        country: String opt,
        postal_code: String opt,
        province: String opt,
        street: String opt,
        street2: String opt,
        street3: String opt,
        street4: String opt,
        street5: String opt,
        street6: String opt,
    }

    entity Attribution {
        contributor: Agent ref opt,
        modified: Timestamp opt,
        change_message: TextValue ref opt,
        creator: Agent ref opt,
        created: Timestamp opt
    }

    entity Note {
        lang: LanguageTag opt,
        title: String opt,
        text: String,
        attribution: Attribution ref opt,
    }
);