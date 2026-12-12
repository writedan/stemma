// =============================================================================
// Auto-generated Cypher schema seed
// =============================================================================

// -----------------------------------------------------------------------------
// 1. Scalar definitions
// -----------------------------------------------------------------------------
UNWIND [
  {name:"String", format:"string", description:null, display:null},
  {name:"Bytes", format:"bytes", description:null, display:null},
  {name:"Uri", format:"uri", description:null, display:null},
  {name:"LanguageTag", format:"bcp47", description:null, display:"language tag"},
  {name:"DateRepr", format:"stemma-date", description:null, display:"date"},
  {name:"Timestamp", format:"epoch", description:null, display:null},
  {name:"u64", format:"u64", description:null, display:null},
  {name:"usize", format:"usize", description:null, display:null},
  {name:"f64", format:"f64", description:null, display:null},
  {name:"Point", format:"point", description:null, display:null}
] AS s
MERGE (n:SchemeScalar {scheme:1, name:s.name})
SET n.format = s.format, n.description = s.description, n.display = s.display;

// -----------------------------------------------------------------------------
// 2. Entity skeletons
// -----------------------------------------------------------------------------
UNWIND [
  {name:"Identifier", description:"A unique identifier of a genealogical resource.", display:null},
  {name:"Person", description:"The description of a genealogical person.", display:null},
  {name:"Relationship", description:"The description of a genealogical relationship from `person1` to `person2`.", display:null},
  {name:"Event", description:"The description of a genealogical event.  An event is distinguished from a fact. An event is an occurence at a certain point in time, at a particular location, with defined participants. A fact, however, is an item of data which is asserted to be true about a genealogical entity.", display:null},
  {name:"Place", description:"The description of a genealogical place.", display:null},
  {name:"Group", description:"The description of a group or institution.", display:null},
  {name:"GroupReference", description:"A reference to a [`Group`] bounded by some [`Date`].", display:null},
  {name:"Media", description:"A digital representation of an [`Artifact`].", display:null},
  {name:"Artifact", description:"A distinct physical or digital object existing in the world, which may have digital representations.", display:null},
  {name:"Source", description:"An object, record, or other resource identified as evidence for genealogical research.  A source is the smallest unit of information a researcher can independently cite. For example, it could be an individual birth record, a census entry, a newspaper article, a photograph, a letter, a video or interview recording, etc.", display:null},
  {name:"Subject", description:null, display:null},
  {name:"Conclusion", description:"A conclusion is any information that has been interpreted from an original source.", display:null},
  {name:"Agent", description:null, display:null},
  {name:"EventRole", description:"An edge-node connecting a [`Person`] to a particular [`Event`], describing his role in the event.", display:null},
  {name:"Jurisdiction", description:"An edge-node connecting a [`Place`] to another [`Place`], describing the type of jurisdiction the second is over the first.", display:null},
  {name:"Date", description:null, display:null},
  {name:"GroupRole", description:"An edge-node connecting a [`Person`] to a [`Group`], describing what role he played in that group.", display:null},
  {name:"TextValue", description:null, display:null},
  {name:"Citation", description:null, display:null},
  {name:"Locator", description:null, display:null},
  {name:"MediaReference", description:"A reference to one [`Media`] representation, optionally addressing a region within it. `target` is restricted with `within Artifact.media`: it may only ever be resolved against a `Media` already present in some `Artifact`'s own `media` list, never minted fresh here, since a `Media` is owned by its `Artifact` and has no standing of its own to be created independently. Since `within Artifact.media` leaves *which* `Artifact` open, `artifact` recovers it by walking back from `target`.", display:"Media Reference"},
  {name:"ArtifactReference", description:"A reference to an [`Artifact`] cited by a [`Source`], optionally pinned to one specific digital [`Media`] representation of it so that `qualifiers` can address a region within that representation. Unlike [`MediaReference`], the owning `Artifact` is supplied directly rather than derived: `media` is restricted with `within artifact.media`, meaning it may only be resolved against a `Media` already present in *this citation's own* `artifact`.", display:"Artifact Reference"},
  {name:"PlaceReference", description:"A reference to a [`Place`] bounded by some [`Date`].", display:"Place Reference"},
  {name:"OnlineAccount", description:null, display:"Online Account"},
  {name:"Name", description:"A single variant of a [`Person`]'s name.", display:null},
  {name:"NameForm", description:"A linguistic-cultural representation of a [`Name`].", display:"Name Form"},
  {name:"NamePart", description:null, display:"Name Part"},
  {name:"Fact", description:null, display:null},
  {name:"Address", description:null, display:null},
  {name:"Attribution", description:null, display:null},
  {name:"Note", description:null, display:null}
] AS t
MERGE (n:SchemeEntity {scheme:1, name:t.name})
SET n.description = t.description, n.display = t.display;

// -----------------------------------------------------------------------------
// 3. Type skeletons
// -----------------------------------------------------------------------------
UNWIND [
  {name:"IdentifierType", exhaustive:false, description:null, display:"Identifier Type"},
  {name:"RelationshipType", exhaustive:false, description:null, display:"Relationship Type"},
  {name:"EventType", exhaustive:false, description:null, display:"Event Type"},
  {name:"PlaceType", exhaustive:false, description:null, display:"Place Type"},
  {name:"RepresentationType", exhaustive:false, description:null, display:"Media Representation Type"},
  {name:"ResourceType", exhaustive:false, description:null, display:"Resource Type"},
  {name:"QualifierType", exhaustive:false, description:null, display:"Qualifier Type"},
  {name:"ConfidenceType", exhaustive:false, description:null, display:"Confidence"},
  {name:"EventRoleType", exhaustive:false, description:null, display:"Event Role Type"},
  {name:"JurisdictionType", exhaustive:false, description:null, display:"Jurisdiction Type"},
  {name:"GroupRoleType", exhaustive:false, description:null, display:"Group Role Type"},
  {name:"LocatorType", exhaustive:false, description:null, display:"Location Type"},
  {name:"NameType", exhaustive:false, description:null, display:"Name Type"},
  {name:"NamePartType", exhaustive:false, description:null, display:"Name Part Type"},
  {name:"FactType", exhaustive:false, description:null, display:"Fact Type"},
  {name:"FactValueType", exhaustive:false, description:null, display:"Fact Value Type"},
  {name:"RegionQualifierType", exhaustive:false, description:null, display:"Region Qualifier Type"},
  {name:"NamePartQualifierType", exhaustive:false, description:null, display:"Name Part Qualifier Type"},
  {name:"FactQualifierType", exhaustive:false, description:null, display:"Fact Qualifier Type"},
  {name:"PersonalFactType", exhaustive:false, description:null, display:"Personal Fact Type"},
  {name:"CoupleFactType", exhaustive:false, description:null, display:"Couple Fact Type"},
  {name:"ParentChildFactType", exhaustive:false, description:null, display:"Parent/Child Fact Type"},
  {name:"GenderType", exhaustive:false, description:null, display:null},
  {name:"MaritalStatusType", exhaustive:false, description:null, display:"Marital Status"},
  {name:"EthnicityType", exhaustive:false, description:null, display:null},
  {name:"NationalityType", exhaustive:false, description:null, display:null},
  {name:"RaceType", exhaustive:false, description:null, display:null},
  {name:"OccupationType", exhaustive:false, description:null, display:null},
  {name:"ClanType", exhaustive:false, description:null, display:null},
  {name:"TribeType", exhaustive:false, description:null, display:null},
  {name:"CasteType", exhaustive:false, description:null, display:null},
  {name:"BranchType", exhaustive:false, description:null, display:null},
  {name:"AwardType", exhaustive:false, description:null, display:null},
  {name:"MilitaryAwardType", exhaustive:false, description:null, display:"Military Award"},
  {name:"MilitaryDischargeType", exhaustive:false, description:null, display:"Military Discharge"},
  {name:"MilitaryServiceType", exhaustive:false, description:null, display:"Military Service"},
  {name:"OfficialPositionType", exhaustive:false, description:null, display:"Official Position"},
  {name:"TransportType", exhaustive:false, description:null, display:null},
  {name:"ReligionType", exhaustive:false, description:null, display:null},
  {name:"FactCauseType", exhaustive:false, description:null, display:"Fact Cause"}
] AS s
MERGE (n:SchemeType {scheme:1, name:s.name})
SET n.exhaustive = s.exhaustive, n.description = s.description, n.display = s.display;

