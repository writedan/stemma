# Classic GEDCOM and stemma-default

How `importGedcom` reads GEDCOM 5.5.1 and 5.5.5 files into stemma-default's records, and how `exportGedcom` writes them back as GEDCOM 5.5.1. The code is in `src/gedcom/`. This is the gate document phase 5b asks for (`phase-5b-gedcom-import.md`). It was written alongside the code rather than before it, at the owner's request, so it should be reviewed against what the code does.

GEDCOM 7 isn't supported (decided at the gate). A GEDCOM 7 file is refused with a message asking for 5.5.1, which every program that writes 7 can also write.

## Reading the file

| What | How |
|---|---|
| Upload | A `.ged` file, or a ZIP (including GEDZIP) holding one `.ged` and its photos. Photos can also be uploaded separately and named in the import's `media` map (`{ "grandpa.jpg": "<hash>" }`). |
| Characters | The bytes decide, not the header: a byte-order mark, UTF-16's zero bytes, or valid UTF-8 win; otherwise `CHAR ANSEL` means ANSEL, and anything else is read as Windows-1252, which can't fail. ANSEL's accents come before their letter, Unicode's after, so they are moved. All text is put in Unicode's composed form (NFC), so "é" is the same text however it arrived. A file that says one thing and is another is read as what it is, and the summary says so. |
| Lines | `level [@xref@] TAG [value]`. `CONC` joins and `CONT` starts a new line. A line that can't be read is skipped and reported with its line number; the rest carries on. A level that jumps (1 to 5) is treated as one deeper. Only a file that doesn't start with `0 HEAD` is refused. |
| Size | About 40 MB of `.ged`, because each step runs inside a plugin call that has 64 MiB of memory. That is several hundred thousand people. |

## Identifiers (D25)

| Record | Identifier |
|---|---|
| Any record with `_UID` | The `_UID` itself if it is already a URI (contains `:` and no spaces), as Stemma's own exports are; otherwise `urn:stemma:gedcom-uid:<UID>` |
| Any other record | `urn:stemma:gedcom:<key>:<xref>`, where `<key>` is a fingerprint of the program that wrote the file and the file's name |
| Place | `urn:stemma:gedcom:<key>:place:<fingerprint of the place's text>` |
| Photo written out in place (`OBJE` with `FILE`, not a pointer) | `urn:stemma:gedcom:<key>:media:<fingerprint of the structure>` |
| Author (`SOUR.AUTH`) | `urn:stemma:gedcom:<key>:author:<fingerprint of the name>` |
| ParentChild | `<family identifier>:<parent xref>:<child xref>` |
| `AFN` | an extra `External` identifier, `urn:stemma:afn:<AFN>` |
| `_FSFTID` (FamilySearch) | an extra `External` identifier, `https://www.familysearch.org/tree/person/details/<ID>` |

Before making any record, the import looks it up by its identifier, so importing the same file again makes nothing new (the summary counts what was already there). The file's name is part of the key, so a file renamed and imported again brings in a second copy of every record without a `_UID`. That's accepted (decided 2026-12-13): without the name, two different trees saved by the same program would mix. Places are per file, not shared between imports, so undoing one import never fails because another import's people stand in a place it made.

## Individuals: `INDI` → Person

