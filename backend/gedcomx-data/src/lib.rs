#![recursion_limit="10000"]

use serde::{Serialize, Deserialize, Serializer, Deserializer};
use serde::de::{self, Visitor};
use std::fmt;
use pastey::paste;
use fluent_uri::Uri;
use language_tags::LanguageTag;
use vec1::Vec1;
use gedcomx_date::DateRepr;

/// Represents hierarchial type information which can be serialized.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeDescriptor {
    pub name: String,
    pub display: String,
    pub description: String,
    pub exhaustive: bool,
    pub children: Vec<TypeDescriptor>,
}

/// Implemented for enumerated values to provide access to its type hierarchy.
pub trait HasDescriptor {
    /// Returns the type description for a Rust type.
    fn descriptor() -> TypeDescriptor;
    
    /// Returns the type description for an instance of a Rust type.
    fn get_descriptor(&self) -> TypeDescriptor {
        Self::descriptor()
    }
}

macro_rules! extract_display {
    (display = $val:literal $($rest:tt)*) => { $val };
    ($head:tt $($rest:tt)*) => { extract_display!($($rest)*) };
    () => { "" };
}

macro_rules! extract_description {
    (description = $val:literal $($rest:tt)*) => { $val };
    ($head:tt $($rest:tt)*) => { extract_description!($($rest)*) };
    () => { "" };
}

macro_rules! is_exhaustive {
    (exhaustive $($rest:tt)*) => { true };
    ($head:tt $($rest:tt)*) => { is_exhaustive!($($rest)*) };
    () => { false };
}

macro_rules! types {
    ($root:ident ($($root_meta:tt)*) { $($body:tt)* }) => {
        types_helper!(@gen_children $($body)* );
        types_helper!(@start_collect $root ($($root_meta)*) [] [] [] [] $($body)* );
    };
}