// -----------------------------------------------------------------------------
// 4. Entity fields
// -----------------------------------------------------------------------------
// Identifier

MERGE (scalar0:SchemeScalar {scheme:1, name:"Uri"})
WITH *
MATCH (owner:SchemeEntity {name:"Identifier", scheme:1}),
      (tgt0:SchemeType {name:"IdentifierType", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"type", cardinality:"one", optional:false}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false, identify:true, generate:"uuid"}]->(scalar0);

// Person

MATCH (owner:SchemeEntity {name:"Person", scheme:1}),
      (tgt0:SchemeEntity {name:"Subject", scheme:1}),
      (tgt1:SchemeEntity {name:"Name", scheme:1}),
      (tgt2:SchemeEntity {name:"Fact", scheme:1}),
      (tgt3:SchemeEntity {name:"Event", scheme:1}),
      (tgt4:SchemeEntity {name:"EventRole", scheme:1}),
      (tgt5:SchemeEntity {name:"Group", scheme:1}),
      (tgt6:SchemeEntity {name:"GroupRole", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"subject", cardinality:"one", optional:false, identify:true}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"names", cardinality:"many", optional:true}]->(tgt1)
MERGE (owner)-[:HAS_FIELD {name:"facts", cardinality:"many", optional:true}]->(tgt2)
MERGE (owner)-[:HAS_FIELD {name:"events", cardinality:"many", optional:true, via:true, ref:true}]->(tgt4)
MERGE (tgt4)-[:HAS_TARGET]->(tgt3)
MERGE (owner)-[:HAS_FIELD {name:"roles", cardinality:"many", optional:true, via:true, ref:true}]->(tgt6)
MERGE (tgt6)-[:HAS_TARGET]->(tgt5);

// Relationship

MATCH (owner:SchemeEntity {name:"Relationship", scheme:1}),
      (tgt0:SchemeEntity {name:"Subject", scheme:1}),
      (tgt1:SchemeType {name:"RelationshipType", scheme:1}),
      (tgt2:SchemeEntity {name:"Person", scheme:1}),
      (tgt3:SchemeEntity {name:"Fact", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"subject", cardinality:"one", optional:false, identify:true}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"type", cardinality:"one", optional:true}]->(tgt1)
MERGE (owner)-[:HAS_FIELD {name:"person1", cardinality:"one", optional:false, ref:true}]->(tgt2)
MERGE (owner)-[:HAS_FIELD {name:"person2", cardinality:"one", optional:false, ref:true}]->(tgt2)
MERGE (owner)-[:HAS_FIELD {name:"facts", cardinality:"many", optional:true}]->(tgt3);

// Event

MATCH (owner:SchemeEntity {name:"Event", scheme:1}),
      (tgt0:SchemeEntity {name:"Subject", scheme:1}),
      (tgt1:SchemeType {name:"EventType", scheme:1}),
      (tgt2:SchemeEntity {name:"Date", scheme:1}),
      (tgt3:SchemeEntity {name:"Place", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"subject", cardinality:"one", optional:false, identify:true}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"type", cardinality:"one", optional:true}]->(tgt1)
MERGE (owner)-[:HAS_FIELD {name:"date", cardinality:"one", optional:true}]->(tgt2)
MERGE (owner)-[:HAS_FIELD {name:"place", cardinality:"one", optional:true, ref:true}]->(tgt3);

// Place

MERGE (scalar0:SchemeScalar {scheme:1, name:"f64"})
MERGE (scalar1:SchemeScalar {scheme:1, name:"Uri"})
WITH *
MATCH (owner:SchemeEntity {name:"Place", scheme:1}),
      (tgt0:SchemeEntity {name:"Subject", scheme:1}),
      (tgt1:SchemeEntity {name:"TextValue", scheme:1}),
      (tgt2:SchemeType {name:"PlaceType", scheme:1}),
      (tgt3:SchemeEntity {name:"PlaceReference", scheme:1}),
      (tgt4:SchemeEntity {name:"Jurisdiction", scheme:1}),
      (tgt5:SchemeEntity {name:"Date", scheme:1}),
      (tgt6:SchemeEntity {name:"Address", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"subject", cardinality:"one", optional:false, identify:true}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"names", cardinality:"many", optional:false}]->(tgt1)
MERGE (owner)-[:HAS_FIELD {name:"type", cardinality:"one", optional:true}]->(tgt2)
MERGE (owner)-[:HAS_FIELD {name:"jurisdictions", cardinality:"many", optional:true, via:true}]->(tgt4)
MERGE (tgt4)-[:HAS_TARGET]->(tgt3)
MERGE (owner)-[:HAS_FIELD {name:"latitude", cardinality:"one", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"longitude", cardinality:"one", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"temporalDescription", cardinality:"one", optional:true, description:"The time period for which this place is valid."}]->(tgt5)
MERGE (owner)-[:HAS_FIELD {name:"spatialDescription", cardinality:"one", optional:true, description:"A reference to the geospatial description of this place.  This should resolve to a comprehensible data format, such as a KML document."}]->(scalar1)
MERGE (owner)-[:HAS_FIELD {name:"address", cardinality:"one", optional:true}]->(tgt6);

// Group

MATCH (owner:SchemeEntity {name:"Group", scheme:1}),
      (tgt0:SchemeEntity {name:"Subject", scheme:1}),
      (tgt1:SchemeEntity {name:"TextValue", scheme:1}),
      (tgt2:SchemeEntity {name:"Date", scheme:1}),
      (tgt3:SchemeEntity {name:"PlaceReference", scheme:1}),
      (tgt4:SchemeEntity {name:"GroupReference", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"subject", cardinality:"one", optional:false, identify:true}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"names", cardinality:"many", optional:true}]->(tgt1)
MERGE (owner)-[:HAS_FIELD {name:"date", cardinality:"one", optional:true}]->(tgt2)
MERGE (owner)-[:HAS_FIELD {name:"places", cardinality:"many", optional:true, description:"The [`Place`]s associated with this group as bounded by time.  For example, a parish might have had one location for the first X years and another church for the last Y years."}]->(tgt3)
MERGE (owner)-[:HAS_FIELD {name:"parent", cardinality:"many", optional:true, description:"A reference to a containing, parent, or other supervisory body of this group."}]->(tgt4);

// GroupReference

MATCH (owner:SchemeEntity {name:"GroupReference", scheme:1}),
      (tgt0:SchemeEntity {name:"Conclusion", scheme:1}),
      (tgt1:SchemeEntity {name:"Date", scheme:1}),
      (tgt2:SchemeEntity {name:"Group", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"conclusion", cardinality:"one", optional:false}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"date", cardinality:"one", optional:true}]->(tgt1)
