# GEDCOM-X and Stemma's schema: how they differ

Status: **not a plan.** Written on 2026-12-12 as the draft mapping for a GEDCOM-X import and export, which were then dropped (`spec-amendments.md`, D50). Kept as a record of how stemma-default's schema departs from GEDCOM-X, field by field. The schema questions it raised are carried into `phase-5b-gedcom-import.md` where classic GEDCOM raises them too; the rest are closed. The **Q** marks refer to those questions as first drafted. Field names are wire names (camelCase). "GX" means standard GEDCOM-X; "Stemma" means `schema.scheme`.

## 1. General rules

### 1.1 Documents and references

- **Import** reads one GEDCOM-X JSON document: `persons`, `relationships`, `sourceDescriptions`, `agents`, `events`, `places`, `groups`, `documents`, plus the document's own `attribution`.
- GX references inside the file (`"#P-1"`, `{ "resource": "#P-1" }`, `descriptionId`) are resolved inside the file. A reference to something outside the file (a full URL) that names a record of the right kind by one of its identifiers is looked up by that identifier (D25). Anything else is reported in the import's summary and skipped.
- **Export** writes one document. Each record's GX `id` is its Stemma `_id`; references are `#<_id>`. The export holds the requested records plus everything they refer to (places, sources, agents, events, groups, artifacts), so the document is self-contained.

### 1.2 Identifiers (GEDCOMX-CHANGES: identifiers are required)

| GX identifier type | Stemma `IdentifierType` | Export back as |
|---|---|---|
| `http://gedcomx.org/Primary` | `Primary` | Primary |
| `http://gedcomx.org/Deprecated` | `Deprecated` | Deprecated |
| `http://gedcomx.org/Authority` | `External` | Authority |
| `http://gedcomx.org/Persistent` | `External` | Authority (**Q1**) |
| untyped | `External` | untyped |

- Every root Stemma record needs an identifier. A GX record with none gets a `Primary` identifier `urn:stemma:gedcomx:<first 16 hex of the file's SHA-256>:<GX id>`, so importing the same file twice creates nothing new (D25). **Q2:** an edited copy of the file then imports as new records; the alternative is to hash something stable in the document instead, which GX doesn't reliably have.
- On export, every identifier is written. The `urn:stemma:gedcomx:` identifiers are written too, so re-importing an export finds the same records.

### 1.3 Dates (GEDCOMX-CHANGES: dates)

GX `Date { original, formal }` ↔ Stemma `Date { original, value: host::date }`.

- **Import:** `formal` is converted to the stemma-date encoding. GX approximation (`A` before the whole date) becomes approximation of each simple date in it. GX recurring dates (`R3/+1900/P1Y`) become a recurring date whose anchor is the start and whose interval is the duration. Without `formal`, `original` is read as English text (as `host:date` parses). If neither reads, `value` is the unknown date and `original` keeps the text.
- **Export:** `value` → `formal`; `original` → `original`. Where Stemma says more than GX can, the GX form is the nearest wider one, and `original` keeps the words:
  - one end of a range approximate → the whole range approximate;
  - a recurring date anchored on a range → anchored on the range's start;
  - an unknown date → no `formal`.
- Round-trip equivalence compares dates by their span (`stemma_date::span`), not their text.

### 1.4 Attribution

GX `Attribution { contributor, modified, changeMessage, creator, created }` ↔ Stemma `Attribution { contributor, modified, changeMessage: TextValue, creator, created }`.

