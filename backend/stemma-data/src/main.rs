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

fn main() {
    let cypher = scheme!(
        entity Identifier {
            r#type: IdentifierType,
            value: Uri<String>
        }

        type Identifier {
            Primary,
            Deprecated,
            External
        }

        /// The description of a genealogical person.
        entity Person {
            subject: Subject ref inherit,
            names: [Name] ref opt,
            facts: [Fact] ref opt,
            events: [Event] via EventRole opt,
            roles: [Group] via GroupRole opt
        }

        /// The description of a genealogical relationship from `person1` to `person2`.
        entity Relationship {
            subject: Subject ref inherit,
            r#type: RelationshipType opt,
            person1: Person ref,
            person2: Person ref,
            facts: [Fact] ref opt
        }

        type Relationship {
            AncestorDescendant, Couple, EnslaverOf, GodparentOf, ParentChild
        }

        /// The description of a genealogical event.
        entity Event {
            subject: Subject ref inherit,
            r#type: EventType opt,
            date: Date opt,
            place: Place ref opt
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
            subject: Subject ref inherit,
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
            subject: Subject ref inherit,
            names: [TextValue] ref opt,
            date: Date ref opt,
            /// The [`Place`]s associated with this group as bounded by time.
            ///
            /// For example, a parish might have had one location for the first X years and another church for the last Y years.
            places: [PlaceReference] ref opt,
            /// A reference to a containing, parent, or other supervisory body of this group.
            parent: [GroupReference] ref opt
        }

        /// A reference to a [`Group`] bounded by some [`Date`].
        entity GroupReference {
            conclusion: Conclusion ref inherit,
            date: Date opt ref,
            group: Group ref
        }

        /// A digital representation of an [`Artifact`].
        entity Media {
            identifiers: [Identifier] ref,
            lang: LanguageTag opt,
            mime: String,
            /// Within a given [`Artifact`], only one [`Media`] instance, if any, should be marked as [`RepresentationType::Canonical`]. That such marked will be considered the basis of any [`RegionQualiferType`]s or other citations.
            types: [RepresentationType] opt,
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
            component_of: Citation ref opt
        }

        // qualifiers

        type Qualifier {
            RegionQualifier {
                CharacterRegion = [start: usize, end: usize],
                RectangleRegion = [point1: (usize, usize), point2: (usize, usize)],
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
            conclusion: Conclusion ref inherit,
            identifiers: [Identifier] ref,
            /// References to media representations of this subject, such as images, videos, audio recordings, but which are *not* evidence or sources for this subject.
            artifacts: [ArtifactReference] ref opt,

        }

        /// A conclusion is any information that has been interpreted from an original source.
        entity Conclusion {
            lang: LanguageTag opt,
            confidence: ConfidenceType opt,
            attribution: Attribution ref opt,
            /// A list of citations to the sources supporting this conclusion.
            sources: [Citation] opt ref,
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
            conclusion: Conclusion ref inherit,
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
            conclusion: Conclusion ref inherit,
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
            conclusion: Conclusion ref inherit,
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

        entity Citation {
            source: Source ref,
            locator: [Locator] opt ref,
            attribution: Attribution ref opt,
            /// The qualification is given to the canonical [`Media`] representation. If there is no attached [`Artifact`] to the source, or no [`Media`] attached to that artifiact marked with [`RepresentationType::Canonical`] then this should be blank.
            qualifiers: [RegionQualifierType] opt
        }

        entity Locator {
            r#type: LocatorType,
            value: TextValue ref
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
            target: Artifact ref opt,
            attribution: Attribution ref opt,
            /// The qualification is given to the canonical [`Media`] representation.
            qualifiers: [RegionQualifierType] opt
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
            conclusion: Conclusion ref inherit,
            r#type: NameType opt,
            date: Date opt ref,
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
            qualifiers: [NamePartQualifierType] opt
        }

        type NamePart {
            Prefix, Suffix, Given, Surname
        }

        entity Fact {
            conclusion: Conclusion ref inherit,
            date: Date opt ref,
            place: Place ref opt,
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

println!("{}", cypher);
}