MERGE (owner)-[:HAS_FIELD {name:"group", cardinality:"one", optional:false, ref:true}]->(tgt2);

// Media

MERGE (scalar0:SchemeScalar {scheme:1, name:"LanguageTag"})
MERGE (scalar1:SchemeScalar {scheme:1, name:"String"})
MERGE (scalar2:SchemeScalar {scheme:1, name:"Bytes"})
WITH *
MATCH (owner:SchemeEntity {name:"Media", scheme:1}),
      (tgt0:SchemeType {name:"RepresentationType", scheme:1}),
      (tgt1:SchemeEntity {name:"Attribution", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"lang", cardinality:"one", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"mime", cardinality:"one", optional:false}]->(scalar1)
MERGE (owner)-[:HAS_FIELD {name:"types", cardinality:"many", optional:true}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"data", cardinality:"one", optional:false}]->(scalar2)
MERGE (owner)-[:HAS_FIELD {name:"attribution", cardinality:"one", optional:true}]->(tgt1);

// Artifact

MATCH (owner:SchemeEntity {name:"Artifact", scheme:1}),
      (tgt0:SchemeEntity {name:"Identifier", scheme:1}),
      (tgt1:SchemeEntity {name:"TextValue", scheme:1}),
      (tgt2:SchemeType {name:"ResourceType", scheme:1}),
      (tgt3:SchemeEntity {name:"Media", scheme:1}),
      (tgt4:SchemeEntity {name:"Attribution", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"identifiers", cardinality:"many", optional:false, identify:true, auto:true}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"titles", cardinality:"many", optional:true}]->(tgt1)
MERGE (owner)-[:HAS_FIELD {name:"type", cardinality:"one", optional:false}]->(tgt2)
MERGE (owner)-[:HAS_FIELD {name:"media", cardinality:"many", optional:true, description:"The actual [`Media`] digital encodings of this artifact.  A [`Media`] is a weak entity of its owning `Artifact`: it is never created, looked up, or referenced independently of the `Artifact.media` list it lives in (see [`MediaReference.target`] and [`ArtifactReference.media`], both of which are restricted with `within` to this very field)."}]->(tgt3)
MERGE (owner)-[:HAS_FIELD {name:"attribution", cardinality:"one", optional:true}]->(tgt4);

// Source

MERGE (scalar0:SchemeScalar {scheme:1, name:"Uri"})
WITH *
MATCH (owner:SchemeEntity {name:"Source", scheme:1}),
      (tgt0:SchemeEntity {name:"Identifier", scheme:1}),
      (tgt1:SchemeEntity {name:"Agent", scheme:1}),
      (tgt2:SchemeEntity {name:"Date", scheme:1}),
      (tgt3:SchemeEntity {name:"TextValue", scheme:1}),
      (tgt4:SchemeEntity {name:"ArtifactReference", scheme:1}),
      (tgt5:SchemeEntity {name:"Source", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"identifiers", cardinality:"many", optional:false, identify:true, auto:true}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"about", cardinality:"one", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"mediator", cardinality:"one", optional:true, ref:true}]->(tgt1)
MERGE (owner)-[:HAS_FIELD {name:"publisher", cardinality:"one", optional:true, ref:true}]->(tgt1)
MERGE (owner)-[:HAS_FIELD {name:"authors", cardinality:"many", optional:true, ref:true}]->(tgt1)
MERGE (owner)-[:HAS_FIELD {name:"rights", cardinality:"one", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"repository", cardinality:"one", optional:true, ref:true}]->(tgt1)
MERGE (owner)-[:HAS_FIELD {name:"created", cardinality:"one", optional:true}]->(tgt2)
MERGE (owner)-[:HAS_FIELD {name:"modified", cardinality:"one", optional:true}]->(tgt2)
MERGE (owner)-[:HAS_FIELD {name:"published", cardinality:"one", optional:true}]->(tgt2)
MERGE (owner)-[:HAS_FIELD {name:"titles", cardinality:"many", optional:true}]->(tgt3)
MERGE (owner)-[:HAS_FIELD {name:"descriptions", cardinality:"many", optional:true}]->(tgt3)
MERGE (owner)-[:HAS_FIELD {name:"artifacts", cardinality:"many", optional:true, description:"The [`Artifact`]s cited as evidence, each optionally pinned to one specific [`Media`] representation (and a region within it) by way of an [`ArtifactReference`]."}]->(tgt4)
MERGE (owner)-[:HAS_FIELD {name:"componentOf", cardinality:"one", optional:true, ref:true}]->(tgt5);

// Subject

MATCH (owner:SchemeEntity {name:"Subject", scheme:1}),
      (tgt0:SchemeEntity {name:"Conclusion", scheme:1}),
      (tgt1:SchemeEntity {name:"Identifier", scheme:1}),
      (tgt2:SchemeEntity {name:"MediaReference", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"conclusion", cardinality:"one", optional:false}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"identifiers", cardinality:"many", optional:false, identify:true, auto:true}]->(tgt1)
MERGE (owner)-[:HAS_FIELD {name:"artifacts", cardinality:"many", optional:true, description:"References to media representations of this subject, such as images, videos, audio recordings, but which are *not* evidence or sources for this subject."}]->(tgt2);

// Conclusion

MERGE (scalar0:SchemeScalar {scheme:1, name:"LanguageTag"})
WITH *
MATCH (owner:SchemeEntity {name:"Conclusion", scheme:1}),
      (tgt0:SchemeType {name:"ConfidenceType", scheme:1}),
      (tgt1:SchemeEntity {name:"Attribution", scheme:1}),
      (tgt2:SchemeEntity {name:"Citation", scheme:1}),
      (tgt3:SchemeEntity {name:"Artifact", scheme:1}),
      (tgt4:SchemeEntity {name:"Note", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"lang", cardinality:"one", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"confidence", cardinality:"one", optional:true}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"attribution", cardinality:"one", optional:true}]->(tgt1)
MERGE (owner)-[:HAS_FIELD {name:"sources", cardinality:"many", optional:true, description:"A list of citations to the sources supporting this conclusion."}]->(tgt2)
MERGE (owner)-[:HAS_FIELD {name:"analyses", cardinality:"many", optional:true, ref:true}]->(tgt3)
MERGE (owner)-[:HAS_FIELD {name:"notes", cardinality:"many", optional:true}]->(tgt4);

// Agent

MERGE (scalar0:SchemeScalar {scheme:1, name:"Uri"})
WITH *
MATCH (owner:SchemeEntity {name:"Agent", scheme:1}),
      (tgt0:SchemeEntity {name:"Identifier", scheme:1}),
      (tgt1:SchemeEntity {name:"TextValue", scheme:1}),
      (tgt2:SchemeEntity {name:"OnlineAccount", scheme:1}),
      (tgt3:SchemeEntity {name:"Address", scheme:1}),
      (tgt4:SchemeEntity {name:"Person", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"identifiers", cardinality:"many", optional:false, identify:true, auto:true}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"names", cardinality:"many", optional:true}]->(tgt1)
MERGE (owner)-[:HAS_FIELD {name:"homepage", cardinality:"one", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"openid", cardinality:"one", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"accounts", cardinality:"many", optional:true}]->(tgt2)
MERGE (owner)-[:HAS_FIELD {name:"emails", cardinality:"many", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"phones", cardinality:"many", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"addresses", cardinality:"many", optional:true}]->(tgt3)
MERGE (owner)-[:HAS_FIELD {name:"person", cardinality:"one", optional:true, ref:true}]->(tgt4);