macro_rules! types_helper {
    // ─── Generate nested child enums ───
    (@gen_children $variant:ident ($($meta:tt)*) { $($children:tt)* } $($rest:tt)*) => {
        types!($variant ($($meta)*) { $($children)* });
        types_helper!(@gen_children $($rest)*);
    };

    (@gen_children $variant:ident { $($children:tt)* } $($rest:tt)*) => {
        types!($variant () { $($children)* });
        types_helper!(@gen_children $($rest)*);
    };

    (@gen_children $variant:ident ($($meta:tt)*) $($rest:tt)*) => {
        types_helper!(@gen_children $($rest)*);
    };

    (@gen_children $variant:ident $($rest:tt)*) => {
        types_helper!(@gen_children $($rest)*);
    };

    (@gen_children , $($rest:tt)*) => { types_helper!(@gen_children $($rest)*); };
    (@gen_children ) => {};

    // ─── Start collection by checking if exhaustive ───
    (@start_collect $parent:ident (exhaustive $($parent_meta:tt)*) $($rest:tt)*) => {
        types_helper!(@collect_exhaustive
            [$($rest)*]
            $parent
            (exhaustive $($parent_meta)*)
        );
    };

    (@start_collect $parent:ident ($($parent_meta:tt)*) $($rest:tt)*) => {
        types_helper!(@check_exhaustive_in_rest
            ($($parent_meta)*)
            $parent
            ($($parent_meta)*)
            [$($rest)*]
        );
    };

    // ─── Check remaining tokens for exhaustive ───
    (@check_exhaustive_in_rest (exhaustive $($rest_meta:tt)*) $parent:ident ($($parent_meta:tt)*) [$($rest:tt)*]) => {
        types_helper!(@collect_exhaustive [$($rest)*] $parent ($($parent_meta)*));
    };

    (@check_exhaustive_in_rest ($head:tt $($rest_meta:tt)*) $parent:ident ($($parent_meta:tt)*) [$($rest:tt)*]) => {
        types_helper!(@check_exhaustive_in_rest ($($rest_meta)*) $parent ($($parent_meta)*) [$($rest)*]);
    };

    (@check_exhaustive_in_rest () $parent:ident ($($parent_meta:tt)*) [$($rest:tt)*]) => {
        types_helper!(@collect_non_exhaustive [$($rest)*] $parent ($($parent_meta)*));
    };

    // ─── Extract accumulated data ───
    (@collect_exhaustive [[$($acc_vars:tt)*] [$($acc_descs:tt)*] [$($acc_ser:tt)*] [$($acc_de:tt)*] $($rest:tt)*] $parent:ident ($($parent_meta:tt)*)) => {
        types_helper!(@collect_with_flag
            (true)
            [$($acc_vars)*]
            [$($acc_descs)*]
            [$($acc_ser)*]
            [$($acc_de)*]
            $parent
            ($($parent_meta)*)
            $($rest)*
        );
    };

    (@collect_non_exhaustive [[$($acc_vars:tt)*] [$($acc_descs:tt)*] [$($acc_ser:tt)*] [$($acc_de:tt)*] $($rest:tt)*] $parent:ident ($($parent_meta:tt)*)) => {
        types_helper!(@collect_with_flag
            (false)
            [$($acc_vars)*]
            [$($acc_descs)*]
            [$($acc_ser)*]
            [$($acc_de)*]
            $parent
            ($($parent_meta)*)
            $($rest)*
        );
    };

    // ─── Collector with exhaustive flag (true case) ───
    (@collect_with_flag (true) [$($acc_vars:tt)*] [$($acc_descs:tt)*] [$($acc_ser:tt)*] [$($acc_de:tt)*] $parent:ident ($($parent_meta:tt)*) ) => {
        paste! {
            #[derive(Debug, Clone, Serialize, Deserialize)]
            pub enum [<$parent Type>] {
                $($acc_vars)*
            }

            impl HasDescriptor for [<$parent Type>] {
                fn descriptor() -> TypeDescriptor {
                    TypeDescriptor {
                        name: stringify!($parent).to_string(),
                        display: extract_display!($($parent_meta)*).to_string(),
                        description: extract_description!($($parent_meta)*).to_string(),
                        exhaustive: true,
                        children: vec![
                            $($acc_descs)*
                        ],
                    }
                }
            }
        }
    };

    // ─── Collector with exhaustive flag (false case) ───
    (@collect_with_flag (false) [$($acc_vars:tt)*] [$($acc_descs:tt)*] [$($acc_ser:tt)*] [$($acc_de:tt)*] $parent:ident ($($parent_meta:tt)*) ) => {
        paste! {
            #[derive(Debug, Clone)]
            #[non_exhaustive]
            pub enum [<$parent Type>] {
                $($acc_vars)*
                Other(String),
            }

            impl Serialize for [<$parent Type>] {
                fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
                where
                    S: Serializer,
                {
                    match self {
                        $($acc_ser)*
                        [<$parent Type>]::Other(s) => serializer.serialize_str(s),
                    }
                }
            }

            impl<'de> Deserialize<'de> for [<$parent Type>] {
                fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
                where
                    D: Deserializer<'de>,
                {
                    struct [<$parent TypeVisitor>];

                    impl<'de> Visitor<'de> for [<$parent TypeVisitor>] {
                        type Value = [<$parent Type>];

                        fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                            formatter.write_str(concat!("a string representing ", stringify!($parent)))
                        }

                        fn visit_str<E>(self, value: &str) -> Result<[<$parent Type>], E>
                        where
                            E: de::Error,
                        {
                            match value {
                                $($acc_de)*
                                other => Ok([<$parent Type>]::Other(other.to_string())),
                            }
                        }
                    }

                    deserializer.deserialize_str([<$parent TypeVisitor>])
                }
            }

            impl HasDescriptor for [<$parent Type>] {
                fn descriptor() -> TypeDescriptor {
                    TypeDescriptor {
                        name: stringify!($parent).to_string(),
                        display: extract_display!($($parent_meta)*).to_string(),
                        description: extract_description!($($parent_meta)*).to_string(),
                        exhaustive: false,
                        children: vec![
                            $($acc_descs)*
                        ],
                    }
                }
            }
        }
    };

    // ─── Continue collecting variants ───
    
    // Nested variant with meta and children
    (@collect_with_flag ($exhaustive:tt) [$($acc_vars:tt)*] [$($acc_descs:tt)*] [$($acc_ser:tt)*] [$($acc_de:tt)*] $parent:ident ($($parent_meta:tt)*)
        $variant:ident ($($meta:tt)*) { $($children:tt)* }
        $($rest:tt)*
    ) => {
        paste! {
            types_helper!(@collect_with_flag
                ($exhaustive)
                [
                    $($acc_vars)*
                    $variant([<$variant Type>]),
                ]
                [
                    $($acc_descs)*
                    {
                        let mut __d = [<$variant Type>]::descriptor();
                        __d.name = stringify!($variant).to_string();
                        __d.display = extract_display!($($meta)*).to_string();
                        __d.description = extract_description!($($meta)*).to_string();
                        __d.exhaustive = is_exhaustive!($($meta)*);
                        __d
                    },
                ]
                [
                    $($acc_ser)*
                    [<$parent Type>]::$variant(inner) => inner.serialize(serializer),
                ]
                [
                    $($acc_de)*
                ]
                $parent ($($parent_meta)*)
                $($rest)*
            );
        }
    };

    // Nested variant with only children
    (@collect_with_flag ($exhaustive:tt) [$($acc_vars:tt)*] [$($acc_descs:tt)*] [$($acc_ser:tt)*] [$($acc_de:tt)*] $parent:ident ($($parent_meta:tt)*)
        $variant:ident { $($children:tt)* }
        $($rest:tt)*
    ) => {
        paste! {
            types_helper!(@collect_with_flag
                ($exhaustive)
                [
                    $($acc_vars)*
                    $variant([<$variant Type>]),
                ]
                [
                    $($acc_descs)*
                    [<$variant Type>]::descriptor(),
                ]
                [
                    $($acc_ser)*
                    [<$parent Type>]::$variant(inner) => inner.serialize(serializer),
                ]
                [
                    $($acc_de)*
                ]
                $parent ($($parent_meta)*)
                $($rest)*
            );
        }
    };

    // Leaf variant with meta
    (@collect_with_flag ($exhaustive:tt) [$($acc_vars:tt)*] [$($acc_descs:tt)*] [$($acc_ser:tt)*] [$($acc_de:tt)*] $parent:ident ($($parent_meta:tt)*)
        $variant:ident ($($meta:tt)*)
        $($rest:tt)*
    ) => {
        paste! {
            types_helper!(@collect_with_flag
                ($exhaustive)
                [
                    $($acc_vars)*
                    $variant,
                ]
                [
                    $($acc_descs)*
                    TypeDescriptor {
                        name: stringify!($variant).to_string(),
                        display: extract_display!($($meta)*).to_string(),
                        description: extract_description!($($meta)*).to_string(),
                        exhaustive: is_exhaustive!($($meta)*),
                        children: vec![],
                    },
                ]
                [
                    $($acc_ser)*
                    [<$parent Type>]::$variant => serializer.serialize_str(stringify!($variant)),
                ]
                [
                    $($acc_de)*
                    stringify!($variant) => Ok([<$parent Type>]::$variant),
                ]
                $parent ($($parent_meta)*)
                $($rest)*
            );
        }
    };

    // Leaf variant empty
    (@collect_with_flag ($exhaustive:tt) [$($acc_vars:tt)*] [$($acc_descs:tt)*] [$($acc_ser:tt)*] [$($acc_de:tt)*] $parent:ident ($($parent_meta:tt)*)
        $variant:ident
        $($rest:tt)*
    ) => {
        paste! {
            types_helper!(@collect_with_flag
                ($exhaustive)
                [
                    $($acc_vars)*
                    $variant,
                ]
                [
                    $($acc_descs)*
                    TypeDescriptor {
                        name: stringify!($variant).to_string(),
                        display: "".to_string(),
                        description: "".to_string(),
                        exhaustive: false,
                        children: vec![],
                    },
                ]
                [
                    $($acc_ser)*
                    [<$parent Type>]::$variant => serializer.serialize_str(stringify!($variant)),
                ]
                [
                    $($acc_de)*
                    stringify!($variant) => Ok([<$parent Type>]::$variant),
                ]
                $parent ($($parent_meta)*)
                $($rest)*
            );
        }
    };

    // Skip comma
    (@collect_with_flag ($exhaustive:tt) [$($acc_vars:tt)*] [$($acc_descs:tt)*] [$($acc_ser:tt)*] [$($acc_de:tt)*] $parent:ident ($($parent_meta:tt)*)
        ,
        $($rest:tt)*
    ) => {
        types_helper!(@collect_with_flag ($exhaustive) [$($acc_vars)*] [$($acc_descs)*] [$($acc_ser)*] [$($acc_de)*] $parent ($($parent_meta)*) $($rest)* );
    };
}