| GEDCOM | stemma-default |
|---|---|
| `NAME John /Smith/ Jr` | Name → NameForm `fullText` "John Smith Jr". Parts come from `NPFX` (Prefix), `GIVN` (Given), `NICK` (Given, qualifier Familiar), `SPFX` (Surname, qualifier Particle), `SURN` (Surname), `NSFX` (Suffix); without those tags, from the slashes (before: Given, inside: Surname, after: Suffix). |
| `NAME.TYPE` | birth and maiden → BirthName; married → MarriedName; aka → AlsoKnownAs; nickname, religious, adopted, formal → their types; anything else → a note "Kind of name". |
| `NAME.FONE`, `NAME.ROMN` | further NameForms of the same Name |
| `_MARNM` | another Name of type MarriedName |
| `SEX M/F/X` | a Gender fact (Male, Female, Intersex). `U` adds nothing. |
| `RESN privacy`, `confidential` | `private` on the person's conclusion (the owner's decision: privacy belongs to conclusions, not people) |
| `RESN locked` | a note saying it was locked |
| `FAMC.PEDI` | how the child belongs to that family (below) |
| `FAMS` | nothing: families are read from `FAM` records |
| `OBJE` | the person's `subject.artifacts`, pointing at the photo's Media |
| `SOUR`, `NOTE` | citations and notes on the person's conclusion |
| `CHAN` | `attribution.modified` on the conclusion |
| `RIN` | not kept (a number the old program used internally); counted in the summary |
| `SUBM`, `ANCI`, `DESI` | not kept; counted |
| `_APID` (Ancestry) | a note "Found in an Ancestry record" with a working link to the record (`1,6061::32975734` → `https://search.ancestry.com/cgi-bin/sse.dll?indiv=1&dbid=6061&h=32975734`); one naming a whole database (`1,1265::0`) → "Ancestry collection", `https://www.ancestry.com/search/collections/1265/` |
| `_MTTAG` (Ancestry's tags, such as "Unverified" or "Hypothesis") | a note "Ancestry tag" with the tag's name |
| `MARR`, `DIV` and the other couple events written on a person (Ancestry does this) | facts on the person, as for a couple |
| settings only the old program used: `_PRIM`, `_CUTOUT`, `_PRIM_CUTOUT`, `_SCBK`, `_CROP`, `_POSITION`, `_PHOTO_RIN`, `_PARENTRIN`, `_FILESIZE`, `_TYPE`, and Ancestry's record keeping (`_OID`, `_CREA`, `_USER`, `_ENCR`, `_ORIG`, `_ATL`, `_CLON`, `_META`, `_WPID`, `_HPID`, `_TID`, `_PID`, `_MTYPE`, `_STYPE`, `_SIZE`, `_WDTH`, `_HGHT`, `_VISI`, `_ENV`, `_TREE`) | not kept; counted in the summary |
| everything else | a note "Kept from your old file", holding the GEDCOM lines |

## Events and attributes → Facts

Every fact keeps `DATE`, `PLAC`, and these, where present:

| GEDCOM | stemma-default |
|---|---|
| `AGE 40y 3m` | qualifier Age, as written (the schema's Age is now text, so "8m" and "40y 3m" fit) |
| `CAUS Fever` | qualifier Cause, from the user's FactCauseType list |
| `RELI` under an event | qualifier Religion, from the user's ReligionType list |
| `SOUR` with `PAGE`, `QUAY`, `DATA` | a Citation with a Page locator. Everything else said about that one use of the source becomes a note on the Citation itself, so it stays with the source it belongs to: `QUAY` ("Your old program rated “Boston Births” here as direct, primary evidence"; it isn't turned into a confidence, because a conclusion's confidence is about the conclusion, not each source), `DATA.TEXT`, `DATA.DATE`, `DATA.WWW`, `NOTE`, `EVEN`, and Ancestry's `_APID` links |
| `TYPE` (except where it names the event) | a note "Described as" |
| `AGNC`, `ADDR`, `PHON`, `EMAIL`, `FAX`, `WWW` | notes |
| `HUSB.AGE`, `WIFE.AGE` (family events) | notes "Husband's age", "Wife's age" |
| value of an event (`DEAT Y` is ignored; `RESI 12 High St` is kept) | a note "Described as" |

| GEDCOM (person) | Fact type |
|---|---|
| `BIRT` `CHR` `DEAT` `BURI` `CREM` `ADOP` `BAPM` `BARM` `BASM` `BLES` `CHRA` `CONF` `FCOM` `EMIG` `IMMI` `CENS` `PROB` `WILL` `RETI` `RESI` `EDUC` | Birth, Christening, Death, Burial, Cremation, Adoption, Baptism, BarMitzvah (both), Blessing, AdultChristening, Confirmation, FirstCommunion, Emigration, Immigration, Census, Probate, Will, Retirement, Residence, Education |
| `GRAD`, `_DEG` | Education, with a note "Graduation" or "Degree" |
| `_FUN` (Ancestry) | Funeral |
| `OCCU Carpenter` | Occupation, value from the user's OccupationType list |
| `RELI` | Religion, from ReligionType |
| `NATI` | Nationality, from NationalityType |
| `NATU` | Naturalization, from NationalityType; with no country, a Naturalization all the same (the country is optional in the schema) |
| `CAST` | Caste, from CasteType |
| `TITL` | OfficialPosition, from OfficialPositionType |
| `ORDN` | Ordination, from OfficialPositionType (its value, or its `TYPE`); with neither, an Ordination all the same |
| `DSCR`, `PROP`, `IDNO`, `SSN` | PhysicalDescription, Property, NationalId (both), with the text |
| `NCHI`, `NMR` | NumberOfChildren, NumberOfMarriages |
| `EVEN` / `FACT` with `TYPE Bar Exam` | a fact of the user's own type "Bar Exam", added under Personal Fact Type |
| `_MILT`, `_MILI` | MilitaryService, its value ("Army") from the user's MilitaryServiceType list; with no value (Ancestry usually gives none), a MilitaryService all the same |
| `BAPL` `CONL` `ENDL` `SLGC` `SLGS` (Latter-day Saints) | notes |

| GEDCOM (family) | Fact type on the Couple |
|---|---|
| `MARR` `DIV` `DIVF` `ENGA` `ANUL` `MARB` `MARL` `_SEPR` | Marriage, Divorce, DivorceFiling, Engagement, Annulment, MarriageBanns, MarriageLicense, Separation |
| `MARC`, `MARS` | MarriageContract, with the text (or "Marriage contract" / "Marriage settlement") |
| `NCHI` | NumberOfChildren |
| `EVEN` / `FACT` with `TYPE` | a fact of the user's own type, under Couple Fact Type |
| `RESI`, `CENS` and the rest | notes |

A fact that can't be made is kept whole as a note: one needing a value that has none (an `OCCU` with no occupation), a number that isn't one, or an `EVEN` without a `TYPE`. Military service, naturalization and ordination don't need theirs: the schema makes those details optional (`[value: … opt]`), because "he served" or "she was naturalized" is worth having even when the branch or country isn't known. A value given but too long for a list is kept as a note beside the fact.

### Words for the user's lists (D53–D55)

The values of open lists are the user's choices: occupations, religions, nationalities, castes, causes, titles and positions, kinds of military service, and the kinds of `EVEN`/`FACT`. A word is known when a choice has it as its name, label or spelling, ignoring capitals and spacing. A value longer than 40 characters or five words ("worked as a carpenter at the mill 1880–1890") isn't a list entry; it is kept as a note and listed in the summary. A word naming a choice that needs details of its own (an `EVEN` of type "Occupation") is kept as a note too.

## Families: `FAM` → Relationships

| Case | What is made |
|---|---|
| Both `HUSB` and `WIFE` | a Couple, person1 = `HUSB`, person2 = `WIFE`, with the family's facts, notes and citations |
| One parent | no Couple; the family's facts go on that parent |
| Each parent and each `CHIL` | a ParentChild from parent to child, with a fact saying how |
| No parents, two or more children | a Person named "Unknown parent", with a note saying why it is there and to use Merge once the parent is found, and a ParentChild from it to each child. This keeps the children together as brothers and sisters, and merging the placeholder into the real parent moves them all across. The summary says how many were added. |
| No parents, one child | nothing: the child loses nothing by standing alone |
| A child in several families | a ParentChild for every parent of every family |

How a child belongs comes from `CHIL._FREL` / `_MREL` (Family Tree Maker and Ancestry, per parent), else `INDI.FAMC.PEDI`, else `ADOP.FAMC`:

| Said | Fact |
|---|---|
| birth, natural, biological, nothing | BiologicalParent |
| adopted | AdoptiveParent |
| foster | FosterParent |
| step | StepParent |
| guardian | GuardianParent |
| sealing | no fact; a note "Sealed to this parent (Latter-day Saints)" |
| unknown | no fact |
| anything else | no fact; a note "Kind of parent" |

## Sources, repositories, notes, photos, places

| GEDCOM | stemma-default |
|---|---|
| `SOUR` record | Source: `TITL` and `ABBR` → titles; `AUTH` → authors (an Agent per name); `PUBL` → descriptions ("Published: …", with its `PLAC` and `DATE`); `TEXT` → citations; `REPO` → repository, with `CALN` as a note; `DATA` → a note; `OBJE` → artifacts; `NOTE` → notes; `CHAN` → attribution |
| `REPO` record | Agent: `NAME`, `ADDR` (`ADR1`–`ADR3`, `CITY`, `STAE`, `POST`, `CTRY`), `PHON` → `tel:`, `EMAIL` → `mailto:`, `WWW` → homepage; what isn't a valid address of its kind → a note |
| `NOTE` record or inline | Note on whatever points to it. Notes no one points to are counted in the summary. |
| `OBJE` record or inline | Artifact (Photograph, AudioRecording, VideoRecording or Document, by file type), with `TITL` as titles and a Media for each `FILE` that was uploaded. A `FILE` path is matched to the uploaded photo whose path ends the same way for the most folders, ignoring capitals and the kind of slash: the folders were on the old computer, so only the end of a path can match, but a ZIP keeps its folders, so `1900\john.jpg` and `1950\john.jpg` stay apart. A missing file is a note on the Artifact and listed in the summary. A `FILE` with no path (Ancestry leaves pictures out of the files it saves) gives an Artifact with its title and a note that the picture can be added later; the summary counts them, and a person the photo belonged to gets a note naming it. `_DSCR`, `DATE` and `PLAC` → notes. |
| `PLAC` text | Place, one per distinct text (ignoring capitals and spacing), with `MAP.LATI`/`LONG` as latitude and longitude. `PLAC.FORM` isn't kept (counted). |
| `SUBM`, `SUBN` | not kept; counted |
| other top-level records (`_TODO`, `_EVDEF`, …) | not kept; counted by tag |

## Dates

| GEDCOM | `host:date` |
|---|---|
| `21 MAR 1900`, `MAR 1900`, `1900` | `+1900-03-21`, `+1900-03`, `+1900` |
| `ABT`, `CAL`, `EST` | approximate: `A+1855` |
| `BEF 1900` / `AFT 1900` | `/+1900` / `+1900/` |
| `BET 1900 AND 1910`, `FROM 1900 TO 1910` | `+1900/+1910` |
| `FROM 1900`, `TO 1910` | `+1900/`, `/+1910` |
| `INT 1 JAN 1900 (New Year's Day)` | `+1900-01-01`; the phrase stays in `original` |
| `1700/01` (dual year) | the later year, `+1701` |
| `44 B.C.` | `-0044` |
| `@#DJULIAN@ 1 JAN 1700` | the Gregorian day, `+1700-01-11`; a Julian month or year alone is kept as it is |
| `@#DHEBREW@ 1 TSH 5785` | `+2024-10-03`; a month or year alone becomes the range of days it covers |
| `@#DFRENCH R@ 1 VEND 1` | `+1792-09-22`; likewise |
| everyday forms: "21 February 1959", "Oct 20, 1928", "23Jul1872", "Bef. Dec 1863", "about 1850", "1988-2009", and month names in German and French ("28 März 1886", "15 Okt 1821") | read as the GEDCOM forms above |
| numbers only: `1977-04-05`, `6/28/1969`, `28.6.1969` | read when only one day fits; `4/5/1977` (April or May?) isn't guessed |
| "Unknown" | `?`, with the text in `original`; not listed as a problem |
| anything else ("(about the war)", "18 Mar") | `?`, with the text in `original`; listed in the summary |

Every Date keeps the file's text as `original`. The converted value is for sorting and searching; screens should show the date as the file had it, with the converted date beside it, such as "18 Brumaire, Year 8 (9 November 1799)".

## The steps, the review and the summary

The import runs in steps (D38, D57), each a separate plugin call: **unzip** (a ZIP's files stored one by one), **decode** (the characters worked out, the decoded text stored, every record found), **collect** (2,000 records at a time, for words, places and how children belong), **review**, **places**, **records** (repositories, sources, photos, people; 500 at a time) and **links** (families; 200 at a time). The cursor holds the step, the position and the summary so far; what was learnt is a stored file.

**Review.** If any words are new, the import waits (`needs_review`) with:

```json
{ "title": "We found some words we haven't seen before",
  "explain": "…",
  "lists": [ { "plugin": "github.com/writedan/stemma-default", "type": "ReligionType", "label": "Religions",
               "words": [ { "words": "Roman Catholic", "count": 12, "suggest": "Catholic" } ] },
             { "plugin": "…", "type": "FactType", "under": "PersonalFact", "label": "Kinds of events in a person's life",
               "words": [ { "words": "Bar Exam", "count": 1 },
                          { "words": "NaturalizationPetition", "count": 1, "label": "Naturalization Petition" } ] } ] }
```

Some programs run words together (Ancestry writes "NaturalizationOathofAllegiance"). For those the question also offers a `label` with the spaces put back, which the app shows and lets the person change.

The app answers with `POST /imports/{id}/answers` and `{ "choices": [ { "plugin", "type", "words", "as": "new" | { "same": "<choice>" }, "under"?, "label"? } ] }`, one per word, each pre-filled with the suggestion or "new". A new choice is called by its `label` when one is given, and the file's own words become its spelling, so they still find it. A word left unanswered is kept as a note. Importing the same words again asks nothing.

**Summary**, at the end, in `GET /imports/{id}`: `{ "title", "lines": [ … ], "details": { … } }`. The lines are for the person, for example "We brought in 1,234 people, 300 families, 45 sources and 120 places.", "12 dates couldn't be understood, so we kept them as written. For example: …". `details` has the counts and up to 100 examples of each kind of problem.

## Export: `exportGedcom`

`POST /functions/github.com%2Fwritedan%2Fstemma-default/exportGedcom` with `{ "args": { "people"?: [_id], "include"?: "ancestors" | "descendants" | "both" | "none" } }`. With no people, the whole tree. The answer is `{ "file": <hash>, "name": "family-tree.ged" | "family-tree.zip", "people", "families", "notes": [ { "what", "count" } ] }`; the app downloads `GET /blobs/{file}` and saves it under `name`.

| stemma-default | GEDCOM 5.5.1 |
|---|---|
| Record identifiers | `_UID` (the Primary one) on people, families, sources and repositories |
| Name | `NAME Given /Particle Surname/ Suffix` with `NPFX`, `GIVN`, `NICK`, `SPFX`, `SURN`, `NSFX`, `TYPE` (birth, married, aka, else the label); other name forms → `ROMN` |
| Gender fact | `SEX M/F/X` |
| Facts | the tags in the tables above, read backwards. A user's own choice is written as its label: `OCCU Carpenter`, `RELI Roman Catholic`. A fact type with no tag → `EVEN` + `TYPE <label>`; one carrying a value with no tag → `FACT <value>` + `TYPE <label>` |
| Dates | `ABT`, `BEF`, `AFT`, `BET … AND …`, `B.C.`; a date that can't be written → `DATE (<original>)` |
| Places | `PLAC <name>` with `MAP`/`LATI`/`LONG` |
| Qualifiers | `AGE`, `CAUS`, `RELI`; others → `NOTE` |
| Citations | `SOUR @S1@` with `PAGE` and the citation's notes as `NOTE` (no `QUAY`: a conclusion's confidence isn't a rating of each source) |
| Notes | `NOTE`, split with `CONT`/`CONC` |
| `private` | `RESN privacy` |
| Couples | `FAM` with `HUSB` and `WIFE` (a woman, by her Gender fact, as `WIFE`) and the couple's facts |
| ParentChild | the child in the `FAM` of those parents (made if there is no Couple), with `FAMC … PEDI adopted / foster / birth` |
| Events a person shares (Event and EventRole) | the event's tag under the person, with a `NOTE Role: …` when not the principal |
| Groups | `NOTE Member of …` |
| Photos | `OBJE` records; the files go in the ZIP's `media` folder, named by their hash |
| Sources, repositories | `SOUR` (`TITL`, `AUTH`, `PUBL`, `TEXT`, `REPO`, `NOTE`), `REPO` (`NAME`, `PHON`, `EMAIL`, `WWW`) |

Photos in one export are limited to about 150 MB, because each byte is read twice (once for the ZIP's checksum) within one plugin call. Photos past that are left out and the answer's `notes` says so.