// EventRole

MATCH (owner:SchemeEntity {name:"EventRole", scheme:1}),
      (tgt0:SchemeEntity {name:"Conclusion", scheme:1}),
      (tgt1:SchemeType {name:"EventRoleType", scheme:1}),
      (tgt2:SchemeEntity {name:"TextValue", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"conclusion", cardinality:"one", optional:false}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"type", cardinality:"one", optional:true, kind:true}]->(tgt1)
MERGE (owner)-[:HAS_FIELD {name:"details", cardinality:"one", optional:true}]->(tgt2)
MERGE (owner)-[:HAS_FIELD {name:"title", cardinality:"one", optional:true, description:"The proper title for the role this person played in the event."}]->(tgt2);

// Jurisdiction

MATCH (owner:SchemeEntity {name:"Jurisdiction", scheme:1}),
      (tgt0:SchemeEntity {name:"Conclusion", scheme:1}),
      (tgt1:SchemeType {name:"JurisdictionType", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"conclusion", cardinality:"one", optional:false}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"type", cardinality:"one", optional:true, kind:true}]->(tgt1);

// Date

MERGE (scalar0:SchemeScalar {scheme:1, name:"String"})
MERGE (scalar1:SchemeScalar {scheme:1, name:"DateRepr"})
WITH *
MATCH (owner:SchemeEntity {name:"Date", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"original", cardinality:"one", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(scalar1);

// GroupRole

MATCH (owner:SchemeEntity {name:"GroupRole", scheme:1}),
      (tgt0:SchemeEntity {name:"Conclusion", scheme:1}),
      (tgt1:SchemeType {name:"GroupRoleType", scheme:1}),
      (tgt2:SchemeEntity {name:"Date", scheme:1}),
      (tgt3:SchemeEntity {name:"TextValue", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"conclusion", cardinality:"one", optional:false}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"type", cardinality:"one", optional:true, kind:true}]->(tgt1)
MERGE (owner)-[:HAS_FIELD {name:"date", cardinality:"one", optional:true}]->(tgt2)
MERGE (owner)-[:HAS_FIELD {name:"details", cardinality:"one", optional:true}]->(tgt3)
MERGE (owner)-[:HAS_FIELD {name:"title", cardinality:"one", optional:true, description:"The proper title for the role this person played in the group."}]->(tgt3);

// TextValue

MERGE (scalar0:SchemeScalar {scheme:1, name:"LanguageTag"})
MERGE (scalar1:SchemeScalar {scheme:1, name:"String"})
WITH *
MATCH (owner:SchemeEntity {name:"TextValue", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"lang", cardinality:"one", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(scalar1);

// Citation

MATCH (owner:SchemeEntity {name:"Citation", scheme:1}),
      (tgt0:SchemeEntity {name:"Source", scheme:1}),
      (tgt1:SchemeEntity {name:"Locator", scheme:1}),
      (tgt2:SchemeEntity {name:"Attribution", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"source", cardinality:"one", optional:false, ref:true}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"locator", cardinality:"many", optional:true}]->(tgt1)
MERGE (owner)-[:HAS_FIELD {name:"attribution", cardinality:"one", optional:true}]->(tgt2);

// Locator

MATCH (owner:SchemeEntity {name:"Locator", scheme:1}),
      (tgt0:SchemeType {name:"LocatorType", scheme:1}),
      (tgt1:SchemeEntity {name:"TextValue", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"type", cardinality:"one", optional:false}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt1);

// MediaReference

MATCH (owner:SchemeEntity {name:"MediaReference", scheme:1}),
      (tgt0:SchemeEntity {name:"Media", scheme:1}),
      (tgt1:SchemeEntity {name:"Artifact", scheme:1}),
      (tgt2:SchemeEntity {name:"Attribution", scheme:1}),
      (tgt3:SchemeType {name:"RegionQualifierType", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"target", cardinality:"one", optional:false, ref:true, within:true, withinScope:"Artifact", withinList:"media"}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"artifact", cardinality:"one", optional:true, derived:true, path:["target", "^Artifact.media"], description:"The artifact that `target` is a digital representation of."}]->(tgt1)
MERGE (owner)-[:HAS_FIELD {name:"attribution", cardinality:"one", optional:true}]->(tgt2)
MERGE (owner)-[:HAS_FIELD {name:"qualifiers", cardinality:"many", optional:true}]->(tgt3);

// ArtifactReference

MATCH (owner:SchemeEntity {name:"ArtifactReference", scheme:1}),
      (tgt0:SchemeEntity {name:"Artifact", scheme:1}),
      (tgt1:SchemeEntity {name:"Media", scheme:1}),
      (tgt2:SchemeEntity {name:"Attribution", scheme:1}),
      (tgt3:SchemeType {name:"RegionQualifierType", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"artifact", cardinality:"one", optional:false, ref:true, description:"The artifact being cited."}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"media", cardinality:"one", optional:true, ref:true, within:true, withinScope:"artifact", withinList:"media", description:"The specific representation of `artifact` this citation points into, if any. Left unset when the citation is to the artifact as a whole, rather than to one particular representation of it."}]->(tgt1)
MERGE (owner)-[:HAS_FIELD {name:"attribution", cardinality:"one", optional:true}]->(tgt2)
MERGE (owner)-[:HAS_FIELD {name:"qualifiers", cardinality:"many", optional:true}]->(tgt3);

// PlaceReference

MATCH (owner:SchemeEntity {name:"PlaceReference", scheme:1}),
      (tgt0:SchemeEntity {name:"Date", scheme:1}),
      (tgt1:SchemeEntity {name:"Place", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"date", cardinality:"one", optional:true, description:"The date of applicability for this place.  For example, a [`Place`] may be under the jurisdiction of a particular diocese for one time period, then under another for a different time period."}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"place", cardinality:"one", optional:false, ref:true}]->(tgt1);

// OnlineAccount

MERGE (scalar0:SchemeScalar {scheme:1, name:"Uri"})
MERGE (scalar1:SchemeScalar {scheme:1, name:"String"})
WITH *
MATCH (owner:SchemeEntity {name:"OnlineAccount", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"serviceHomepage", cardinality:"one", optional:false}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"accountName", cardinality:"one", optional:false}]->(scalar1);

// Name

MATCH (owner:SchemeEntity {name:"Name", scheme:1}),
      (tgt0:SchemeEntity {name:"Conclusion", scheme:1}),
      (tgt1:SchemeType {name:"NameType", scheme:1}),
      (tgt2:SchemeEntity {name:"Date", scheme:1}),
      (tgt3:SchemeEntity {name:"NameForm", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"conclusion", cardinality:"one", optional:false}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"type", cardinality:"one", optional:true}]->(tgt1)
MERGE (owner)-[:HAS_FIELD {name:"date", cardinality:"one", optional:true}]->(tgt2)
MERGE (owner)-[:HAS_FIELD {name:"nameForms", cardinality:"many", optional:false}]->(tgt3);

// NameForm

MERGE (scalar0:SchemeScalar {scheme:1, name:"LanguageTag"})
MERGE (scalar1:SchemeScalar {scheme:1, name:"String"})
WITH *
MATCH (owner:SchemeEntity {name:"NameForm", scheme:1}),
      (tgt0:SchemeEntity {name:"NamePart", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"lang", cardinality:"one", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"fullText", cardinality:"one", optional:true}]->(scalar1)
MERGE (owner)-[:HAS_FIELD {name:"parts", cardinality:"many", optional:true}]->(tgt0);

