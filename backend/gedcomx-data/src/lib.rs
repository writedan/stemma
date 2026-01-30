pub /*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/
use fluent_uri::Uri;
use language_tags::LanguageTag;
use serde::{Deserialize, Serialize};
use vec1::Vec1;

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Identifier {
    pub r#type: Option<IdentifierType>,
    pub value: Uri<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum IdentifierType {
    Primary,
    Authority,
    Deprecated,
    Other(String),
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

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum GenderType {
    Male,
    Female,
    Intersex,
    Unknown,
    Other(String),
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Gender {
    pub r#type: GenderType,
    pub conclusion: Box<Conclusion>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum NameType {
    BirthName,
    MarriedName,
    AlsoKnownAs,
    Nickname,
    AdoptiveName,
    FormalName,
    ReligiousName,
    Other(String),
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum NamePartType {
    Prefix,
    Suffix,
    Given,
    Surname,
}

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

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum FactType {
    // PERSON FACT TYPES
    Adoption,
    AdultChristening,
    Amnesty,
    AncestralHall,
    AncestralPoem,
    Apprenticeship,
    Arrest,
    Award,
    Baptism,
    BarMitvzah,
    BatMitzzah,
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
    GenderChange,
    GenerationNumber,
    Graduation,
    Heimat,
    Immigration,
    Imprisonment,
    Inquest,
    LandTransaction,
    Language,
    Living,
    MaritalStatus,
    Medical,
    MilitaryAward,
    MilitaryDischarge,
    MilitaryDraftRegistration,
    MilitaryInduction,
    MilitaryService,
    Mission,
    MoveFrom,
    MoveTo,
    MultipleBirth,
    NationalId,
    Nationality,
    Naturalization,
    /// Number of Children may also apply to a couple relationship.
    NumberOfChildren,
    NumberOfMarriages,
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
    Yahrzeit,
    // COUPLE RELATIONSHIP FACT TYPES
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
    Separation,
    // PARENT-CHILD RELATIONSHIP FACT TYPES
    AdoptiveParent,
    BiologicalParent,
    ChildOrder,
    EnteringHeir,
    ExitingHeir,
    FosterParent,
    GuardianParent,
    StepParent,
    SociologicalParent,
    SurrogateParent,
    // UNIVERSAL
    Other(String),
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Fact {
    pub r#type: FactType,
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
    pub facts: Vec<Fact>,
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
    pub formal: Option<gedcomx_date::DateRepr>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Conclusion {
    pub id: Option<String>,
    pub lang: Option<LanguageTag>,
    pub sources: Vec<SourceReference>,
    pub analysis: Option<Box<Document>>,
    pub notes: Vec<Note>,
    pub confidence: Option<Confidence>,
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

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum ResourceType {
    Collection,
    PhysicalArtifact,
    DigitalArtifact,
    Other(String),
}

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

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum DocumentType {
    Abstract,
    Transcription,
    Translation,
    Analysis,
    Other(String),
}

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

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum Confidence {
    High,
    Medium,
    Low,
    Other(String),
}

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
    pub facts: Vec<Fact>,
    #[serde(flatten)]
    pub subject: Subject,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum RelationshipType {
    AncestorDescendent,
    Couple,
    EnslavedBy,
    Godparent,
    ParentChild,
    Other(String),
}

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

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum EventType {
    Adoption,
    AdultChristening,
    Annulment,
    Baptism,
    BarMitvzah,
    BatMitzzah,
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
    Retirement,
    Other(String),
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct EventRole {
    #[serde(flatten)]
    pub conclusion: Conclusion,
    pub person: Person,
    pub r#type: Option<RoleType>,
    pub details: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum RoleType {
    Principal,
    Participant,
    Official,
    Witness,
}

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

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum GroupRoleType {
    Other(String),
}
