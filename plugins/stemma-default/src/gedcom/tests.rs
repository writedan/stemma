/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

use super::import::step;
use super::lines;
use crate::host::fake::Fake;
use stemma_plugin_sdk::{json, Step, Value};

pub const SAMPLE: &str = "0 HEAD
1 SOUR FTM
2 NAME Family Tree Maker
1 GEDC
2 VERS 5.5.1
1 CHAR UTF-8
1 FILE smith.ged
0 @I1@ INDI
1 _UID 4A6F686E
1 NAME John /Smith/ Jr
2 NICK Jack
2 GIVN John
2 SURN Smith
2 NSFX Jr
1 SEX M
1 BIRT
2 DATE ABT 1850
2 PLAC Boston, Suffolk, Massachusetts, USA
3 MAP
4 LATI N42.36
4 LONG W71.06
2 SOUR @S1@
3 PAGE p. 12
3 QUAY 3
1 OCCU Carpenter
2 DATE 1880
1 RELI Roman Catholic
1 EVEN
2 TYPE Bar Exam
2 DATE 1875
1 DEAT
2 DATE sometime after the war
2 CAUS Fever
1 _APID 1,7602::1234
1 NOTE @N1@
1 OBJE @O1@
1 FAMS @F1@
1 FAMS @F3@
1 RESN privacy
0 @I2@ INDI
1 NAME Mary /Jones/
2 TYPE maiden
1 SEX F
1 OCCU worked as a seamstress at the mill from 1870 to 1880
1 FAMS @F1@
0 @I3@ INDI
1 NAME Tom /Smith/
1 SEX M
1 FAMC @F1@
2 PEDI adopted
0 @I4@ INDI
1 NAME Ann /Smith/
1 FAMC @F1@
0 @F1@ FAM
1 HUSB @I1@
1 WIFE @I2@
1 CHIL @I3@
1 CHIL @I4@
2 _MREL Step
1 MARR
2 DATE 12 JUN 1875
2 PLAC Boston, Suffolk, Massachusetts, USA
0 @F3@ FAM
1 HUSB @I1@
1 MARR
2 DATE 1890
0 @S1@ SOUR
1 TITL Boston Births
1 AUTH City Clerk
1 REPO @R1@
2 CALN 12/34
0 @R1@ REPO
1 NAME Boston Archives
1 PHON +1 617 555 0100
0 @N1@ NOTE A carpenter
1 CONT by trade.
0 @O1@ OBJE
1 FILE C:\\Pictures\\john.jpg
2 FORM jpg
2 TITL John in 1880
0 @O2@ OBJE
1 FILE missing.jpg
2 FORM jpg
not a real line
0 TRLR
";

fn religions() -> Value {
    json!({ "choices": [ { "name": "Catholic", "label": "Catholic", "spellings": [] } ] })
}

fn fake(file: &str) -> Fake {
    let mut h = Fake::default();
    h.files.push(("upload".into(), file.as_bytes().to_vec()));
    h.files.push(("photo".into(), vec![0xFF, 0xD8]));
    h.lists.push(("ReligionType".into(), religions()));
    h.lists.push(("FactType".into(), json!({ "choices": [ { "name": "PersonalFact", "label": "Personal Fact Type", "spellings": [], "choices": [ { "name": "Birth", "label": "Birth", "spellings": [] }, { "name": "Occupation", "label": "Occupation", "spellings": [], "details": true } ] } ] })));
    h
}

fn input(h: &Fake, answers: Value) -> Value {
    let size = h.files.iter().find(|(n, _)| n == "upload").map(|(_, d)| d.len()).unwrap_or(0);
    let media = if h.files.iter().any(|(n, _)| n == "photo") { json!({ "john.jpg": "photo" }) } else { json!({}) };
    json!({ "hash": "upload", "size": size, "text": null, "name": "smith.ged", "media": media, "answers": answers })
}

fn fails(h: &mut Fake) -> String {
    let mut cursor = None;
    loop {
        let i = input(h, Value::Null);
        match step(h, cursor.clone(), &i) {
            Ok(Step::More(c)) => cursor = Some(c),
            Ok(other) => panic!("expected it to be refused, got {other:?}"),
            Err(e) => return e.message,
        }
    }
}