types!(
    Identifier (display = "Identifier", description = "Enumerated values of an [`Identifier`].") {
        Primary (description = "A primary identifier for a genealogical resource."),
        Authority (description = "An external identifier for a resource in a system."),
        Deprecated (description = "An identifier which has been replaced but remains valid for a genealogical resource.")
    }
);

/// Represents the identifier of a genealogical resource.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Identifier {
    pub r#type: IdentifierType,
    pub value: Uri<String>
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct TextValue {
    pub lang: Option<LanguageTag>,
    pub value: String,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Qualifier {
    pub name: String,
    pub value: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct OnlineAccount {
    pub service_homepage: Uri<String>,
    pub account_name: String,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Address {
    pub value: Option<String>,
    pub city: Option<String>,
    pub country: Option<String>,
    pub postal_code: Option<String>,
    pub state_or_province: Option<String>,
    pub street: Option<String>,
    pub street2: Option<String>,
    pub street3: Option<String>,
    pub street4: Option<String>,
    pub street5: Option<String>,
    pub street6: Option<String>,
}

types!(
    Gender (display = "Gender", description = "Enumerated values of [`Gender`].") {
        Male,
        Female,
        Intersex,
        Unknown
    }
);

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Gender {
    pub r#type: GenderType,
    pub conclusion: Box<Conclusion>,
}

types!(
    Name (display = "Name", description = "Enumerated values of [`Name`].") {
        BirthName,
        MarriedName,
        AlsoKnownAs,
        Nickname,
        AdoptiveName,
        FormalName,
        ReligiousName
    }
);

types!(
    NamePart (display = "Name Part") {
        Prefix,
        Suffix,
        Given,
        Surname
    }
);

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct NamePart {
    pub r#type: Option<NamePartType>,
    pub value: String,
    pub qualifiers: Vec<Qualifier>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct NameForm {
    pub lang: Option<LanguageTag>,
    pub full_text: Option<String>,
    pub parts: Vec<NamePart>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Name {
    pub r#type: Option<NameType>,
    pub name_forms: Vec1<NameForm>,
    pub date: Option<Date>,
    #[serde(flatten)]
    pub conclusion: Conclusion,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PlaceDescription {
    pub names: Vec1<TextValue>,
    pub r#type: Option<String>,
    pub place: Option<Uri<String>>,
    pub jurisdiction: Option<Box<PlaceDescription>>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub temporal_description: Option<Date>,
    pub spatial_description: Option<Uri<String>>,
    #[serde(flatten)]
    pub subject: Subject,
}

types!(
    Fact (display = "Fact Types") {
        PersonFact (display = "Personal Fact Types") {
            Adoption,
            AdultChristening (display = "Adult Christening"),
            Amnesty,
            AncestralHall (display = "Ancestral Hall"),
            AncestralPoem (display = "Ancestral Poem"),
            Apprenticeship,
            Arrest,
            Award,
            Baptism,
            BarMitzvah (display = "Bar Mitzvah"),
            BatMitzvah (display = "Bat Mitzvah"),
            Birth,
            BirthNotice (display = "Birth Notice"),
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
            EducationEnrollment (display = "Education Enrollment"),
            Emigration,
            Enslavement,
            Ethnicity,
            Excommunication,
            FirstCommunion (display = "First Communion"),
            Funeral,
            GenderChange (display = "Gender Change"),
            GenerationNumber (display = "Generation Number"),
            Graduation,
            Heimat,
            Immigration,
            Imprisonment,
            Inquest,
            LandTranscation (display = "Land Transaction"),
            Language,
            Living (description = "The manner in which one \"earns his living\""),
            MaritalStatus (display = "Marital Status"),
            Medical,
            MilitaryAward (display = "Military Award"),
            MilitaryDischarge (display = "Military Discharge"),
            MilitaryDraftRegistration (display = "Military Draft Registration"),
            MilitaryInduction (display = "Military Induction"),
            MilitaryService (display = "Military Service"),
            Mission,
            MoveFrom (display = "Move From"),
            MoveTo (display = "Move To"),
            MultipleBirth (display = "Multiple Birth", description = "Denotes this person was a twin, triple, etc."),
            NationalId (display = "National ID", description = "For example, a Social Security Number."),
            Nationality,
            Naturalization,
            NumberOfChildren (display = "Number of Children"),
            NumberOfMarriages (display = "Number of Marriages"),
            Obituary,
            OfficialPosition (display = "Official Position"),
            Occupation,
            Ordination,
            Pardon,
            PhysicalDescription (display = "Physical Description"),
            Probate,
            Property,
            Race,
            Religion,
            Residence,
            Retirement,
            Stillbirth,
            TaxAssessment (display = "Tax Assessment"),
            Tribe,
            Will,
            Visit,
            Yahrzeit
        },
        RelationshipFact (display = "Relationship Fact Types") {
            CoupleFact (display = "Couple Fact Types") {
                Annulment,
                CommonLawMarriage (display = "Common Law Marriage"),
                CivilUnion (display = "Civil Union"),
                Divorce,
                DivorceFiling (display = "Divorce Filing"),
                DomesticPartnership (display = "Domestic Partnership"),
                Engagement,
                Marriage,
                MarriageBanns (display = "Marriage Banns"),
                MarriageContract (display = "Marriage Contract"),
                MarriageLicense (display = "Marriage License"),
                MarriageNotice (display = "Marriage Notice"),
                Separation
            },
            ParentChildFact (display = "Parent-Child Fact Types") {
                AdoptiveParent (display = "Adoptive Parent"),
                BiologicalParent (display = "Biological Parent"),
                ChildOrder (display = "Child Order", description = "The number child this is for the parent."),
                EnteringHeir (display = "Entering Heir"),
                ExitingHeir (display = "Exiting Heir"),
                FosterParent (display = "Foster Parent"),
                GuardianParent (display = "Guardian Parent"),
                StepParent (display = "Step-parent"),
                SociologicalParent (display = "Sociological Parent"),
                SurrogateParent (display = "Surrogate Parent")
            }
        }
    }
);

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Fact<T> {
    pub r#type: T,
    pub date: Option<Date>,
    pub place: Option<PlaceReference>,
    pub value: Option<String>,
    pub qualifiers: Vec<Qualifier>,
    #[serde(flatten)]
    pub conclusion: Conclusion,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub private: Option<bool>,
    pub sex: Option<Gender>,
    pub names: Vec<Name>,
    pub facts: Vec<Fact<PersonFactType>>,
    pub subject: Box<Subject>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Agent {
    pub id: Option<String>,
    pub identifiers: Vec1<Identifier>,
    pub names: Vec<TextValue>,
    pub homepage: Option<Uri<String>>,
    pub openid: Option<Uri<String>>,
    pub accounts: Vec<OnlineAccount>,
    pub emails: Vec<Uri<String>>,
    pub phones: Vec<Uri<String>>,
    pub addresses: Vec<Address>,
    pub person: Option<Box<Person>>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Date {
    pub original: Option<String>,
    pub formal: Option<DateRepr>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Conclusion {
    pub id: Option<String>,
    pub lang: Option<LanguageTag>,
    pub sources: Vec<SourceReference>,
    pub analysis: Option<Box<Document>>,
    pub notes: Vec<Note>,
    pub confidence: Option<ConfidenceType>,
    pub attribution: Option<Attribution>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SourceReference {
    pub description: Box<SourceDescription>,
    pub attribution: Option<Attribution>,
    pub qualifiers: Vec<Qualifier>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SourceDescription {
    pub id: Option<String>,
    pub resource_type: Option<ResourceType>,
    pub citations: Vec1<SourceCitation>,
    pub media_type: Option<String>,
    pub about: Option<Uri<String>>,
    pub mediator: Option<Agent>,
    pub publisher: Option<Agent>,
    pub authors: Vec<Agent>,
    pub sources: Vec<SourceReference>,
    pub analysis: Option<Document>,
    pub component_of: Option<SourceReference>,
    pub titles: Vec<TextValue>,
    pub notes: Vec<Note>,
    pub attribution: Option<Attribution>,
    pub rights: Vec<Uri<String>>,
    pub coverage: Option<Coverage>,
    pub descriptions: Vec<TextValue>,
    pub identifiers: Vec1<Identifier>,
    pub created: Option<isize>,
    pub modified: Option<isize>,
    pub published: Option<isize>,
    pub repository: Option<Agent>,
}

types!(
    Resource (display = "Resource Types") {
        Collection,
        PhysicalArtifact (display = "Physical Artifact"),
        DigitalArtifact (display = "Digital Artifact")
    }
);

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SourceCitation {
    pub lang: Option<LanguageTag>,
    pub value: String,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    #[serde(flatten)]
    pub conclusion: Conclusion,
    pub r#type: Option<DocumentType>,
    pub extracted: Option<bool>,
    pub text_type: Option<String>,
    pub text: String,
    pub attribution: Option<Attribution>,
}

types!(
    Document (display = "Document Types") {
        Abstract,
        Transcription,
        Translation,
        Analysis
    }
);

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub lang: Option<LanguageTag>,
    pub subject: Option<String>,
    pub text: String,
    pub attribution: Option<Attribution>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Attribution {
    pub contributor: Option<Agent>,
    pub modified: Option<isize>,
    pub change_message: Option<String>,
    pub creator: Option<Agent>,
    pub created: Option<isize>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Coverage {
    pub spatial: Option<PlaceReference>,
    pub temporal: Option<Date>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PlaceReference {
    pub original: Option<String>,
    pub description: Option<PlaceDescription>,
}

types!(
    Confidence () {
        High,
        Medium,
        Low
    }
);

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Subject {
    pub conclusion: Box<Conclusion>,
    pub extracted: Option<bool>,
    pub evidence: Vec<EvidenceReference>,
    pub media: Vec<SourceReference>,
    pub identifiers: Vec1<Identifier>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceReference {
    #[serde(flatten)]
    pub resource: Subject,
    pub attribution: Option<Attribution>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Relationship {
    pub r#type: RelationshipType,
    pub inferred: Option<bool>,
    pub person1: Person,
    pub person2: Person,
    pub facts: Vec<Fact<RelationshipFactType>>,
    #[serde(flatten)]
    pub subject: Subject,
}

types!(
    Relationship (display = "Relationship Types") {
        AncestorDescendent (display = "Ancestor/Descendent"),
        Couple,
        EnslavedBy (display = "Enslaved by"),
        Godparent (display = "Godparent of"),
        ParentChild (display = "Parent/Child")
    }
);

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    #[serde(flatten)]
    pub subject: Subject,
    pub r#type: Option<EventType>,
    pub date: Option<Date>,
    pub place: Option<PlaceReference>,
    pub roles: Vec<EventRole>,
}

types!(
    Event (display = "Event Types") {
        Adoption,
        AdultChristening (display = "Adult Christening"),
        Annulment,
        Baptism,
        BarMitzvah (display = "Bar Mitzvah"),
        BatMitzvah (display = "Bat Mitzvah"),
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
        LandTranscation (display = "Land Transaction"),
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
);

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct EventRole {
    #[serde(flatten)]
    pub conclusion: Conclusion,
    pub person: Person,
    pub r#type: Option<RoleType>,
    pub details: Option<String>,
}

types!(
    Role (display = "Event Role Types") {
        Principal,
        Participant,
        Official,
        Witness
    }
);

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    #[serde(flatten)]
    pub subject: Subject,
    pub names: Vec1<TextValue>,
    pub date: Option<Date>,
    pub place: Option<PlaceReference>,
    pub roles: Vec<GroupRole>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct GroupRole {
    #[serde(flatten)]
    pub conclusion: Conclusion,
    pub person: Person,
    pub r#type: Option<GroupRoleType>,
    pub date: Option<Date>,
    pub details: Option<String>,
}

types!(
    GroupRole (display = "Group Role Types") {}
);