// NamePart

MERGE (scalar0:SchemeScalar {scheme:1, name:"String"})
WITH *
MATCH (owner:SchemeEntity {name:"NamePart", scheme:1}),
      (tgt0:SchemeType {name:"NamePartType", scheme:1}),
      (tgt1:SchemeType {name:"NamePartQualifierType", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"type", cardinality:"one", optional:false}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"qualifiers", cardinality:"many", optional:true}]->(tgt1);

// Fact

MATCH (owner:SchemeEntity {name:"Fact", scheme:1}),
      (tgt0:SchemeEntity {name:"Conclusion", scheme:1}),
      (tgt1:SchemeEntity {name:"Date", scheme:1}),
      (tgt2:SchemeEntity {name:"Place", scheme:1}),
      (tgt3:SchemeType {name:"FactType", scheme:1}),
      (tgt4:SchemeType {name:"FactQualifierType", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"conclusion", cardinality:"one", optional:false}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"date", cardinality:"one", optional:true}]->(tgt1)
MERGE (owner)-[:HAS_FIELD {name:"place", cardinality:"one", optional:true, ref:true}]->(tgt2)
MERGE (owner)-[:HAS_FIELD {name:"type", cardinality:"one", optional:false}]->(tgt3)
MERGE (owner)-[:HAS_FIELD {name:"qualifiers", cardinality:"many", optional:true}]->(tgt4);

// Address

MERGE (scalar0:SchemeScalar {scheme:1, name:"String"})
WITH *
MATCH (owner:SchemeEntity {name:"Address", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"city", cardinality:"one", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"country", cardinality:"one", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"postalCode", cardinality:"one", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"province", cardinality:"one", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"street", cardinality:"one", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"street2", cardinality:"one", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"street3", cardinality:"one", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"street4", cardinality:"one", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"street5", cardinality:"one", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"street6", cardinality:"one", optional:true}]->(scalar0);

// Attribution

MERGE (scalar0:SchemeScalar {scheme:1, name:"Timestamp"})
WITH *
MATCH (owner:SchemeEntity {name:"Attribution", scheme:1}),
      (tgt0:SchemeEntity {name:"Agent", scheme:1}),
      (tgt1:SchemeEntity {name:"TextValue", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"contributor", cardinality:"one", optional:true, ref:true}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"modified", cardinality:"one", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"changeMessage", cardinality:"one", optional:true}]->(tgt1)
MERGE (owner)-[:HAS_FIELD {name:"creator", cardinality:"one", optional:true, ref:true}]->(tgt0)
MERGE (owner)-[:HAS_FIELD {name:"created", cardinality:"one", optional:true}]->(scalar0);

// Note

MERGE (scalar0:SchemeScalar {scheme:1, name:"LanguageTag"})
MERGE (scalar1:SchemeScalar {scheme:1, name:"String"})
WITH *
MATCH (owner:SchemeEntity {name:"Note", scheme:1}),
      (tgt0:SchemeEntity {name:"Attribution", scheme:1})
MERGE (owner)-[:HAS_FIELD {name:"lang", cardinality:"one", optional:true}]->(scalar0)
MERGE (owner)-[:HAS_FIELD {name:"title", cardinality:"one", optional:true}]->(scalar1)
MERGE (owner)-[:HAS_FIELD {name:"text", cardinality:"one", optional:false}]->(scalar1)
MERGE (owner)-[:HAS_FIELD {name:"attribution", cardinality:"one", optional:true}]->(tgt0);

// MediaReference.artifact (derived path)

MATCH (owner:SchemeEntity {name:"MediaReference", scheme:1})
MERGE (owner)-[:HAS_DERIVED_PATH {name:"artifact"}]->(p0:SchemeHop {scheme:1, owner:"MediaReference", field:"artifact", order:0})
SET p0.direction = "forward", p0.property = "target", p0.cardinality = "one", p0.optional = false
WITH *
MATCH (p0from:SchemeEntity {name:"MediaReference", scheme:1}), (p0to:SchemeEntity {name:"Media", scheme:1})
MERGE (p0)-[:FROM]->(p0from)
MERGE (p0)-[:TO]->(p0to)
MERGE (p0)-[:NEXT]->(p1:SchemeHop {scheme:1, owner:"MediaReference", field:"artifact", order:1})
SET p1.direction = "inverse", p1.property = "media", p1.cardinality = "many", p1.optional = true
WITH *
MATCH (p1from:SchemeEntity {name:"Media", scheme:1}), (p1to:SchemeEntity {name:"Artifact", scheme:1})
MERGE (p1)-[:FROM]->(p1from)
MERGE (p1)-[:TO]->(p1to)
;

// -----------------------------------------------------------------------------
// 5. Type hierarchies and payload fields
// -----------------------------------------------------------------------------
// IdentifierType

MATCH (parent:SchemeType {name:"IdentifierType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Primary", description:"The primary identifier for a resource."})<-[:HAS_TYPE {default:true}]-(parent);

MATCH (parent:SchemeType {name:"IdentifierType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Deprecated", description:"A deprecated identifier for a resource.  For example, if two genealogical entities are merged together, one identifier is kept as primary and the other is kept as deprecated. Thus references to the old entities are still valid pointing to the new entity."})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"IdentifierType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"External", description:"An external identifier for a resource."})<-[:HAS_TYPE]-(parent);

// RelationshipType

MATCH (parent:SchemeType {name:"RelationshipType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"AncestorDescendant", display:"Ancestor-Descendant"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"RelationshipType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Couple"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"RelationshipType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"EnslaverOf", display:"Enslaved by"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"RelationshipType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"GodparentOf", display:"Godparent of"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"RelationshipType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"ParentChild", display:"Parent of"})<-[:HAS_TYPE]-(parent);

// EventType

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Adoption"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"AdultChristening", display:"Adult Christening"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Annulment"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Baptism"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"BarMitzvah", description:"This should be understood as inclusive of a bat mitzvah."})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Birth"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Blessing"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Burial"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Census"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Christening"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Circumcision"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Confirmation"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Cremation"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Death"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Divorce"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"DivorceFiling", display:"Divorce Filing"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Education"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Engagement"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Emigration"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Excommunication"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"FirstCommunion", display:"First Communion"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Funeral"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Immigration"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"LandTransaction", display:"Land Transaction"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Marriage"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"MilitaryAward", display:"Military Award"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"MilitaryDischarge", display:"Military Discharge"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Mission"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"MoveFrom", display:"Move From"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"MoveTo", display:"Move To"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Naturalization"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Ordination"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Retirement"})<-[:HAS_TYPE]-(parent);

// PlaceType

// RepresentationType