/// Runs steps until the import asks or finishes, and checks everything it
/// made against the schema.
fn run(h: &mut Fake, mut cursor: Option<String>, answers: Value) -> (Option<String>, Step) {
    loop {
        let i = input(h, answers.clone());
        match step(h, cursor.clone(), &i).unwrap() {
            Step::More(c) => cursor = Some(c),
            other => {
                valid(h);
                return (cursor, other);
            }
        }
    }
}

fn valid(h: &Fake) {
    let schema = super::check::schema();
    let mut problems = Vec::new();
    for c in &h.calls {
        let Some(rest) = c.strip_prefix("create ") else { continue };
        let (entity, json) = rest.split_once(' ').unwrap();
        let v: Value = stemma_plugin_sdk::serde_json::from_str(json).unwrap();
        problems.extend(super::check::payload(&schema, entity, &v));
    }
    problems.sort();
    problems.dedup();
    assert!(problems.is_empty(), "the server would refuse these:\n{}", problems.join("\n"));
}

fn created<'a>(h: &'a Fake, entity: &str) -> Vec<Value> {
    let prefix = format!("create {entity} ");
    h.calls.iter().filter_map(|c| c.strip_prefix(&prefix)).map(|p| stemma_plugin_sdk::serde_json::from_str(p).unwrap()).collect()
}

fn person<'a>(people: &'a [Value], name: &str) -> &'a Value {
    people.iter().find(|p| p["names"][0]["nameForms"][0]["fullText"] == json!(name)).unwrap_or_else(|| panic!("no {name}"))
}

fn import_all(h: &mut Fake) -> Value {
    let (_, asked) = run(h, None, Value::Null);
    let Step::Ask(cursor, questions) = asked else { panic!("expected questions, got {asked:?}") };
    h.lists.retain(|(t, _)| t != "ReligionType" && t != "OccupationType");
    h.lists.push(("ReligionType".into(), json!({ "choices": [ { "name": "Catholic", "label": "Catholic", "spellings": ["Roman Catholic"] } ] })));
    h.lists.push(("OccupationType".into(), json!({ "choices": [ { "name": "Carpenter", "label": "Carpenter", "spellings": [] } ] })));
    let answers = json!({ "choices": [
        { "plugin": super::PLUGIN, "type": "ReligionType", "words": "Roman Catholic", "as": { "same": "Catholic" }, "choice": "Catholic" },
        { "plugin": super::PLUGIN, "type": "OccupationType", "words": "Carpenter", "as": "new", "choice": "Carpenter" }
    ] });
    let (_, done) = run(h, Some(cursor), answers);
    let Step::Done(Some(summary)) = done else { panic!("expected the end, got {done:?}") };
    json!({ "questions": questions, "summary": summary })
}