- `changeMessage` text ↔ `changeMessage.value`.
- Agents are referenced as in 1.1.
- Imports run with origin `import`, so the attribution hook doesn't touch imported records: what the file says is kept.
- A bearer (see the plugin's attribution hook) with no attribution of its own takes the document's `attribution`. On export the document's `attribution` is the exporting user's Agent and the time of export.
- GX `Source` and `Agent` records have attribution; Stemma's `Source` and `Agent` don't (**Q3**).

### 1.5 Stemma-only data

Stemma holds some things GX can't (lists where GX has one value, edges with extra fields). On export these go in extension properties named `stemma:<field>` on the GX object, which other GEDCOM-X readers ignore, so a Stemma → GX → Stemma trip loses nothing. Each is listed below.

## 2. Person

| GX `Person` | Stemma `Person` |
|---|---|
| `id` | identifiers, see 1.2 |
| `identifiers` | `subject.identifiers` |
| `lang`, `confidence`, `attribution`, `sources`, `analysis`, `notes` | `subject.conclusion.*` (section 8) |
| `media` | `subject.artifacts` (section 7) |
| `evidence` | not kept (GEDCOMX-CHANGES); each is reported in the import's summary |
| `extracted`, `private`, `living` | not kept (**Q4**) |
| `gender` | a `Fact` of type `Gender` (below) |
| `names` | `names` |
| `facts` | `facts` (section 4) |
| (events the person is in, from GX `Event.roles`) | `events`, via `EventRole` (section 5) |
| (groups, from GX `Group.roles`) | `roles`, via `GroupRole` (section 6) |

**Gender (GEDCOMX-CHANGES).** Import: `gender.type` Male, Female or Intersex → a `Fact { type: { variant: "Gender", payload: { value: Male | Female | Intersex } } }` with the gender's own conclusion fields; `Unknown` → no fact. Export: the first `Gender` fact → `gender`; any further `Gender` facts → `stemma:genderFacts`.

### 2.1 Names

| GX | Stemma |
|---|---|
| `Name.type` (`http://gedcomx.org/BirthName` …) | `Name.type` (same names) |
| `Name.date` | `Name.date` |
| `Name.nameForms` | `Name.nameForms` |
| `NameForm.lang`, `fullText` | `NameForm.lang`, `fullText` |
| `NamePart.type` (Prefix, Suffix, Given, Surname) | `NamePart.type` |
| `NamePart.value` | `NamePart.value` |
| `NamePart.qualifiers[].name` | `NamePart.qualifiers` variant of the same name |
| `RootName` qualifier `value` | `RootName { value }` |
| Name conclusion fields | `Name.conclusion` |

A GX name with no name forms gets one empty `NameForm` (Stemma requires one); export leaves an empty form out.

## 3. Relationship

| GX `Relationship` | Stemma `Relationship` |
|---|---|
| `type` Couple, ParentChild | `type` Couple, ParentChild |
| `type` AncestorDescendant | `AncestorDescendant` |
| `type` EnslavedBy | `EnslaverOf` (**Q5**: which way round) |
| `type` Godparent | `GodparentOf` |
| other type URIs | no type; the URI goes in a note, see 4.3 |
| `person1`, `person2` | `person1`, `person2` (ParentChild: person1 is the parent) |
| `facts` | `facts`, from the `CoupleFact` or `ParentChildFact` group (section 4) |
| subject and conclusion fields | `subject.*` as for Person |

## 4. Facts

### 4.1 Fact types (hierarchical `FactType`)

GX `Fact.type` `http://gedcomx.org/<Name>` → the variant `<Name>` in the group that fits the owner: `PersonalFact` on a Person, `CoupleFact` on a Couple relationship, `ParentChildFact` on a ParentChild relationship. A name that exists only in another group (for example a couple fact on a Person) is taken from that group. `BatMitzvah` → `BarMitzvah` (the schema says it includes bat mitzvah); export writes `BarMitzvah`, and equivalence treats the two as one. GX `GenderChange` and `Living` have no Stemma variant: see 4.3.

### 4.2 Fact values and payload variants

GX `Fact.value` is text. A Stemma variant that carries a payload takes it from that text:

| Payload type | From GX `value` | Back to GX `value` |
|---|---|---|
| `host::int` (GenerationNumber, MultipleBirth, NumberOfChildren, NumberOfMarriages, ChildOrder) | the number in the text | the number |
| `host::language` (Language) | the text, if it is a language tag | the tag |
| `TextValue` (AncestralPoem, Medical, NationalId, PhysicalDescription, Property, MarriageContract) | `{ value, lang: the fact's lang }` | its value |
| closed choice (Gender, MaritalStatus, MilitaryDischarge) | the variant whose name or label matches, ignoring case | the variant's name |
| `Group ref` (EducationEnrollment, Graduation, Mission) | **Q6** | the group's first name |
| empty open type (Occupation, Religion, Ethnicity, Nationality, Race, Clan, Tribe, Caste, Branch, Award, MilitaryAward, MilitaryService, OfficialPosition) | **Q7: blocked** | |

A value that can't be read into its payload is kept as a Note on the fact (4.3).

### 4.3 What doesn't fit

Anything a fact can't hold is kept as a `Note` on its conclusion, titled "From the imported file", so nothing is dropped without trace; the import's summary counts them. This covers unknown fact types (**Q8**), unreadable values, and qualifiers that don't fit.

### 4.4 Other fact fields

| GX | Stemma |
|---|---|
| `date` | `date` (1.3) |
| `place` | `place` (section 9) |
| `qualifiers` Age | `Age { value: host::int }`: whole years; text such as "8m" or "40y 3m" → **Q9** |
| `qualifiers` Cause, Religion, Transport | **Q7** (their payload types are empty) |
| `qualifiers` NonConsensual | `NonConsensual` |
| conclusion fields | `conclusion` |

## 5. Event and EventRole (a `via` edge)

GX keeps roles on the Event; Stemma keeps them on the Person, as an `EventRole` edge to the Event.

| GX | Stemma |
|---|---|
| `Event.type` | `Event.type` (same names; `BatMitzvah` → `BarMitzvah`) |
| `Event.date`, `Event.place` | `Event.date`, `Event.place` |
| `Event` subject and conclusion fields | `Event.subject.*` |
| `Event.roles[i] { person, type, details, …conclusion }` | on that person: `events += { edge: { type, details: { value: details }, conclusion }, target: the Event }` |
| (none) | `EventRole.title` → export `stemma:title` on the role |

Export gathers every `EventRole` edge whose target is the Event into `Event.roles`, with `person` = the edge's owner. A role whose person isn't in the export pulls that person in (1.1).

## 6. Group, GroupRole (a `via` edge) and GroupReference

| GX `Group` | Stemma `Group` |
|---|---|
| `names` | `names` |
| `date` | `date` |
| `place` (one PlaceReference) | `places` (a list). Export: the first → `place`, the rest → `stemma:places` |
| `roles[i] { person, type, date, details, …conclusion }` | on that person: `roles += { edge: { type, date, details: { value: details }, conclusion }, target: the Group }`; `type` is **Q7** (GroupRoleType is empty) |
| (none) | `parent` (GroupReference list) → `stemma:parents` |
| subject and conclusion fields | `subject.*` |

`GroupRole.title` → `stemma:title`, as for EventRole.

## 7. Sources, artifacts and media

### 7.1 SourceDescription ↔ Source / Artifact / Media

Every GX `SourceDescription` becomes a Stemma `Source`. One that describes a thing in itself, rather than a publication (`resourceType` PhysicalArtifact or DigitalArtifact, or a `mediaType`), also becomes an `Artifact`, and the Source cites it through `artifacts`.

| GX `SourceDescription` | Stemma |
|---|---|
| `identifiers` | `Source.identifiers` |
| `citations[]` (lang, value) | **Q10** (Source has no citation text) |
| `titles` | `Source.titles` |
| `descriptions` | `Source.descriptions` |
| `about` | `Source.about` |
| `mediator`, `publisher`, `authors`, `repository` | the same, as Agent refs |
| `componentOf` | `Source.componentOf` (the referenced description's Source) |
| `rights` (a list) | `Source.rights` (one): the first; the rest are reported in the import's summary (**Q3**) |
| `created`, `modified`, `published` (timestamps) | `Source.created`, `modified`, `published` (`Date`): the day of the timestamp. Export: the start of the date's span |
| `sources` (what this was derived from) | `Source.artifacts` when the target is an artifact (7.3); otherwise **Q3** |
| `notes`, `analysis`, `attribution`, `coverage`, `sortKey`, `titleLabel`, `version`, `descriptorRef` | **Q3** |
| `resourceType` Collection, Record | (Source only) |
| `resourceType` PhysicalArtifact | `Artifact.type = Document` |
| `resourceType` DigitalArtifact, or a `mediaType` | `Artifact.type` from the media type: `image/*` Photograph, `audio/*` AudioRecording, `video/*` VideoRecording, `text/html` Website, anything else Document |
| `mediaType` | `Media.mime` |
| the file itself | `Media.data` (**Q11**) |

### 7.2 Media types

`Media.types` (SourceCapture, Transcription, Translation, Abstract) has no GX field; export writes `stemma:representation`.

### 7.3 ArtifactReference (Source → Artifact)

`Source.artifacts[i] = ArtifactReference { artifact, media, attribution, qualifiers }` ↔ an entry of `SourceDescription.sources` pointing at the artifact's own SourceDescription, with the reference's `qualifiers`.

### 7.4 MediaReference (Subject → Media)

GX `Subject.media[i]` (a SourceReference to a digital SourceDescription) ↔ `subject.artifacts[i] = MediaReference { target: that artifact's Media, qualifiers, attribution }`. `artifact` is derived and not exported.

### 7.5 Region qualifiers

| GX qualifier (`value`) | Stemma `RegionQualifier` |
|---|---|
| CharacterRegion (`start,end`) | `CharacterRegion { start, end }` |
| RectangleRegion (`x1,y1,x2,y2`, fractions of the image) | `RectangleRegion { point1, point2 }`: **Q12** (Stemma says pixels and uses `host::point`, a latitude and longitude) |
| TimeRegion (`start,end`) | `TimeRegion { start, end }` in milliseconds |
| Page (`n`) | `PageRegion { start: n, end: n }`; a PageRegion of several pages exports as `stemma:pages` |

## 8. Conclusions, citations and notes

| GX `Conclusion` | Stemma `Conclusion` |
|---|---|
| `lang` | `lang` |
| `confidence` (`http://gedcomx.org/High` …) | `confidence` (same names) |
| `attribution` | `attribution` (1.4) |
| `sources[]` (SourceReference) | `sources[]` (Citation): `{ source: the description's Source, locator, attribution }`. A `Page` qualifier → `Locator { type: Page, value }`; region qualifiers → as in 7.5, on a new ArtifactReference? **Q13** |
| `analysis` (one Document) | `analyses` (a list of Artifact refs): the Document → an `Artifact { type: Document }` with its text as a Media (**Q11**). Export: the first → `analysis`, the rest → `stemma:analyses` |
| `notes[]` `{ lang, subject, text, attribution }` | `notes[]` `{ lang, title, text, attribution }` |

GX `Note.subject` ↔ Stemma `Note.title`.

## 9. Places

| GX `PlaceDescription` | Stemma `Place` |
|---|---|
| `names` | `names` |
| `type` (a URI) | `type`: **Q7** (PlaceType is empty) |
| `place` (a URI for the place elsewhere) | an `External` identifier |
| `jurisdiction` (one) | `jurisdictions += { edge: { conclusion: {} }, target: PlaceReference { place: the parent } }` |
| (none) | further jurisdictions, their types and dates → `stemma:jurisdictions` (**Q14**) |
| `latitude`, `longitude` | `latitude`, `longitude` |
| `temporalDescription` | `temporalDescription` |
| `spatialDescription` | `spatialDescription` (its URI) |
| subject and conclusion fields | `subject.*` |
| (none) | `address` → `stemma:address` |

**PlaceReference on facts and events.** GX `{ original, description }` ↔ Stemma `place: Place ref`.

- With `description`: the described Place. `original`, if it isn't one of that place's names, is lost (**Q15**).
- With only `original`: one Place per distinct text, found again by the identifier `urn:stemma:place:<hash of the text>`, so identical text is one Place (as phase 5b does for GEDCOM).

## 10. Agents

| GX `Agent` | Stemma `Agent` |
|---|---|
| `identifiers` | `identifiers` |
| `names` | `names` |
| `homepage`, `openid` | `homepage`, `openid` (their URIs) |
| `accounts[] { serviceHomepage, accountName }` | `accounts` |
| `emails[]`, `phones[]` (`mailto:`, `tel:` references) | `emails`, `phones` (the URIs) |
| `addresses[]` | `addresses`; GX `stateOrProvince` ↔ `province`; GX `value` (the whole address as text) **Q16** |
| `person` | `person` |

## 11. What import does with the GEDCOMX-CHANGES items

| Change | Import | Export |
|---|---|---|
| Identifiers required | 1.2 | all written |
| Dates | 1.3 | 1.3 |
| Gender is a fact | section 2 | section 2 |
| `evidence` removed | reported, not kept | none |

## 12. Questions it raised, and where they went

- Lists declared empty (occupation, religion, place type and the rest): users now grow them with their own choices (D52–D55).
- Plugins storing files: D56.
- `living` and `private`, citation text on sources, notes and attribution on sources and agents, partial ages, which way round `EnslaverOf` is, and whether `RelationshipType` is closed: open questions in `phase-5b-gedcom-import.md`.
- The rest (identifier types, rectangle regions, jurisdictions, place wording, one-line addresses, XML) concerned GEDCOM-X only and are closed.
