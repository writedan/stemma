/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

pub mod scheme;

use crate::scheme::*;

// Scalar names are plain schema vocabulary, not Rust types, so nothing
// here needs to be imported to back them; `Uri`, `LanguageTag`, `Bytes`,
// and the rest below are simply names the fields further down refer to.

fn main() {
    let cypher = scheme!(
        scalar String = "string"
        scalar Bytes = "bytes"
        scalar Uri = "uri"
        scalar LanguageTag = "bcp47" (display = "language tag")
        scalar DateRepr = "date" (display = "date")
        scalar Timestamp = "epoch"
        scalar u64 = "u64"
        scalar usize = "usize"
        scalar f64 = "f64"
        scalar Point = "point"

        entity Identifier {
            r#type: IdentifierType,
            value: Uri identify generate("uuid")
        }

        type Identifier {
            Primary(default),
            Deprecated,
            External
        }

        /// The description of a genealogical person.
        entity Person {
            subject: Subject identify,
            names: [Name] opt,
            facts: [Fact] opt,
            events: [Event] via EventRole opt,
            roles: [Group] via GroupRole opt
        }

        /// The description of a genealogical relationship from `person1` to `person2`.
        entity Relationship {
            subject: Subject identify,
            r#type: RelationshipType opt,
            person1: Person,
            person2: Person,
            facts: [Fact] opt
        }

        type Relationship {
            AncestorDescendant, Couple, EnslaverOf, GodparentOf, ParentChild
        }

        /// The description of a genealogical event.
        entity Event {
            subject: Subject identify,
            r#type: EventType opt,
            date: Date opt,
            place: Place opt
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

        /// The description of a genealogical place.
        entity Place {
            subject: Subject identify,
            names: [TextValue],
            r#type: PlaceType opt,
            jurisdictions: [PlaceReference] via Jurisdiction opt,
            latitude: f64 opt,
            longitude: f64 opt,
            temporal_description: Date opt,
            spatial_description: Uri opt,
            address: Address opt
        }

        type Place {}

        /// The description of a group or institution.
        entity Group {
            subject: Subject identify,
            names: [TextValue] opt,
            date: Date opt,
            /// The [`Place`]s associated with this group as bounded by time.
            ///
            /// For example, a parish might have had one location for the first X years and another church for the last Y years.
            places: [PlaceReference] opt,
            /// A reference to a containing, parent, or other supervisory body of this group.
            parent: [GroupReference] opt
        }

        /// A reference to a [`Group`] bounded by some [`Date`].
        entity GroupReference {
            conclusion: Conclusion,
            date: Date opt,
            group: Group
        }

        /// A digital representation of an [`Artifact`].
        entity Media {
            identifiers: [Identifier] identify auto,
            lang: LanguageTag opt,
            mime: String,
            /// Within a given [`Artifact`], only one [`Media`] instance, if any, should be marked as [`RepresentationType::Canonical`]. That such marked will be considered the basis of any [`RegionQualiferType`]s or other citations.
            types: [RepresentationType] opt,
            data: Bytes,
            attribution: Attribution opt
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
            identifiers: [Identifier] identify auto,
            titles: [TextValue] opt,
            r#type: ResourceType,
            /// The actual [`Media`] digital encodings of this artifact.
            media: [Media] opt,
            attribution: Attribution opt
        }

        type Resource {
            Collection,
            Record,
            Photograph,
            Document,
            AudioRecording,
            VideoRecording,
            Website,
            Database
        }

        /// An object, record, or other resource identified as evidence for genealogical research.
        ///
        /// A source is the smallest unit of information a researcher can independently cite. For example, it could be an individual birth record, a census entry, a newspaper article, a photograph, a letter, a video or interview recording, etc.
        entity Source {
            identifiers: [Identifier] identify auto,
            about: Uri opt,
            mediator: Agent opt,
            publisher: Agent opt,
            authors: [Agent] opt,
            rights: Uri opt,
            repository: Agent opt,
            created: Date opt,
            modified: Date opt,
            published: Date opt,
            titles: [TextValue] opt,
            descriptions: [TextValue] opt,
            artifact: Artifact opt,
            component_of: Citation opt
        }

        // qualifiers

        type Qualifier {
            RegionQualifier {
                CharacterRegion = [start: usize, end: usize],
                RectangleRegion = [point1: Point, point2: Point],
                TimeRegion = [start: usize, end: usize],
                PageRegion = [start: usize, end: usize]
            },

            NamePartQualifier {
                Title, Primary, Secondary, Middle, Familiar, Religious, Family, Maiden, Patronymic, Matronymic, Geographic, Occupational, Characteristic, Postnom, Particle, RootName = [value: String]
            },

            FactQualifier {
                Age = [value: u64],
                Cause = [value: TextValue],
                Religion = [value: ReligionType],
                Transport = [value: TransportType],
                NonConsensual
            }
        }

        // ancestral data structures

        entity Subject {
            conclusion: Conclusion,
            identifiers: [Identifier] identify auto,
            /// References to media representations of this subject, such as images, videos, audio recordings, but which are *not* evidence or sources for this subject.
            artifacts: [ArtifactReference] opt,

        }

        /// A conclusion is any information that has been interpreted from an original source.
        entity Conclusion {
            lang: LanguageTag opt,
            confidence: ConfidenceType opt,
            attribution: Attribution opt,
            /// A list of citations to the sources supporting this conclusion.
            sources: [Citation] opt,
            analyses: [Artifact] opt,
            notes: [Note] opt
        }

        type Confidence {
            High, Medium, Low
        }

        entity Agent {
            identifiers: [Identifier] identify auto,
            names: [TextValue] opt,
            homepage: Uri opt,
            openid: Uri opt,
            accounts: [OnlineAccount] opt,
            emails: [Uri] opt,
            phones: [Uri] opt,
            addresses: [Address] opt,
            person: Person opt
        }

        // component-level data structures

        /// An edge-node connecting a [`Person`] to a particular [`Event`], describing his role in the event.
        edge EventRole {
            conclusion: Conclusion,
            r#type: EventRoleType opt kind,
            details: TextValue opt,
            /// The proper title for the role this person played in the event.
            title: TextValue opt,
        }

        type EventRole {
            Principal,
            Participant,
            Official,
            Witness
        }

        /// An edge-node connecting a [`Place`] to another [`Place`], describing the type of jurisdiction the second is over the first.
        edge Jurisdiction {
            conclusion: Conclusion,
            r#type: JurisdictionType opt kind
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
            conclusion: Conclusion,
            r#type: GroupRoleType opt kind,
            date: Date opt,
            details: TextValue opt,
            /// The proper title for the role this person played in the group.
            title: TextValue opt,
        }

        type GroupRole {}

        entity TextValue {
            lang: LanguageTag opt,
            value: String
        }

        entity Citation {
            source: Source,
            locator: [Locator] opt,
            attribution: Attribution opt,
            /// The qualification is given to the canonical [`Media`] representation. If there is no attached [`Artifact`] to the source, or no [`Media`] attached to that artifiact marked with [`RepresentationType::Canonical`] then this should be blank.
            qualifiers: [RegionQualifierType] opt
        }

        entity Locator {
            r#type: LocatorType,
            value: TextValue
        }

        type Locator {
            Page,
            Volume,
            Entry,
            Line,
            Sheet,
            Chapter, Paragraph, Column, FrameNumber, Recto, Verso
        }

        entity ArtifactReference {
            target: Artifact opt,
            attribution: Attribution opt,
            /// The qualification is given to the canonical [`Media`] representation.
            qualifiers: [RegionQualifierType] opt
        }

        /// A reference to a [`Place`] bounded by some [`Date`].
        entity PlaceReference {
            /// The date of applicability for this place.
            ///
            /// For example, a [`Place`] may be under the jurisdiction of a particular diocese for one time period, then under another for a different time period.
            date: Date opt,
            place: Place
        }

        entity OnlineAccount {
            service_homepage: Uri,
            account_name: String
        }

        /// A single variant of a [`Person`]'s name.
        entity Name {
            conclusion: Conclusion,
            r#type: NameType opt,
            date: Date opt,
            name_forms: [NameForm]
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
            parts: [NamePart] opt
        }

        entity NamePart {
            r#type: NamePartType,
            value: String,
            qualifiers: [NamePartQualifierType] opt
        }

        type NamePart {
            Prefix, Suffix, Given, Surname
        }

        entity Fact {
            conclusion: Conclusion,
            date: Date opt,
            place: Place opt,
            r#type: FactType,
            qualifiers: [FactQualifierType] opt
        }

        type Fact {
            PersonalFact {
                Adoption,
                AdultChristening,
                Amnesty,
                AncestralHall,
                AncestralPoem = [value: TextValue],
                Apprenticeship = [value: OccupationType],
                Arrest,
                Award = [value: AwardType],
                Baptism,
                /// This should be understood to be inclusive of bat mitzvah.
                BarMitzvah,
                Birth,
                BirthNotice,
                Blessing,
                Branch = [value: BranchType],
                Burial,
                Caste = [value: CasteType],
                Census,
                Christening,
                Circumcision,
                Clan = [value: ClanType],
                Confirmation,
                Court,
                Cremation,
                Death,
                Education,
                EducationEnrollment = [value: Group],
                Emigration,
                Enslavement,
                Ethnicity = [value: EthnicityType],
                Excommunication,
                FirstCommunion,
                Funeral,
                Gender = [value: GenderType],
                GenerationNumber = [value: u64],
                Graduation = [value: Group],
                Heimat,
                Immigration,
                Imprisonment,
                Inquest,
                LandTransaction,
                /// Indicates a language spoken by a [`Person`].
                Language = [value: LanguageTag],
                MaritalStatus = [value: MaritalStatusType],
                Medical = [value: TextValue],
                MilitaryAward = [value: MilitaryAwardType],
                MilitaryDischarge = [value: MilitaryDischargeType],
                MilitaryDraftRegistration,
                MilitaryInduction,
                MilitaryService = [value: MilitaryServiceType],
                Mission = [value: Group],
                MoveFrom,
                MoveTo,
                MultipleBirth = [value: u64],
                NationalId = [value: TextValue],
                Nationality = [value: NationalityType],
                Naturalization = [value: NationalityType],
                NumberOfChildren = [value: u64],
                NumberOfMarriages = [value: u64],
                Obituary,
                OfficialPosition = [value: OfficialPositionType],
                Occupation = [value: OccupationType],
                Ordination = [value: OfficialPositionType],
                Pardon,
                PhysicalDescription = [value: TextValue],
                Probate,
                Property = [value: TextValue],
                Race = [value: RaceType],
                Religion = [value: ReligionType],
                Residence,
                Retirement,
                Stillbirth,
                TaxAssessment,
                Tribe = [value: TribeType],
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
                NumberOfChildren = [value: u64],
                Separation
            },

            ParentChildFact {
                AdoptiveParent,
                BiologicalParent,
                ChildOrder = [value: u64],
                EnteringHeir,
                ExitingHeir,
                FosterParent,
                GuardianParent,
                StepParent,
                SociologicalParent,
                SurrogateParent
            }
        }

        type FactValue {
            Gender {
                Male, Female, Intersex
            },
            MaritalStatus {
                Single, Married, Divorced, Widowed, Separated, DomesticPartnership
            },
            Ethnicity {},
            Nationality {},
            Race {},
            Occupation {},
            Clan {},
            Tribe {},
            Caste {},
            Branch {},
            Award {},
            MilitaryAward {},
            MilitaryDischarge {
                Honorable, Dishonorable, General, Medical
            },
            MilitaryService {},
            OfficialPosition {},
            Transport {},
            Religion {}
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
            contributor: Agent opt,
            modified: Timestamp opt,
            change_message: TextValue opt,
            creator: Agent opt,
            created: Timestamp opt
        }

        entity Note {
            lang: LanguageTag opt,
            title: String opt,
            text: String,
            attribution: Attribution opt,
        }

        trigger PARTICIPANT_IN via EventRole
        trigger MEMBER_OF via GroupRole
        trigger JURISDICTION_OF via Jurisdiction
        trigger RELATIONSHIP on Relationship from person1 to person2 (kind = RelationshipType)
    );

    println!("{}", cypher);
}