#[test]
fn a_file_is_read_reviewed_and_brought_in() {
    let mut h = fake(SAMPLE);
    let out = import_all(&mut h);
    let q = &out["questions"]["lists"];
    let list = |ty: &str| q.as_array().unwrap().iter().find(|l| l["type"] == json!(ty)).cloned().unwrap_or(Value::Null);
    assert_eq!(list("ReligionType")["words"], json!([ { "words": "Roman Catholic", "count": 1, "suggest": "Catholic" } ]));
    assert_eq!(list("OccupationType")["words"], json!([ { "words": "Carpenter", "count": 1 } ]), "the long occupation isn't asked about");
    assert_eq!(list("FactType")["under"], json!("PersonalFact"));
    assert_eq!(list("FactType")["words"][0]["words"], json!("Bar Exam"));
    assert!(list("FactCauseType")["words"][0]["words"] == json!("Fever"));

    let places = created(&h, "Place");
    assert_eq!(places.len(), 1, "the same place text is one place");
    assert_eq!(places[0]["latitude"], json!(42.36));
    assert_eq!(places[0]["longitude"], json!(-71.06));

    let people = created(&h, "Person");
    assert_eq!(people.len(), 4);
    let john = person(&people, "John Smith Jr");
    assert_eq!(john["subject"]["identifiers"][0]["value"], json!("urn:stemma:gedcom-uid:4A6F686E"));
    assert_eq!(john["subject"]["conclusion"]["private"], json!(true));
    let parts = &john["names"][0]["nameForms"][0]["parts"];
    assert!(parts.as_array().unwrap().contains(&json!({ "type": "Given", "value": "Jack", "qualifiers": ["Familiar"] })), "{parts}");
    let facts = john["facts"].as_array().unwrap();
    let fact = |pred: &dyn Fn(&Value) -> bool| facts.iter().find(|f| pred(&f["type"])).cloned();
    let birth = fact(&|t| t == "Birth").unwrap();
    assert_eq!(birth["date"], json!({ "original": "ABT 1850", "value": "A+1850" }));
    assert!(birth["place"]["identifier"].as_str().unwrap().contains(":place:"));
    assert_eq!(birth["conclusion"]["sources"][0]["locator"][0]["value"]["value"], json!("p. 12"));
    assert!(birth["conclusion"].get("confidence").is_none(), "a GEDCOM rating isn't a confidence");
    assert!(birth["conclusion"]["sources"][0]["notes"].to_string().contains("rated \u{201c}Boston Births\u{201d} here as direct, primary evidence"), "the rating stays with its citation: {}", birth["conclusion"]);
    assert!(birth["conclusion"]["sources"][0]["source"]["identifier"].as_str().unwrap().ends_with(":S1"));
    assert_eq!(fact(&|t| t["variant"] == json!("Occupation")).unwrap()["type"]["payload"]["value"], json!("Carpenter"));
    assert_eq!(fact(&|t| t["variant"] == json!("Religion")).unwrap()["type"]["payload"]["value"], json!("Roman Catholic"));
    assert_eq!(fact(&|t| t["variant"] == json!("Gender")).unwrap()["type"]["payload"]["value"], json!("Male"));
    let death = fact(&|t| t == "Death").unwrap();
    assert_eq!(death["date"]["value"], json!("?"), "unreadable dates are kept as written");
    assert_eq!(death["conclusion"]["notes"][0], json!({ "title": "Cause", "text": "Fever" }), "unanswered words become notes");
    assert!(fact(&|t| t == "Marriage").is_some(), "a family with one parent puts its facts on that parent");
    let notes = john["subject"]["conclusion"]["notes"].to_string();
    assert!(notes.contains("Bar Exam"), "an event whose kind wasn't added is kept as a note: {notes}");
    assert!(notes.contains("Found in an Ancestry record") && notes.contains("dbid=7602&h=1234"), "Ancestry links are made into links: {notes}");
    assert!(notes.contains("A carpenter\\nby trade."), "{notes}");

    let mary = person(&people, "Mary Jones");
    assert_eq!(mary["names"][0]["type"], json!("BirthName"));
    assert!(mary["subject"]["conclusion"]["notes"].to_string().contains("seamstress"));

    let rels = created(&h, "Relationship");
    let couples: Vec<&Value> = rels.iter().filter(|r| r["type"] == json!("Couple")).collect();
    assert_eq!(couples.len(), 1);
    assert_eq!(couples[0]["facts"][0]["date"]["value"], json!("+1875-06-12"));
    let kinds: Vec<(String, Value)> = rels
        .iter()
        .filter(|r| r["type"] == json!("ParentChild"))
        .map(|r| (r["subject"]["identifiers"][0]["value"].as_str().unwrap().rsplit(':').take(2).collect::<Vec<_>>().join("<"), r["facts"][0]["type"].clone()))
        .collect();
    assert_eq!(kinds.len(), 4);
    assert!(kinds.contains(&("I3<I1".into(), json!("AdoptiveParent"))), "{kinds:?}");
    assert!(kinds.contains(&("I4<I1".into(), json!("BiologicalParent"))), "{kinds:?}");
    assert!(kinds.contains(&("I4<I2".into(), json!("StepParent"))), "{kinds:?}");

    let sources = created(&h, "Source");
    assert_eq!(sources[0]["titles"], json!([ { "value": "Boston Births" } ]));
    assert!(sources[0]["repository"]["identifier"].as_str().unwrap().ends_with(":R1"));
    let agents = created(&h, "Agent");
    assert!(agents.iter().any(|a| a["phones"] == json!(["tel:+16175550100"])));
    assert!(agents.iter().any(|a| a["names"] == json!([ { "value": "City Clerk" } ])));
    let art = created(&h, "Artifact");
    assert_eq!(art.len(), 2);
    assert_eq!(art[0]["media"][0], json!({ "mime": "image/jpeg", "data": "photo", "types": ["SourceCapture"] }));
    assert_eq!(art[0]["type"], json!("Photograph"));

    let s = &out["summary"];
    let text = s["lines"].to_string();
    assert!(text.contains("4 people, 2 families, 1 source, 1 place and 2 photos and documents"), "{text}");
    assert!(text.contains("“Roman Catholic” as Catholic"), "{text}");
    assert!(text.contains("sometime after the war"), "{text}");
    assert!(text.contains("missing.jpg"), "{text}");
    assert!(text.contains("line 84"), "{text}");
    assert!(text.contains("words that aren't in your lists (2)"), "{text}");
    assert_eq!(s["details"]["added"], json!(["Carpenter"]));
}