MATCH (parent:SchemeType {name:"RepresentationType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"SourceCapture", description:"A scan, photo, audio recording, etc.", display:"Source Capture"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"RepresentationType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Transcription"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"RepresentationType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Translation"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"RepresentationType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Abstract"})<-[:HAS_TYPE]-(parent);

// ResourceType

MATCH (parent:SchemeType {name:"ResourceType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Collection"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"ResourceType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Record"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"ResourceType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Photograph"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"ResourceType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Document"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"ResourceType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"AudioRecording", display:"Audio Recording"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"ResourceType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"VideoRecording", display:"Video Recording"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"ResourceType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Website"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"ResourceType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Database"})<-[:HAS_TYPE]-(parent);

// RegionQualifierType
MERGE (n:SchemeType {scheme:1, name:"RegionQualifierType"})
SET n.exhaustive = false, n.description = null, n.display = "Region Qualifier Type";

MATCH (parent:SchemeType {name:"RegionQualifierType", scheme:1})
MERGE (scalar0:SchemeScalar {scheme:1, name:"usize"})
WITH *
MERGE (v:SchemeType {scheme:1, name:"CharacterRegion", description:"A selection of characters in a text document.", display:"Character Region Qualifier"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"start", cardinality:"one", optional:false}]->(scalar0)
MERGE (v)-[:HAS_FIELD {name:"end", cardinality:"one", optional:false}]->(scalar0)
;

MATCH (parent:SchemeType {name:"RegionQualifierType", scheme:1})
MERGE (scalar0:SchemeScalar {scheme:1, name:"Point"})
WITH *
MERGE (v:SchemeType {scheme:1, name:"RectangleRegion", description:"A spatial selection measured in pixels, for example in a digitized photograph.", display:"Rectangle Region Qualifier"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"point1", cardinality:"one", optional:false}]->(scalar0)
MERGE (v)-[:HAS_FIELD {name:"point2", cardinality:"one", optional:false}]->(scalar0)
;

MATCH (parent:SchemeType {name:"RegionQualifierType", scheme:1})
MERGE (scalar0:SchemeScalar {scheme:1, name:"usize"})
WITH *
MERGE (v:SchemeType {scheme:1, name:"TimeRegion", description:"A selection of time measured in miliseconds of an audio recording.", display:"Time Region Qualifier"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"start", cardinality:"one", optional:false}]->(scalar0)
MERGE (v)-[:HAS_FIELD {name:"end", cardinality:"one", optional:false}]->(scalar0)
;

MATCH (parent:SchemeType {name:"RegionQualifierType", scheme:1})
MERGE (scalar0:SchemeScalar {scheme:1, name:"usize"})
WITH *
MERGE (v:SchemeType {scheme:1, name:"PageRegion", description:"A selection of pages in a paginated document.", display:"Page Region Qualifier"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"start", cardinality:"one", optional:false}]->(scalar0)
MERGE (v)-[:HAS_FIELD {name:"end", cardinality:"one", optional:false}]->(scalar0)
;

// NamePartQualifierType
MERGE (n:SchemeType {scheme:1, name:"NamePartQualifierType"})
SET n.exhaustive = false, n.description = null, n.display = "Name Part Qualifier Type";

MATCH (parent:SchemeType {name:"NamePartQualifierType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Title"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NamePartQualifierType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Primary"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NamePartQualifierType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Secondary"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NamePartQualifierType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Middle"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NamePartQualifierType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Familiar"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NamePartQualifierType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Religious"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NamePartQualifierType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Family"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NamePartQualifierType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Maiden"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NamePartQualifierType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Patronymic"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NamePartQualifierType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Matronymic"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NamePartQualifierType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Geographic"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NamePartQualifierType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Occupational"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NamePartQualifierType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Characteristic"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NamePartQualifierType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Postnom"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NamePartQualifierType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Particle"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NamePartQualifierType", scheme:1})
MERGE (scalar0:SchemeScalar {scheme:1, name:"String"})
WITH *
MERGE (v:SchemeType {scheme:1, name:"RootName"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(scalar0)
;

// FactQualifierType
MERGE (n:SchemeType {scheme:1, name:"FactQualifierType"})
SET n.exhaustive = false, n.description = null, n.display = "Fact Qualifier Type";

MATCH (parent:SchemeType {name:"FactQualifierType", scheme:1})
MERGE (scalar0:SchemeScalar {scheme:1, name:"u64"})
WITH *
MERGE (v:SchemeType {scheme:1, name:"Age", description:"The age of a person at the time of the fact."})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(scalar0)
;

MATCH (parent:SchemeType {name:"FactQualifierType", scheme:1})
MATCH (tgt0:SchemeType {name:"FactCauseType", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"Cause", description:"The cause of the fact."})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"FactQualifierType", scheme:1})
MATCH (tgt0:SchemeType {name:"ReligionType", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"Religion", description:"The religion associated with the fact."})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"FactQualifierType", scheme:1})
MATCH (tgt0:SchemeType {name:"TransportType", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"Transport", description:"The means of transport used with the fact."})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"FactQualifierType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"NonConsensual", description:"A flag that the fact occurred non-consensually.", display:"Non-consensual"})<-[:HAS_TYPE]-(parent);

// QualifierType

MATCH (parent:SchemeType {name:"QualifierType", scheme:1}), (child:SchemeType {name:"RegionQualifierType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"QualifierType", scheme:1}), (child:SchemeType {name:"NamePartQualifierType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"QualifierType", scheme:1}), (child:SchemeType {name:"FactQualifierType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

// ConfidenceType

MATCH (parent:SchemeType {name:"ConfidenceType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"High"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"ConfidenceType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Medium"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"ConfidenceType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Low"})<-[:HAS_TYPE]-(parent);

// EventRoleType

MATCH (parent:SchemeType {name:"EventRoleType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Principal"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventRoleType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Participant"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventRoleType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Official"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"EventRoleType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Witness"})<-[:HAS_TYPE]-(parent);

// JurisdictionType

MATCH (parent:SchemeType {name:"JurisdictionType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Civil"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"JurisdictionType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Ecclesiastical"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"JurisdictionType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Judicial"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"JurisdictionType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Postal"})<-[:HAS_TYPE]-(parent);

// GroupRoleType

// LocatorType

MATCH (parent:SchemeType {name:"LocatorType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Page"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"LocatorType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Volume"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"LocatorType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Entry"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"LocatorType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Line"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"LocatorType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Sheet"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"LocatorType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Chapter"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"LocatorType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Paragraph"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"LocatorType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Column"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"LocatorType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"FrameNumber", display:"Frame Number"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"LocatorType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Recto"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"LocatorType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Verso"})<-[:HAS_TYPE]-(parent);

// NameType

MATCH (parent:SchemeType {name:"NameType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"BirthName", display:"Birth Name"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NameType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"MarriedName", display:"Married Name"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NameType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"AlsoKnownAs", display:"Also known as"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NameType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Nickname"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NameType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"AdoptiveName", display:"Adoptive Name"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NameType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"FormalName", display:"Formal Name"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NameType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"ReligiousName", display:"Religious Name"})<-[:HAS_TYPE]-(parent);

// NamePartType

MATCH (parent:SchemeType {name:"NamePartType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Prefix"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NamePartType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Suffix"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NamePartType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Given"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"NamePartType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Surname"})<-[:HAS_TYPE]-(parent);

// PersonalFactType
MERGE (n:SchemeType {scheme:1, name:"PersonalFactType"})
SET n.exhaustive = false, n.description = null, n.display = "Personal Fact Type";

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Adoption"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"AdultChristening", display:"Adult Christening"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Amnesty"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"AncestralHall", display:"Ancestral Hall"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeEntity {name:"TextValue", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"AncestralPoem", display:"Ancestral Poem"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeType {name:"OccupationType", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"Apprenticeship"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Arrest"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeType {name:"AwardType", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"Award"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Baptism"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"BarMitzvah", description:"This should be understood to be inclusive of bat mitzvah.", display:"Bar Mitzvah"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Birth"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"BirthNotice", display:"Birth Notice"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Blessing"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeType {name:"BranchType", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"Branch"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Burial"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeType {name:"CasteType", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"Caste"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Census"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Christening"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Circumcision"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeType {name:"ClanType", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"Clan"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Confirmation"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Court"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Cremation"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Death"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Education"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeEntity {name:"Group", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"EducationEnrollment", display:"Educational Enrollment"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false, ref:true}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Emigration"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Enslavement"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeType {name:"EthnicityType", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"Ethnicity"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Excommunication"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"FirstCommunion", display:"First Communion"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Funeral"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeType {name:"GenderType", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"Gender"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (scalar0:SchemeScalar {scheme:1, name:"u64"})
WITH *
MERGE (v:SchemeType {scheme:1, name:"GenerationNumber", display:"Generational Number"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(scalar0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeEntity {name:"Group", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"Graduation"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false, ref:true}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Heimat"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Immigration"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Imprisonment"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Inquest"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"LandTransaction", display:"Land Transaction"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (scalar0:SchemeScalar {scheme:1, name:"LanguageTag"})
WITH *
MERGE (v:SchemeType {scheme:1, name:"Language", display:"Language Spoken"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(scalar0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeType {name:"MaritalStatusType", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"MaritalStatus", display:"Marital Status"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeEntity {name:"TextValue", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"Medical"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeType {name:"MilitaryAwardType", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"MilitaryAward", display:"Military Award"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeType {name:"MilitaryDischargeType", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"MilitaryDischarge", display:"Military Discharge"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"MilitaryDraftRegistration", display:"Military Draft Registration"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"MilitaryInduction", display:"Military Induction"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeType {name:"MilitaryServiceType", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"MilitaryService", display:"Military Service"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeEntity {name:"Group", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"Mission"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false, ref:true}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"MoveFrom", display:"Move from"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"MoveTo", display:"Move to"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (scalar0:SchemeScalar {scheme:1, name:"u64"})
WITH *
MERGE (v:SchemeType {scheme:1, name:"MultipleBirth", description:"Indicates that this person was born as a set (eg, twins, triplets, etc)", display:"Multiple Birth"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(scalar0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeEntity {name:"TextValue", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"NationalId", description:"Any form of national identification, eg a  Social Security Number.", display:"National ID"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeType {name:"NationalityType", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"Nationality"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeType {name:"NationalityType", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"Naturalization"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (scalar0:SchemeScalar {scheme:1, name:"u64"})
WITH *
MERGE (v:SchemeType {scheme:1, name:"NumberOfChildren", description:"How many children this person gave birth to or fathered.", display:"Number of Children"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(scalar0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (scalar0:SchemeScalar {scheme:1, name:"u64"})
WITH *
MERGE (v:SchemeType {scheme:1, name:"NumberOfMarriages", display:"Number of Marriages"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(scalar0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Obituary"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeType {name:"OfficialPositionType", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"OfficialPosition", display:"Official Position"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeType {name:"OccupationType", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"Occupation"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeType {name:"OfficialPositionType", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"Ordination"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Pardon"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeEntity {name:"TextValue", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"PhysicalDescription", display:"Physical Description"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Probate"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeEntity {name:"TextValue", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"Property"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeType {name:"RaceType", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"Race"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeType {name:"ReligionType", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"Religion"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Residence"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Retirement"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Stillbirth"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"TaxAssessment", display:"Tax Assessment"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MATCH (tgt0:SchemeType {name:"TribeType", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"Tribe"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Will"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Visit"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Yahrzeit"})<-[:HAS_TYPE]-(parent);

// CoupleFactType
MERGE (n:SchemeType {scheme:1, name:"CoupleFactType"})
SET n.exhaustive = false, n.description = null, n.display = "Couple Fact Type";

MATCH (parent:SchemeType {name:"CoupleFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Annulment"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"CoupleFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"CommonLawMarriage", display:"Common-law Marriage"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"CoupleFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"CivilUnion", display:"Civil Union"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"CoupleFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Divorce"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"CoupleFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"DivorceFiling", display:"Divorce Filing"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"CoupleFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"DomesticPartnership", display:"Domestic Partnership"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"CoupleFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Engagement"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"CoupleFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Marriage"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"CoupleFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"MarriageBanns", display:"Marriage Banns"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"CoupleFactType", scheme:1})
MATCH (tgt0:SchemeEntity {name:"TextValue", scheme:1})
MERGE (v:SchemeType {scheme:1, name:"MarriageContract", display:"Marriage Contract"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(tgt0)
;

MATCH (parent:SchemeType {name:"CoupleFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"MarriageLicense", display:"Marriage License"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"CoupleFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"MarriageNotice", display:"Marriage Notice"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"CoupleFactType", scheme:1})
MERGE (scalar0:SchemeScalar {scheme:1, name:"u64"})
WITH *
MERGE (v:SchemeType {scheme:1, name:"NumberOfChildren", description:"How many children this couple had.", display:"Number of Children"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(scalar0)
;

MATCH (parent:SchemeType {name:"CoupleFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Separation"})<-[:HAS_TYPE]-(parent);

// ParentChildFactType
MERGE (n:SchemeType {scheme:1, name:"ParentChildFactType"})
SET n.exhaustive = false, n.description = null, n.display = "Parent/Child Fact Type";

MATCH (parent:SchemeType {name:"ParentChildFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"AdoptiveParent", display:"Adoptive Parent"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"ParentChildFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"BiologicalParent", display:"Biological Parent"})<-[:HAS_TYPE {default:true}]-(parent);

MATCH (parent:SchemeType {name:"ParentChildFactType", scheme:1})
MERGE (scalar0:SchemeScalar {scheme:1, name:"u64"})
WITH *
MERGE (v:SchemeType {scheme:1, name:"ChildOrder", description:"What number child this was born to the parent.", display:"Child Order"})<-[:HAS_TYPE]-(parent)
MERGE (v)-[:HAS_FIELD {name:"value", cardinality:"one", optional:false}]->(scalar0)
;

MATCH (parent:SchemeType {name:"ParentChildFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"EnteringHeir", description:"An entering heir is received from another parent as an \"exiting heir\" for designation of inheritance.", display:"Entering Heir"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"ParentChildFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"ExitingHeir", description:"An exiting heir is given as an \"entering heir\" to another parent for designation of inheritance.", display:"Exiting Heir"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"ParentChildFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"FosterParent", display:"Foster Parent"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"ParentChildFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"GuardianParent", display:"Guardian"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"ParentChildFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"StepParent", display:"Step-parent"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"ParentChildFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"SociologicalParent", description:"Indicates a sociological relationship between a parent and child which is not biological or legal.", display:"Sociological/Generic Parent"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"ParentChildFactType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"SurrogateParent", display:"Surrogate Parent"})<-[:HAS_TYPE]-(parent);

// FactType

MATCH (parent:SchemeType {name:"FactType", scheme:1}), (child:SchemeType {name:"PersonalFactType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"FactType", scheme:1}), (child:SchemeType {name:"CoupleFactType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"FactType", scheme:1}), (child:SchemeType {name:"ParentChildFactType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

// GenderType
MERGE (n:SchemeType {scheme:1, name:"GenderType"})
SET n.exhaustive = false, n.description = null, n.display = null;

MATCH (parent:SchemeType {name:"GenderType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Male"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"GenderType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Female"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"GenderType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Intersex"})<-[:HAS_TYPE]-(parent);

// MaritalStatusType
MERGE (n:SchemeType {scheme:1, name:"MaritalStatusType"})
SET n.exhaustive = false, n.description = null, n.display = "Marital Status";

MATCH (parent:SchemeType {name:"MaritalStatusType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Single"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"MaritalStatusType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Married"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"MaritalStatusType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Divorced"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"MaritalStatusType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Widowed"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"MaritalStatusType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Separated"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"MaritalStatusType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"DomesticPartnership", display:"Domestic Partnership"})<-[:HAS_TYPE]-(parent);

// EthnicityType
MERGE (n:SchemeType {scheme:1, name:"EthnicityType"})
SET n.exhaustive = false, n.description = null, n.display = null;

// NationalityType
MERGE (n:SchemeType {scheme:1, name:"NationalityType"})
SET n.exhaustive = false, n.description = null, n.display = null;

// RaceType
MERGE (n:SchemeType {scheme:1, name:"RaceType"})
SET n.exhaustive = false, n.description = null, n.display = null;

// OccupationType
MERGE (n:SchemeType {scheme:1, name:"OccupationType"})
SET n.exhaustive = false, n.description = null, n.display = null;

// ClanType
MERGE (n:SchemeType {scheme:1, name:"ClanType"})
SET n.exhaustive = false, n.description = null, n.display = null;

// TribeType
MERGE (n:SchemeType {scheme:1, name:"TribeType"})
SET n.exhaustive = false, n.description = null, n.display = null;

// CasteType
MERGE (n:SchemeType {scheme:1, name:"CasteType"})
SET n.exhaustive = false, n.description = null, n.display = null;

// BranchType
MERGE (n:SchemeType {scheme:1, name:"BranchType"})
SET n.exhaustive = false, n.description = null, n.display = null;

// AwardType
MERGE (n:SchemeType {scheme:1, name:"AwardType"})
SET n.exhaustive = false, n.description = null, n.display = null;

// MilitaryAwardType
MERGE (n:SchemeType {scheme:1, name:"MilitaryAwardType"})
SET n.exhaustive = false, n.description = null, n.display = "Military Award";

// MilitaryDischargeType
MERGE (n:SchemeType {scheme:1, name:"MilitaryDischargeType"})
SET n.exhaustive = false, n.description = null, n.display = "Military Discharge";

MATCH (parent:SchemeType {name:"MilitaryDischargeType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Honorable"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"MilitaryDischargeType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Dishonorable"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"MilitaryDischargeType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"General"})<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"MilitaryDischargeType", scheme:1})
MERGE (:SchemeType {scheme:1, name:"Medical"})<-[:HAS_TYPE]-(parent);

// MilitaryServiceType
MERGE (n:SchemeType {scheme:1, name:"MilitaryServiceType"})
SET n.exhaustive = false, n.description = null, n.display = "Military Service";

// OfficialPositionType
MERGE (n:SchemeType {scheme:1, name:"OfficialPositionType"})
SET n.exhaustive = false, n.description = null, n.display = "Official Position";

// TransportType
MERGE (n:SchemeType {scheme:1, name:"TransportType"})
SET n.exhaustive = false, n.description = null, n.display = null;

// ReligionType
MERGE (n:SchemeType {scheme:1, name:"ReligionType"})
SET n.exhaustive = false, n.description = null, n.display = null;

// FactCauseType
MERGE (n:SchemeType {scheme:1, name:"FactCauseType"})
SET n.exhaustive = false, n.description = null, n.display = "Fact Cause";

// FactValueType

MATCH (parent:SchemeType {name:"FactValueType", scheme:1}), (child:SchemeType {name:"GenderType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"FactValueType", scheme:1}), (child:SchemeType {name:"MaritalStatusType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"FactValueType", scheme:1}), (child:SchemeType {name:"EthnicityType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"FactValueType", scheme:1}), (child:SchemeType {name:"NationalityType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"FactValueType", scheme:1}), (child:SchemeType {name:"RaceType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"FactValueType", scheme:1}), (child:SchemeType {name:"OccupationType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"FactValueType", scheme:1}), (child:SchemeType {name:"ClanType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"FactValueType", scheme:1}), (child:SchemeType {name:"TribeType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"FactValueType", scheme:1}), (child:SchemeType {name:"CasteType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"FactValueType", scheme:1}), (child:SchemeType {name:"BranchType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"FactValueType", scheme:1}), (child:SchemeType {name:"AwardType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"FactValueType", scheme:1}), (child:SchemeType {name:"MilitaryAwardType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"FactValueType", scheme:1}), (child:SchemeType {name:"MilitaryDischargeType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"FactValueType", scheme:1}), (child:SchemeType {name:"MilitaryServiceType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"FactValueType", scheme:1}), (child:SchemeType {name:"OfficialPositionType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"FactValueType", scheme:1}), (child:SchemeType {name:"TransportType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"FactValueType", scheme:1}), (child:SchemeType {name:"ReligionType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

MATCH (parent:SchemeType {name:"FactValueType", scheme:1}), (child:SchemeType {name:"FactCauseType", scheme:1})
MERGE (child)<-[:HAS_TYPE]-(parent);

// -----------------------------------------------------------------------------
// 6. Triggers
// -----------------------------------------------------------------------------
// PARTICIPANT_IN

MATCH (edge:SchemeEntity {name:"EventRole", scheme:1}),
      (from:SchemeEntity {name:"Person", scheme:1}),
      (to:SchemeEntity {name:"Event", scheme:1}),
      (kind:SchemeType {name:"EventRoleType", scheme:1})
MERGE (t:SchemeTrigger {scheme:1, name:"PARTICIPANT_IN"})
SET t.via = true
MERGE (t)-[:ON_EDGE]->(edge)
MERGE (t)-[:FROM {field:"events"}]->(from)
MERGE (t)-[:TO {field:"events"}]->(to)
MERGE (t)-[:HAS_KIND {property:"type"}]->(kind);

// MEMBER_OF

MATCH (edge:SchemeEntity {name:"GroupRole", scheme:1}),
      (from:SchemeEntity {name:"Person", scheme:1}),
      (to:SchemeEntity {name:"Group", scheme:1}),
      (kind:SchemeType {name:"GroupRoleType", scheme:1})
MERGE (t:SchemeTrigger {scheme:1, name:"MEMBER_OF"})
SET t.via = true
MERGE (t)-[:ON_EDGE]->(edge)
MERGE (t)-[:FROM {field:"roles"}]->(from)
MERGE (t)-[:TO {field:"roles"}]->(to)
MERGE (t)-[:HAS_KIND {property:"type"}]->(kind);

// JURISDICTION_OF

MATCH (edge:SchemeEntity {name:"Jurisdiction", scheme:1}),
      (from:SchemeEntity {name:"Place", scheme:1}),
      (to:SchemeEntity {name:"PlaceReference", scheme:1}),
      (kind:SchemeType {name:"JurisdictionType", scheme:1})
MERGE (t:SchemeTrigger {scheme:1, name:"JURISDICTION_OF"})
SET t.via = true
MERGE (t)-[:ON_EDGE]->(edge)
MERGE (t)-[:FROM {field:"jurisdictions"}]->(from)
MERGE (t)-[:TO {field:"jurisdictions"}]->(to)
MERGE (t)-[:HAS_KIND {property:"type"}]->(kind);

// RELATIONSHIP

MATCH (owner:SchemeEntity {name:"Relationship", scheme:1}),
      (from:SchemeEntity {name:"Person", scheme:1}),
      (to:SchemeEntity {name:"Person", scheme:1}),
      (kind:SchemeType {name:"RelationshipType", scheme:1})
MERGE (t:SchemeTrigger {scheme:1, name:"RELATIONSHIP", entity:"Relationship"})
SET t.via = false 
MERGE (t)-[:ON_ENTITY]->(owner)
MERGE (t)-[:FROM {field:"person1"}]->(from)
MERGE (t)-[:TO {field:"person2"}]->(to)
MERGE (t)-[:HAS_KIND {property:"type"}]->(kind);