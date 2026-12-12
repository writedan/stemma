/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The `scheme!` DSL and the core GEDCOM-X-derived schema.

pub mod scheme;

pub const CORE_PLUGIN: &str = "core";

pub fn core_schema_cypher() -> &'static str {
    scheme!("core";
        scalar String = "string"
        scalar Bytes = "bytes"
        scalar Uri = "uri"
        scalar LanguageTag = "bcp47" (display = "language tag")
        scalar DateRepr = "stemma-date" (display = "date")
        scalar Timestamp = "epoch"
        scalar u64 = "u64"
        scalar usize = "usize"
        scalar f64 = "f64"
        scalar Point = "point"

        /// A unique identifier of a genealogical resource.
        entity Identifier {
            r#type: IdentifierType,
            value: Uri identify generate("uuid")
        }

        type Identifier (display = "Identifier Type") {
            /// The primary identifier for a resource.
            Primary(default),
            /// A deprecated identifier for a resource.
            ///
            /// For example, if two genealogical entities are merged together, one identifier is kept as primary and the other is kept as deprecated. Thus references to the old entities are still valid pointing to the new entity.
            Deprecated,
            /// An external identifier for a resource.
            External
        }

        /// The description of a genealogical person.
        entity Person {
            subject: Subject identify,
            names: [Name] opt,
            facts: [Fact] opt,
            events: [Event ref] via EventRole opt,
            roles: [Group ref] via GroupRole opt
        }

        /// The description of a genealogical relationship from `person1` to `person2`.
        entity Relationship {
            subject: Subject identify,
            r#type: RelationshipType opt,
            person1: Person ref,
            person2: Person ref,
            facts: [Fact] opt
        }

        type Relationship (display = "Relationship Type") {
            AncestorDescendant (display = "Ancestor-Descendant"), 
            Couple,
            EnslaverOf (display = "Enslaved by"),
            GodparentOf (display = "Godparent of"),
            ParentChild (display = "Parent of")
        }

        /// The description of a genealogical event.
        ///
        /// An event is distinguished from a fact. An event is an occurence at a certain point in time, at a particular location, with defined participants. A fact, however, is an item of data which is asserted to be true about a genealogical entity.
        entity Event {
            subject: Subject identify,
            r#type: EventType opt,
            date: Date opt,
            place: Place opt ref
        }

        type Event (display = "Event Type") {
            Adoption,
            AdultChristening (display = "Adult Christening"),
            Annulment,
            Baptism,
            /// This should be understood as inclusive of a bat mitzvah.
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
            DivorceFiling (display = "Divorce Filing"),
            Education,
            Engagement,
            Emigration,
            Excommunication,
            FirstCommunion (display = "First Communion"),
            Funeral,
            Immigration,
            LandTransaction (display = "Land Transaction"),
            Marriage,
            MilitaryAward (display = "Military Award"),
            MilitaryDischarge (display = "Military Discharge"),
            Mission,
            MoveFrom (display = "Move From"),
            MoveTo (display = "Move To"),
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
            /// The time period for which this place is valid.
            temporal_description: Date opt,
            /// A reference to the geospatial description of this place.
            ///
            /// This should resolve to a comprehensible data format, such as a KML document.
            spatial_description: Uri opt,
            address: Address opt
        }

        type Place (display = "Place Type") {}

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
            group: Group ref
        }

        /// A digital representation of an [`Artifact`].
        entity Media {
            lang: LanguageTag opt,
            mime: String,
            types: [RepresentationType] opt,
            data: Bytes,
            attribution: Attribution opt
        }

        type Representation (display = "Media Representation Type") {
            /// A scan, photo, audio recording, etc.
            SourceCapture (display = "Source Capture"),
            Transcription,
            Translation,
            Abstract,
        }

        /// A distinct physical or digital object existing in the world, which may have digital representations.
        entity Artifact {
            identifiers: [Identifier] identify auto,
            titles: [TextValue] opt,
            r#type: ResourceType,
            /// The actual [`Media`] digital encodings of this artifact.
            ///
            /// A [`Media`] is a weak entity of its owning `Artifact`: it is never created,
            /// looked up, or referenced independently of the `Artifact.media` list it lives
            /// in (see [`MediaReference.target`] and [`ArtifactReference.media`], both of
            /// which are restricted with `within` to this very field).
            media: [Media] opt,
            attribution: Attribution opt
        }

        type Resource (display = "Resource Type") {
            Collection,
            Record,
            Photograph,
            Document,
            AudioRecording (display = "Audio Recording"),
            VideoRecording (display = "Video Recording"),
            Website,
            Database
        }

        /// An object, record, or other resource identified as evidence for genealogical research.
        ///
        /// A source is the smallest unit of information a researcher can independently cite. For example, it could be an individual birth record, a census entry, a newspaper article, a photograph, a letter, a video or interview recording, etc.
        entity Source {
            identifiers: [Identifier] identify auto,
            about: Uri opt,
            mediator: Agent opt ref,
            publisher: Agent opt ref,
            authors: [Agent ref] opt,
            rights: Uri opt,
            repository: Agent opt ref,
            created: Date opt,
            modified: Date opt,
            published: Date opt,
            titles: [TextValue] opt,
            descriptions: [TextValue] opt,
            /// The [`Artifact`]s cited as evidence, each optionally pinned to one specific
            /// [`Media`] representation (and a region within it) by way of an
            /// [`ArtifactReference`].
            artifacts: [ArtifactReference] opt,
            component_of: Source ref opt
        }

        type Qualifier (display = "Qualifier Type") {
            RegionQualifier (display = "Region Qualifier Type") {
                /// A selection of characters in a text document.
                CharacterRegion = [start: usize, end: usize] (display = "Character Region Qualifier"),
                /// A spatial selection measured in pixels, for example in a digitized photograph.
                RectangleRegion = [point1: Point, point2: Point] (display = "Rectangle Region Qualifier"),
                /// A selection of time measured in miliseconds of an audio recording.
                TimeRegion = [start: usize, end: usize] (display = "Time Region Qualifier"),
                /// A selection of pages in a paginated document.
                PageRegion = [start: usize, end: usize] (display = "Page Region Qualifier")
            },

            NamePartQualifier (display = "Name Part Qualifier Type") {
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
                RootName = [value: String]
            },

            FactQualifier (display = "Fact Qualifier Type") {
                /// The age of a person at the time of the fact.
                Age = [value: u64],
                /// The cause of the fact.
                Cause = [value: FactCauseType],
                /// The religion associated with the fact.
                Religion = [value: ReligionType],
                /// The means of transport used with the fact.
                Transport = [value: TransportType],
                /// A flag that the fact occurred non-consensually.
                NonConsensual (display = "Non-consensual")
            }
        }

        entity Subject {
            conclusion: Conclusion,
            identifiers: [Identifier] identify auto,
            /// References to media representations of this subject, such as images, videos, audio recordings, but which are *not* evidence or sources for this subject.
            artifacts: [MediaReference] opt,

        }

        /// A conclusion is any information that has been interpreted from an original source.
        entity Conclusion {
            lang: LanguageTag opt,
            confidence: ConfidenceType opt,
            attribution: Attribution opt,
            /// A list of citations to the sources supporting this conclusion.
            sources: [Citation] opt,
            analyses: [Artifact ref] opt,
            notes: [Note] opt
        }

        type Confidence (display = "Confidence") {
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
            person: Person opt ref
        }

        /// An edge-node connecting a [`Person`] to a particular [`Event`], describing his role in the event.
        edge EventRole {
            conclusion: Conclusion,
            r#type: EventRoleType opt kind,
            details: TextValue opt,
            /// The proper title for the role this person played in the event.
            title: TextValue opt,
        }

        type EventRole (display = "Event Role Type") {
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

        type Jurisdiction (display = "Jurisdiction Type") {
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

        type GroupRole (display = "Group Role Type") {}

        entity TextValue {
            lang: LanguageTag opt,
            value: String
        }

        entity Citation {
            source: Source ref,
            locator: [Locator] opt,
            attribution: Attribution opt,
        }

        entity Locator {
            r#type: LocatorType,
            value: TextValue
        }

        type Locator (display = "Location Type") {
            Page,
            Volume,
            Entry,
            Line,
            Sheet,
            Chapter, 
            Paragraph, 
            Column, 
            FrameNumber (display = "Frame Number"), 
            Recto, 
            Verso
        }

        /// A reference to one [`Media`] representation, optionally addressing a region
        /// within it. `target` is restricted with `within Artifact.media`: it may only
        /// ever be resolved against a `Media` already present in some `Artifact`'s own
        /// `media` list, never minted fresh here, since a `Media` is owned by its
        /// `Artifact` and has no standing of its own to be created independently. Since
        /// `within Artifact.media` leaves *which* `Artifact` open, `artifact` recovers it
        /// by walking back from `target`.
        entity MediaReference (display = "Media Reference") {
            target: Media ref within Artifact.media,
            /// The artifact that `target` is a digital representation of.
            artifact: Artifact opt derive(target, inverse Artifact.media),
            attribution: Attribution opt,
            qualifiers: [RegionQualifierType] opt
        }

        /// A reference to an [`Artifact`] cited by a [`Source`], optionally pinned to one
        /// specific digital [`Media`] representation of it so that `qualifiers` can
        /// address a region within that representation. Unlike [`MediaReference`], the
        /// owning `Artifact` is supplied directly rather than derived: `media` is
        /// restricted with `within artifact.media`, meaning it may only be resolved
        /// against a `Media` already present in *this citation's own* `artifact`.
        entity ArtifactReference (display = "Artifact Reference") {
            /// The artifact being cited.
            artifact: Artifact ref,
            /// The specific representation of `artifact` this citation points into, if
            /// any. Left unset when the citation is to the artifact as a whole, rather
            /// than to one particular representation of it.
            media: Media opt ref within artifact.media,
            attribution: Attribution opt,
            qualifiers: [RegionQualifierType] opt
        }

        /// A reference to a [`Place`] bounded by some [`Date`].
        entity PlaceReference (display = "Place Reference") {
            /// The date of applicability for this place.
            ///
            /// For example, a [`Place`] may be under the jurisdiction of a particular diocese for one time period, then under another for a different time period.
            date: Date opt,
            place: Place ref
        }

        entity OnlineAccount (display = "Online Account") {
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

        type Name (display = "Name Type") {
            BirthName (display = "Birth Name"),
            MarriedName (display = "Married Name"),
            AlsoKnownAs (display = "Also known as"),
            Nickname,
            AdoptiveName (display = "Adoptive Name"),
            FormalName (display = "Formal Name"),
            ReligiousName (display = "Religious Name")
        }

        /// A linguistic-cultural representation of a [`Name`].
        entity NameForm (display = "Name Form") {
            lang: LanguageTag opt,
            full_text: String opt ,
            parts: [NamePart] opt
        }

        entity NamePart (display = "Name Part") {
            r#type: NamePartType,
            value: String,
            qualifiers: [NamePartQualifierType] opt
        }

        type NamePart (display = "Name Part Type") {
            Prefix, Suffix, Given, Surname
        }

        entity Fact {
            conclusion: Conclusion,
            date: Date opt,
            place: Place opt ref,
            r#type: FactType,
            qualifiers: [FactQualifierType] opt
        }

        type Fact (display = "Fact Type") {
            PersonalFact (display = "Personal Fact Type") {
                Adoption,
                AdultChristening (display = "Adult Christening"),
                Amnesty,
                AncestralHall (display = "Ancestral Hall"),
                AncestralPoem = [value: TextValue] (display = "Ancestral Poem"),
                Apprenticeship = [value: OccupationType],
                Arrest,
                Award = [value: AwardType],
                Baptism,
                /// This should be understood to be inclusive of bat mitzvah.
                BarMitzvah (display = "Bar Mitzvah"),
                Birth,
                BirthNotice (display = "Birth Notice"),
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
                EducationEnrollment = [value: Group ref] (display = "Educational Enrollment"),
                Emigration,
                Enslavement,
                Ethnicity = [value: EthnicityType],
                Excommunication,
                FirstCommunion (display = "First Communion"),
                Funeral,
                Gender = [value: GenderType],
                GenerationNumber = [value: u64] (display = "Generational Number"),
                Graduation = [value: Group ref],
                Heimat,
                Immigration,
                Imprisonment,
                Inquest,
                LandTransaction (display = "Land Transaction"),
                Language = [value: LanguageTag] (display = "Language Spoken"),
                MaritalStatus = [value: MaritalStatusType] (display = "Marital Status"),
                Medical = [value: TextValue],
                MilitaryAward = [value: MilitaryAwardType] (display = "Military Award"),
                MilitaryDischarge = [value: MilitaryDischargeType] (display = "Military Discharge"),
                MilitaryDraftRegistration (display = "Military Draft Registration"),
                MilitaryInduction (display = "Military Induction"),
                MilitaryService = [value: MilitaryServiceType] (display = "Military Service"),
                Mission = [value: Group ref],
                MoveFrom (display = "Move from"),
                MoveTo (display = "Move to"),
                /// Indicates that this person was born as a set (eg, twins, triplets, etc)
                MultipleBirth = [value: u64] (display = "Multiple Birth"),
                /// Any form of national identification, eg a  Social Security Number.
                NationalId = [value: TextValue] (display = "National ID"),
                Nationality = [value: NationalityType],
                Naturalization = [value: NationalityType],
                /// How many children this person gave birth to or fathered.
                NumberOfChildren = [value: u64] (display = "Number of Children"),
                NumberOfMarriages = [value: u64] (display = "Number of Marriages"),
                Obituary,
                OfficialPosition = [value: OfficialPositionType] (display = "Official Position"),
                Occupation = [value: OccupationType],
                Ordination = [value: OfficialPositionType],
                Pardon,
                PhysicalDescription = [value: TextValue] (display = "Physical Description"),
                Probate,
                Property = [value: TextValue],
                Race = [value: RaceType],
                Religion = [value: ReligionType],
                Residence,
                Retirement,
                Stillbirth,
                TaxAssessment (display = "Tax Assessment"),
                Tribe = [value: TribeType],
                Will,
                Visit,
                Yahrzeit
            },

            CoupleFact (display = "Couple Fact Type") {
                Annulment,
                CommonLawMarriage (display = "Common-law Marriage"),
                CivilUnion (display = "Civil Union"),
                Divorce,
                DivorceFiling (display = "Divorce Filing"),
                DomesticPartnership (display = "Domestic Partnership"),
                Engagement,
                Marriage,
                MarriageBanns (display = "Marriage Banns"),
                MarriageContract = [value: TextValue] (display = "Marriage Contract"),
                MarriageLicense (display = "Marriage License"),
                MarriageNotice (display = "Marriage Notice"),
                /// How many children this couple had.
                NumberOfChildren = [value: u64] (display = "Number of Children"),
                Separation
            },

            ParentChildFact (display = "Parent/Child Fact Type") {
                AdoptiveParent (display = "Adoptive Parent"),
                BiologicalParent (default, display = "Biological Parent"),
                /// What number child this was born to the parent.
                ChildOrder = [value: u64] (display = "Child Order"),
                /// An entering heir is received from another parent as an "exiting heir" for designation of inheritance.
                EnteringHeir (display = "Entering Heir"),
                /// An exiting heir is given as an "entering heir" to another parent for designation of inheritance.
                ExitingHeir (display = "Exiting Heir"),
                FosterParent (display = "Foster Parent"),
                GuardianParent (display = "Guardian"),
                StepParent (display = "Step-parent"),
                /// Indicates a sociological relationship between a parent and child which is not biological or legal.
                SociologicalParent (display = "Sociological/Generic Parent"),
                SurrogateParent (display = "Surrogate Parent")
            }
        }

        type FactValue (display = "Fact Value Type") {
            Gender {
                Male, Female, Intersex
            },
            MaritalStatus (display = "Marital Status") {
                Single, Married, Divorced, Widowed, Separated, DomesticPartnership (display = "Domestic Partnership")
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
            MilitaryAward (display = "Military Award") {},
            MilitaryDischarge (display = "Military Discharge") {
                Honorable, Dishonorable, General, Medical
            },
            MilitaryService (display = "Military Service") {},
            OfficialPosition (display = "Official Position") {},
            Transport {},
            Religion {},
            FactCause (display = "Fact Cause") {}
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
            contributor: Agent opt ref,
            modified: Timestamp opt,
            change_message: TextValue opt,
            creator: Agent opt ref,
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
    )
}