#[test]
fn importing_again_makes_nothing_new() {
    let mut h = fake(SAMPLE);
    import_all(&mut h);
    let before = h.writes().iter().filter(|c| c.starts_with("create")).count();
    let (_, done) = run(&mut h, None, Value::Null);
    let Step::Ask(cursor, _) = done else { panic!("{done:?}") };
    let (_, done) = run(&mut h, Some(cursor), json!({}));
    let Step::Done(Some(summary)) = done else { panic!("{done:?}") };
    let after = h.writes().iter().filter(|c| c.starts_with("create")).count();
    assert_eq!(before, after, "nothing new is made");
    assert!(summary["details"]["already"].as_u64().unwrap() > 10);
    assert_eq!(summary["details"]["families"], json!(0));
    assert_eq!(summary["title"], json!("Nothing new to bring in"));
    assert!(summary["lines"][0].as_str().unwrap().starts_with("Everything in this file was already in your tree"), "{summary}");
}

#[test]
fn files_that_arent_gedcom_are_refused() {
    assert!(fails(&mut fake("hello, world")).contains("doesn't look like a GEDCOM file"));
    assert!(fails(&mut fake("0 HEAD\n1 GEDC\n2 VERS 7.0\n0 TRLR\n")).contains("GEDCOM 7"));
    let z = super::zip::write(&[("photo.jpg".into(), vec![1])]);
    let mut h = Fake::default();
    h.files.push(("upload".into(), z));
    assert!(fails(&mut h).contains("no family tree file"));
}

#[test]
fn a_zip_brings_its_photos() {
    let z = super::zip::write(&[("tree/smith.ged".into(), SAMPLE.as_bytes().to_vec()), ("tree/photos/JOHN.JPG".into(), vec![1, 2, 3])]);
    let mut h = Fake::default();
    h.files.push(("upload".into(), z));
    h.lists.push(("ReligionType".into(), religions()));
    let (_, asked) = run(&mut h, None, Value::Null);
    let Step::Ask(cursor, _) = asked else { panic!() };
    run(&mut h, Some(cursor), json!({}));
    let art = created(&h, "Artifact");
    let stored = art[0]["media"][0]["data"].as_str().unwrap().to_string();
    assert_eq!(h.files.iter().find(|(n, _)| *n == stored).unwrap().1, vec![1, 2, 3]);
}

#[test]
fn ansel_files_import_with_accents() {
    let mut bytes = b"0 HEAD\n1 CHAR ANSEL\n0 @I1@ INDI\n1 NAME Ren".to_vec();
    bytes.extend([0xE2, b'e', b' ', b'/', b'M', 0xE8, b'u', b'l', b'l', b'e', b'r', b'/', b'\n']);
    bytes.extend(b"0 TRLR\n");
    let mut h = Fake::default();
    h.files.push(("upload".into(), bytes));
    let (_, done) = run(&mut h, None, Value::Null);
    assert!(matches!(done, Step::Done(_)), "{done:?}");
    let people = created(&h, "Person");
    assert_eq!(people[0]["names"][0]["nameForms"][0]["fullText"], json!("Ren\u{e9} M\u{fc}ller"));
}

#[test]
fn an_export_reads_back() {
    let mut h = Fake::default();
    let person = |id: &str, name: &str, given: &str, sex: &str| {
        json!({
            "_id": id,
            "subject": { "identifiers": [ { "type": "Primary", "value": format!("urn:uuid:{id}") } ], "conclusion": { "notes": [ { "text": "Remembered fondly" } ] } },
            "names": [ { "conclusion": {}, "nameForms": [ { "fullText": name, "parts": [ { "type": "Given", "value": given }, { "type": "Surname", "value": "Smith" } ] } ] } ],
            "facts": [
                { "type": { "_id": "g", "variant": "Gender", "payload": { "value": sex } } },
                { "type": "Birth", "date": { "original": "ABT 1850", "value": "A+1850" }, "place": { "_id": "boston" }, "conclusion": { "sources": [ { "source": { "_id": "src" }, "locator": [ { "type": "Page", "value": { "value": "p. 12" } } ], "notes": [ { "title": "Web page", "text": "https://example.org/1" } ] } ], "confidence": "High" } },
                { "type": { "_id": "o", "variant": "Occupation", "payload": { "value": "Carpenter" } }, "qualifiers": [ { "_id": "q", "variant": "Age", "payload": { "value": "30" } } ] },
                { "type": "BarExam" }
            ]
        })
    };
    h.searches.push(("search Person".into(), json!({ "items": [ person("p1", "John Smith", "John", "Male"), person("p2", "Mary Smith", "Mary", "Female"), person("p3", "Tom Smith", "Tom", "Male") ], "next": null })));
    h.searches.push(("search Relationship".into(), json!({ "items": [
        { "_id": "r1", "type": "Couple", "person1": { "_id": "p2" }, "person2": { "_id": "p1" }, "facts": [ { "type": "Marriage", "date": { "value": "+1875-06-12" } } ], "subject": { "identifiers": [ { "value": "urn:uuid:r1" } ], "conclusion": {} } },
        { "_id": "r2", "type": "ParentChild", "person1": { "_id": "p1" }, "person2": { "_id": "p3" }, "facts": [ { "type": "AdoptiveParent" } ] },
        { "_id": "r3", "type": "ParentChild", "person1": { "_id": "p2" }, "person2": { "_id": "p3" }, "facts": [ { "type": "AdoptiveParent" } ] }
    ], "next": null })));
    h.searches.push(("search Place".into(), json!({ "items": [ { "_id": "boston", "names": [ { "value": "Boston" } ], "latitude": 42.36, "longitude": -71.06 } ] })));
    h.searches.push(("search Source".into(), json!({ "items": [ { "_id": "src", "identifiers": [ { "value": "urn:uuid:src" } ], "titles": [ { "value": "Boston Births" } ] } ] })));
    h.lists.push(("OccupationType".into(), json!({ "choices": [ { "name": "Carpenter", "label": "Carpenter (wood)", "spellings": [] } ] })));
    h.lists.push(("FactType".into(), json!({ "choices": [ { "name": "PersonalFact", "label": "Personal", "choices": [ { "name": "BarExam", "label": "Bar Exam" } ] } ] })));
    let out = super::export::export(&mut h, &json!({})).unwrap();
    assert_eq!(out["name"], json!("family-tree.ged"));
    let file = out["file"].as_str().unwrap();
    let text = String::from_utf8(h.files.iter().find(|(n, _)| n == file).unwrap().1.clone()).unwrap();
    for want in [
        "1 _UID urn:uuid:p1",
        "1 NAME John /Smith/",
        "2 GIVN John",
        "1 SEX F",
        "2 DATE ABT 1850",
        "2 PLAC Boston",
        "4 LONG W71.06",
        "2 SOUR @S1@\n3 PAGE p. 12\n3 NOTE Web page: https://example.org/1\n",
        "1 OCCU Carpenter (wood)\n2 AGE 30",
        "1 EVEN\n2 TYPE Bar Exam",
        "1 HUSB @I1@\n1 WIFE @I2@\n1 CHIL @I3@\n1 MARR\n2 DATE 12 JUN 1875",
        "1 FAMC @F1@\n2 PEDI adopted",
        "1 NOTE Remembered fondly",
        "0 @S1@ SOUR\n1 _UID urn:uuid:src\n1 TITL Boston Births",
        "2 VERS 5.5.1",
    ] {
        assert!(text.contains(want), "missing {want:?} in\n{text}");
    }
    let (records, problems) = lines::parse(&text, 1);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(records.iter().filter(|r| r.tag == "INDI").count(), 3);

    let mut back = Fake::default();
    back.files.push(("upload".into(), text.into_bytes()));
    back.lists.push(("OccupationType".into(), json!({ "choices": [ { "name": "Carpenter", "label": "Carpenter (wood)", "spellings": [] } ] })));
    back.lists.push(("FactType".into(), json!({ "choices": [ { "name": "PersonalFact", "label": "Personal", "choices": [ { "name": "BarExam", "label": "Bar Exam" } ] } ] })));
    let (_, done) = run(&mut back, None, Value::Null);
    assert!(matches!(done, Step::Done(_)), "nothing new to ask about: {done:?}");
    let people = created(&back, "Person");
    assert_eq!(people[0]["subject"]["identifiers"][0]["value"], json!("urn:uuid:p1"), "the same records are found again");
    assert_eq!(created(&back, "Relationship").len(), 3);
}

#[test]
fn reading_a_broken_file_never_panics() {
    for text in ["0 HEAD\n", "0 HEAD\n0 @I1@ INDI\n1 FAMC @nowhere@\n1 NAME /\n0 @F1@ FAM\n1 CHIL @I1@\n1 HUSB @I9@\n", "0 HEAD\n0 @I1@ INDI\n5 NAME skipped levels\n0 @I1@ INDI\n"] {
        let mut h = fake(text);
        let (_, done) = run(&mut h, None, Value::Null);
        assert!(matches!(done, Step::Done(_)), "{text}: {done:?}");
    }
}

#[test]
fn a_big_file_is_read_in_pieces() {
    let mut text = String::from("\u{FEFF}0 HEAD\n1 CHAR UTF-8\n");
    for i in 1..=5000 {
        text.push_str(&format!("0 @I{i}@ INDI\n1 NAME Person{i} /Family{}/\n1 OCCU Farmer\n", i / 2));
    }
    for f in 1..=2499 {
        text.push_str(&format!("0 @F{f}@ FAM\n1 HUSB @I{}@\n1 WIFE @I{}@\n1 CHIL @I{}@\n", 2 * f - 1, 2 * f, 2 * f + 1));
    }
    text.push_str("0 TRLR\n");
    let mut h = fake(&text);
    h.lists.push(("OccupationType".into(), json!({ "choices": [ { "name": "Farmer", "label": "Farmer", "spellings": [] } ] })));
    let (_, done) = run(&mut h, None, Value::Null);
    let Step::Done(Some(summary)) = done else { panic!("{done:?}") };
    assert_eq!(summary["details"]["people"], json!(5000));
    assert_eq!(summary["details"]["couples"], json!(2499));
    assert_eq!(summary["details"]["parents"], json!(4998));
    assert_eq!(summary["details"]["problems_total"], json!(0), "{summary}");
    let rels = created(&h, "Relationship");
    let last = rels.iter().find(|r| r["subject"]["identifiers"][0]["value"].as_str().unwrap().ends_with(":F2499:I4997:I4999")).unwrap();
    assert!(last["person1"]["identifier"].as_str().unwrap().ends_with(":I4997"));
}

#[test]
fn an_export_with_photos_is_a_zip() {
    let mut h = Fake::default().read("m1", json!({ "mime": "image/jpeg", "data": "abcdef0123456789abcdef" })).read("a1", json!({ "titles": [ { "value": "Grandpa" } ] }));
    h.files.push(("abcdef0123456789abcdef".into(), vec![7; 10]));
    h.searches.push(("search Person".into(), json!({ "items": [ { "_id": "p1", "subject": { "identifiers": [ { "value": "urn:uuid:p1" } ], "artifacts": [ { "target": { "_id": "m1" }, "artifact": { "_id": "a1" } } ] }, "names": [ { "nameForms": [ { "fullText": "John Smith" } ] } ] } ] })));
    let out = super::export::export(&mut h, &json!({})).unwrap();
    assert_eq!(out["name"], json!("family-tree.zip"));
    let file = out["file"].as_str().unwrap();
    let z = h.files.iter().find(|(n, _)| n == file).unwrap().1.clone();
    let files = super::zip::read(&z).unwrap();
    assert_eq!(files[0], ("media/abcdef0123456789.jpg".to_string(), vec![7; 10]));
    let ged = String::from_utf8(files[1].1.clone()).unwrap();
    assert!(ged.contains("1 OBJE @O1@"), "{ged}");
    assert!(ged.contains("0 @O1@ OBJE\n1 FILE media/abcdef0123456789.jpg\n2 FORM jpg\n2 TITL Grandpa"), "{ged}");
}

#[test]
fn children_with_no_parents_get_an_unknown_parent() {
    let text = "0 HEAD\n1 CHAR UTF-8\n0 @I1@ INDI\n1 NAME Tom /Smith/\n0 @I2@ INDI\n1 NAME Ann /Smith/\n0 @I3@ INDI\n1 NAME Lone /Child/\n0 @F1@ FAM\n1 CHIL @I1@\n1 CHIL @I2@\n0 @F2@ FAM\n1 CHIL @I3@\n0 TRLR\n";
    let mut h = fake(text);
    let (_, done) = run(&mut h, None, Value::Null);
    let Step::Done(Some(summary)) = done else { panic!("{done:?}") };
    let people = created(&h, "Person");
    let unknown = people.iter().filter(|p| p["names"][0]["nameForms"][0]["fullText"] == json!("Unknown parent")).count();
    assert_eq!(unknown, 1, "one for the family of two, none for the child alone");
    let links = created(&h, "Relationship");
    assert_eq!(links.len(), 2);
    assert!(links.iter().all(|r| r["person1"]["identifier"].as_str().unwrap().ends_with(":F1:unknown-parent")));
    assert!(summary["lines"].to_string().contains("Unknown parent"), "{summary}");
}

#[test]
fn photos_are_matched_by_as_much_of_their_path_as_agrees() {
    use super::map::{media_for, media_key};
    let media: std::collections::BTreeMap<String, String> = [("tree/photos/1900/john.jpg", "a"), ("tree/photos/1950/john.jpg", "b"), ("mary.png", "c")]
        .into_iter()
        .map(|(k, v)| (media_key(k), v.to_string()))
        .collect();
    assert_eq!(media_for(&media, "C:\\My Pictures\\1950\\JOHN.jpg").map(String::as_str), Some("b"));
    assert_eq!(media_for(&media, "1900/john.jpg").map(String::as_str), Some("a"));
    assert_eq!(media_for(&media, "D:\\old\\mary.png").map(String::as_str), Some("c"));
    assert_eq!(media_for(&media, "nobody.jpg"), None);
}

#[test]
fn ancestry_links_and_program_settings() {
    let link = |s: &str| super::map::ancestry_link(s).map(|(_, u)| u);
    assert_eq!(link("1,6061::32975734").as_deref(), Some("https://search.ancestry.com/cgi-bin/sse.dll?indiv=1&dbid=6061&h=32975734"));
    assert_eq!(link("1,1265::0").as_deref(), Some("https://www.ancestry.com/search/collections/1265/"));
    assert_eq!(link("nonsense"), None);
    assert_eq!(link("1,abc::5"), None);
    let text = "0 HEAD\n1 CHAR UTF-8\n0 @I1@ INDI\n1 NAME Tom /Smith/\n1 _APID 1,36x3::7\n1 OBJE\n2 FILE tom.jpg\n2 _PRIM Y\n0 TRLR\n";
    let mut h = fake(text);
    let (_, done) = run(&mut h, None, Value::Null);
    let Step::Done(Some(summary)) = done else { panic!("{done:?}") };
    let tom = &created(&h, "Person")[0];
    assert!(tom["subject"]["conclusion"]["notes"].to_string().contains("_APID 1,36x3::7"), "a link that can't be made is kept as written");
    assert!(!created(&h, "Artifact")[0].to_string().contains("_PRIM"));
    assert!(summary["lines"].to_string().contains("settings only your old program used"), "{summary}");
}

#[test]
fn ancestry_files_come_through() {
    let text = "0 HEAD\n1 SOUR Ancestry.com Family Trees\n1 CHAR UTF-8\n0 @I1@ INDI\n1 NAME Tom /Smith/\n1 _MILT\n2 DATE 15 Jul 1943\n2 PLAC Cleveland, Ohio\n1 NATU\n2 DATE 1910\n1 MARR\n2 DATE 1954-1956\n2 SOUR @S1@\n3 PAGE Marriage index\n3 _APID 1,6061::5\n3 DATA\n4 WWW https://www.findagrave.com/memorial/1\n1 _FUN\n2 DATE 21 December 2020\n1 OBJE @O1@\n2 _PRIM Y\n1 _MTTAG @T23@\n0 @O1@ OBJE\n1 FILE\n2 FORM jpg\n3 _WDTH 2448\n2 TITL Tom in uniform\n1 _DSCR Tom and friends\n1 _OID 027d06dc\n1 _CREA 2020-10-08 20:53:30.000\n0 @S1@ SOUR\n1 TITL Ohio Marriages\n1 _APID 1,6061::0\n0 @T23@ _MTTAG\n1 NAME Unverified\n1 _MTCAT @C5@\n0 @C5@ _MTCAT\n1 NAME Research\n0 TRLR\n";
    let mut h = fake(text);
    let (_, done) = run(&mut h, None, Value::Null);
    let Step::Done(Some(summary)) = done else { panic!("{done:?}") };
    let tom = &created(&h, "Person")[0];
    let facts = tom["facts"].to_string();
    assert!(facts.contains("\"type\":\"Marriage\"") && facts.contains("+1954/+1956"), "{facts}");
    assert!(facts.contains("\"type\":\"Funeral\"") && facts.contains("+2020-12-21"), "{facts}");
    assert!(facts.contains("\"type\":\"MilitaryService\"") && facts.contains("+1943-07-15"), "service without a branch is still a fact: {facts}");
    assert!(facts.contains("\"type\":\"Naturalization\""), "{facts}");
    let marriage = tom["facts"].as_array().unwrap().iter().find(|f| f["type"] == json!("Marriage")).unwrap();
    let cited = marriage["conclusion"]["sources"][0]["notes"].to_string();
    assert!(cited.contains("dbid=6061&h=5") && cited.contains("findagrave"), "links stay with their citation: {cited}");
    assert!(created(&h, "Source")[0].to_string().contains("search/collections/6061"));
    let notes = tom["subject"]["conclusion"]["notes"].to_string();
    assert!(notes.contains("Ancestry tag") && notes.contains("Unverified"), "{notes}");
    assert!(notes.contains("Tom in uniform"), "the photo is named even without its picture: {notes}");
    let photo = created(&h, "Artifact")[0].to_string();
    assert!(photo.contains("Tom and friends") && !photo.contains("_OID") && !photo.contains("_WDTH"), "{photo}");
    let lines = summary["lines"].to_string();
    assert!(lines.contains("without the picture itself"), "{lines}");
    assert!(!lines.contains("_MTCAT") && !lines.contains("couldn't be understood"), "{lines}");
}

#[test]
fn words_run_together_are_offered_with_spaces() {
    let text = "0 HEAD\n1 SOUR Ancestry.com Family Trees\n1 CHAR UTF-8\n0 @I1@ INDI\n1 NAME Tom /Smith/\n1 EVEN\n2 TYPE NaturalizationOathofAllegiance\n2 DATE 1912\n0 TRLR\n";
    let mut h = fake(text);
    let (_, asked) = run(&mut h, None, Value::Null);
    let Step::Ask(cursor, questions) = asked else { panic!("{asked:?}") };
    let row = &questions["lists"][0]["words"][0];
    assert_eq!(row["words"], json!("NaturalizationOathofAllegiance"));
    assert_eq!(row["label"], json!("Naturalization Oath of Allegiance"));
    let answers = json!({ "choices": [
        { "plugin": super::PLUGIN, "type": "FactType", "words": "NaturalizationOathofAllegiance", "label": "Naturalization Oath of Allegiance", "as": "new", "choice": "NaturalizationOathOfAllegiance" }
    ] });
    let (_, done) = run(&mut h, Some(cursor), answers);
    let Step::Done(Some(summary)) = done else { panic!("{done:?}") };
    let lines = summary["lines"].to_string();
    assert!(lines.contains("Naturalization Oath of Allegiance"), "{lines}");
}
