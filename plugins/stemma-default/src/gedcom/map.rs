/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! GEDCOM records into stemma-default payloads (`MAPPING-GEDCOM.md`).
//!
//! The same code runs twice over a file. First it only collects: the words
//! for the user's lists, the places, and how each child belongs to each
//! family, saving nothing. Then it writes. Running one piece of code both
//! times means the review asks about exactly the words the import will use.
//!
//! Every tag a structure doesn't use is kept as a note on the record it
//! came from, and counted for the summary, so nothing in a person's file
//! is lost without them being told.

use super::lines::{self, Node};
use super::vocab;
use super::{base_name, date, enc, fnv, fold};
use crate::host::{id_of, items, Host};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use stemma_plugin_sdk::{json, Result, Value};

const KEPT: &str = "Kept from your old file";
const EXAMPLES: usize = 100;

/// Tags that only meant something to the program that wrote them: which
/// photo is the main one, how it was cropped, its place in a scrapbook,
/// and Ancestry's own record keeping (who uploaded what, when, under which
/// of its internal numbers).
const CLUTTER: &[&str] = &[
    "_PRIM", "_CUTOUT", "_PRIM_CUTOUT", "_SCBK", "_CROP", "_POSITION", "_PHOTO_RIN", "_PARENTRIN", "_FILESIZE", "_TYPE",
    "_OID", "_CREA", "_USER", "_ENCR", "_ORIG", "_ATL", "_CLON", "_META", "_WPID", "_HPID", "_TID", "_PID", "_MTYPE", "_STYPE", "_SIZE",
    "_WDTH", "_HGHT", "_VISI", "_ENV", "_TREE",
];

/// What an `_APID` points at on Ancestry, as a note's title and web
/// address: `1,6061::32975734` is record 32975734 of database 6061, and
/// `1,6061::0` the database itself.
pub fn ancestry_link(apid: &str) -> Option<(&'static str, String)> {
    let (_, rest) = apid.trim().split_once(',')?;
    let (db, record) = rest.split_once("::")?;
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    if !digits(db) || !digits(record) {
        return None;
    }
    Some(if record.trim_start_matches('0').is_empty() {
        ("Ancestry collection", format!("https://www.ancestry.com/search/collections/{db}/"))
    } else {
        ("Found in an Ancestry record", format!("https://search.ancestry.com/cgi-bin/sse.dll?indiv=1&dbid={db}&h={record}"))
    })
}

/// What a GEDCOM `QUAY` rating means, in words.
fn rating(q: &str) -> Option<&'static str> {
    Some(match q.trim() {
        "0" => "unreliable, or an estimate",
        "1" => "of doubtful reliability",
        "2" => "secondary evidence, written down some time after the event",
        "3" => "direct, primary evidence",
        _ => return None,
    })
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Example {
    pub line: usize,
    pub text: String,
}

/// What an import did, for the summary.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub charset: String,
    pub declared: Option<String>,
    pub mismatch: bool,
    pub program: Option<String>,
    pub version: Option<String>,
    pub people: usize,
    pub families: usize,
    pub couples: usize,
    pub parents: usize,
    pub sources: usize,
    pub repositories: usize,
    pub places: usize,
    pub media: usize,
    pub already: usize,
    #[serde(default)]
    pub placeholders: usize,
    #[serde(default)]
    pub no_file: usize,
    pub kept: BTreeMap<String, usize>,
    pub skipped: BTreeMap<String, usize>,
    pub dates: Vec<Example>,
    pub dates_total: usize,
    pub long: Vec<Example>,
    pub long_total: usize,
    pub missing: Vec<String>,
    pub missing_total: usize,
    pub problems: Vec<Example>,
    pub problems_total: usize,
    pub added: Vec<String>,
    pub matched: Vec<(String, String)>,
}

impl Report {
    pub fn problem(&mut self, line: usize, text: impl Into<String>) {
        self.problems_total += 1;
        if self.problems.len() < EXAMPLES {
            self.problems.push(Example { line, text: text.into() });
        }
    }

    pub fn skip(&mut self, what: impl Into<String>) {
        *self.skipped.entry(what.into()).or_default() += 1;
    }
}

/// A top-level record of the file: where it is, and its identifier.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Rec {
    pub tag: String,
    pub id: String,
    pub off: u64,
    pub len: u32,
    pub line: usize,
}

/// A place, as the file names it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlaceRec {
    pub name: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

/// What the first reading learnt about the file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Known {
    pub key: String,
    pub raw: String,
    pub raw_size: u64,
    pub entries: Vec<super::zip::Entry>,
    pub text: String,
    pub order: Vec<String>,
    pub records: BTreeMap<String, Rec>,
    pub notes: BTreeMap<String, String>,
    pub media: BTreeMap<String, String>,
    pub pedi: BTreeMap<String, String>,
    pub lone: BTreeMap<String, Vec<String>>,
    pub places: BTreeMap<String, PlaceRec>,
    pub titles: BTreeMap<String, String>,
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    pub words: BTreeMap<String, (String, usize)>,
    pub used_notes: BTreeSet<String>,
    pub asked: Vec<(String, String)>,
    pub unknown: BTreeSet<String>,
}

pub fn word_key(list: &str, words: &str) -> String {
    format!("{list}|{}", fold(words))
}

#[derive(Debug, Clone, Copy)]
enum F {
    Unit(&'static str),
    Noted(&'static str, &'static str),
    Word(&'static str, &'static str),
    /// A choice whose value may be left out: "served in the military",
    /// branch unknown.
    MaybeWord(&'static str, &'static str),
    Text(&'static str),
    Called(&'static str, &'static str),
    Int(&'static str),
    Typed(&'static str),
}

const PERSON_FACTS: &[(&str, F)] = &[
    ("BIRT", F::Unit("Birth")),
    ("CHR", F::Unit("Christening")),
    ("DEAT", F::Unit("Death")),
    ("BURI", F::Unit("Burial")),
    ("CREM", F::Unit("Cremation")),
    ("ADOP", F::Unit("Adoption")),
    ("BAPM", F::Unit("Baptism")),
    ("BARM", F::Unit("BarMitzvah")),
    ("BASM", F::Unit("BarMitzvah")),
    ("BLES", F::Unit("Blessing")),
    ("CHRA", F::Unit("AdultChristening")),
    ("CONF", F::Unit("Confirmation")),
    ("FCOM", F::Unit("FirstCommunion")),
    ("ORDN", F::MaybeWord("Ordination", "position")),
    ("NATU", F::MaybeWord("Naturalization", "nationality")),
    ("EMIG", F::Unit("Emigration")),
    ("IMMI", F::Unit("Immigration")),
    ("CENS", F::Unit("Census")),
    ("PROB", F::Unit("Probate")),
    ("WILL", F::Unit("Will")),
    ("GRAD", F::Noted("Education", "Graduation")),
    ("RETI", F::Unit("Retirement")),
    ("EVEN", F::Typed("personal")),
    ("FACT", F::Typed("personal")),
    ("CAST", F::Word("Caste", "caste")),
    ("DSCR", F::Text("PhysicalDescription")),
    ("EDUC", F::Unit("Education")),
    ("IDNO", F::Text("NationalId")),
    ("SSN", F::Text("NationalId")),
    ("NATI", F::Word("Nationality", "nationality")),
    ("NCHI", F::Int("NumberOfChildren")),
    ("NMR", F::Int("NumberOfMarriages")),
    ("OCCU", F::Word("Occupation", "occupation")),
    ("PROP", F::Text("Property")),
    ("RELI", F::Word("Religion", "religion")),
    ("RESI", F::Unit("Residence")),
    ("TITL", F::Word("OfficialPosition", "position")),
    ("_DEG", F::Noted("Education", "Degree")),
    ("_FUN", F::Unit("Funeral")),
    ("_MILT", F::MaybeWord("MilitaryService", "military")),
    ("_MILI", F::MaybeWord("MilitaryService", "military")),
];

const COUPLE_FACTS: &[(&str, F)] = &[
    ("MARR", F::Unit("Marriage")),
    ("DIV", F::Unit("Divorce")),
    ("DIVF", F::Unit("DivorceFiling")),
    ("ENGA", F::Unit("Engagement")),
    ("ANUL", F::Unit("Annulment")),
    ("MARB", F::Unit("MarriageBanns")),
    ("MARC", F::Called("MarriageContract", "Marriage contract")),
    ("MARS", F::Called("MarriageContract", "Marriage settlement")),
    ("MARL", F::Unit("MarriageLicense")),
    ("NCHI", F::Int("NumberOfChildren")),
    ("_SEPR", F::Unit("Separation")),
    ("_SEP", F::Unit("Separation")),
    ("EVEN", F::Typed("couple")),
    ("FACT", F::Typed("couple")),
];

/// Tags each fact handles itself, beyond those of its kind.
const FACT_TAGS: &[&str] = &["DATE", "PLAC", "AGE", "CAUS", "RELI", "TYPE", "AGNC", "ADDR", "PHON", "EMAIL", "FAX", "WWW", "HUSB", "WIFE", "FAMC"];

fn plain(tag: &str) -> String {
    let words = match tag {
        "_APID" => "links to Ancestry records",
        "ASSO" => "links to friends, witnesses and other associates",
        "ALIA" => "links to other records of the same person",
        "REFN" => "your own reference numbers",
        "BAPL" | "CONL" | "ENDL" | "SLGC" | "SLGS" | "INIL" | "WAC" => "Latter-day Saints ordinances",
        "_FA1" | "_FA2" | "_FA3" | "_FA4" | "_FA5" => "extra facts from Family Tree Maker",
        "OBJE" => "photos attached to a single fact or citation",
        "LANG" => "languages",
        "_PRIM" | "_CUTOUT" | "_SCBK" | "_TYPE" => "photo settings from your old program",
        _ => return format!("entries marked \"{tag}\""),
    };
    words.to_string()
}

/// A GEDCOM structure written back out as lines, for a note.
pub fn render(n: &Node, level: usize) -> String {
    let mut out = format!("{level} {}", n.tag);
    if let Some(x) = &n.xref {
        out = format!("{level} @{x}@ {}", n.tag);
    }
    let mut first = true;
    for line in n.value.split('\n') {
        if first {
            if !line.is_empty() {
                out.push(' ');
                out.push_str(line);
            }
            first = false;
        } else {
            out.push_str(&format!("\n{} CONT {line}", level + 1));
        }
    }
    for c in &n.children {
        out.push('\n');
        out.push_str(&render(c, level + 1));
    }
    out
}

pub fn note(title: Option<&str>, text: &str) -> Value {
    match title {
        Some(t) => json!({ "title": t, "text": text }),
        None => json!({ "text": text }),
    }
}

fn degrees(v: &str, pos: char, neg: char) -> Option<f64> {
    let v = v.trim();
    let first = v.chars().next()?.to_ascii_uppercase();
    let (sign, rest) = if first == pos {
        (1.0, &v[1..])
    } else if first == neg {
        (-1.0, &v[1..])
    } else {
        (1.0, v)
    };
    rest.trim().parse::<f64>().ok().map(|f| sign * f)
}

/// What a structure gathered from the tags common to most of them.
#[derive(Debug, Default)]
pub struct Gathered {
    pub notes: Vec<Value>,
    pub sources: Vec<Value>,
    pub private: bool,
    pub modified: Option<i64>,
}

impl Gathered {
    pub fn conclusion(self) -> Value {
        let mut c = json!({});
        if !self.notes.is_empty() {
            c["notes"] = json!(self.notes);
        }
        if !self.sources.is_empty() {
            c["sources"] = json!(self.sources);
        }
        if self.private {
            c["private"] = json!(true);
        }
        if let Some(m) = self.modified {
            c["attribution"] = json!({ "modified": m });
        }
        c
    }

    /// For a record without a conclusion: its notes, and citations as notes.
    fn record(self, v: &mut Value) {
        let mut notes = self.notes;
        for s in self.sources {
            notes.push(note(Some("Source"), s["source"]["identifier"].as_str().unwrap_or_default()));
        }
        if !notes.is_empty() {
            v["notes"] = json!(notes);
        }
        if let Some(m) = self.modified {
            v["attribution"] = json!({ "modified": m });
        }
    }
}

pub struct Ctx<'a> {
    pub h: &'a mut dyn Host,
    pub write: bool,
    pub known: &'a Known,
    pub report: &'a mut Report,
    pub words: BTreeMap<String, (String, usize)>,
    pub places: BTreeMap<String, PlaceRec>,
    pub pedi: BTreeMap<String, String>,
    pub used_notes: BTreeSet<String>,
    current: Option<String>,
}

impl<'a> Ctx<'a> {
    pub fn new(h: &'a mut dyn Host, write: bool, known: &'a Known, report: &'a mut Report) -> Self {
        Ctx { h, write, known, report, words: BTreeMap::new(), places: BTreeMap::new(), pedi: BTreeMap::new(), used_notes: BTreeSet::new(), current: None }
    }

    fn id_of(&self, xref: &str) -> Option<&str> {
        self.known.records.get(xref).map(|r| r.id.as_str())
    }

    fn tag_of(&self, xref: &str) -> Option<&str> {
        self.known.records.get(xref).map(|r| r.tag.as_str())
    }

    pub fn place_id(&self, name: &str) -> String {
        format!("urn:stemma:gedcom:{}:place:{}", self.known.key, fnv(&fold(name)))
    }

    /// A tag Stemma has no place for, as a note on the record it came from:
    /// in plain words where its meaning is known, as its GEDCOM lines where
    /// it isn't. Settings only the old program understood are left out and
    /// counted.
    fn keep(&mut self, n: &Node) -> Option<Value> {
        if CLUTTER.contains(&n.tag.as_str()) {
            self.skip("settings only your old program used, such as how photos were cropped");
            return None;
        }
        if self.write {
            *self.report.kept.entry(plain(&n.tag)).or_default() += 1;
        }
        if n.tag == "_APID" {
            if let Some((title, url)) = ancestry_link(&n.value) {
                return Some(note(Some(title), &url));
            }
        }
        Some(note(Some(KEPT), &render(n, 1)))
    }

    fn skip(&mut self, what: &str) {
        if self.write {
            self.report.skip(what);
        }
    }

    fn problem(&mut self, line: usize, text: String) {
        if self.write {
            self.report.problem(line, text);
        }
    }

    /// The words, if the user's list will have them; `None` keeps them as
    /// a note instead.
    fn word(&mut self, list: &str, words: &str, line: usize) -> Option<String> {
        let words = words.trim();
        if !vocab::fits(words) {
            if self.write && !words.is_empty() {
                self.report.long_total += 1;
                if self.report.long.len() < EXAMPLES {
                    self.report.long.push(Example { line, text: words.to_string() });
                }
            }
            return None;
        }
        let key = word_key(list, words);
        if !self.write {
            self.words.entry(key).or_insert_with(|| (words.to_string(), 0)).1 += 1;
            return Some(words.to_string());
        }
        if self.known.unknown.contains(&key) {
            *self.report.kept.entry("words that aren't in your lists".into()).or_default() += 1;
            return None;
        }
        Some(words.to_string())
    }

    fn date(&mut self, n: &Node) -> Option<Value> {
        let d = n.child("DATE")?;
        let text = d.value.trim();
        if text.is_empty() {
            return None;
        }
        if date::unknown(text) {
            return Some(json!({ "original": text, "value": "?" }));
        }
        let value = match date::convert(text) {
            Some(v) => v,
            None => {
                if self.write {
                    self.report.dates_total += 1;
                    if self.report.dates.len() < EXAMPLES {
                        self.report.dates.push(Example { line: d.line, text: text.to_string() });
                    }
                }
                "?".to_string()
            }
        };
        Some(json!({ "original": text, "value": value }))
    }

    fn place(&mut self, n: &Node, notes: &mut Vec<Value>) -> Option<Value> {
        let p = n.child("PLAC")?;
        let name = p.value.trim();
        if name.is_empty() {
            return None;
        }
        let map = p.child("MAP");
        let lat = map.and_then(|m| m.text("LATI")).and_then(|v| degrees(v, 'N', 'S'));
        let long = map.and_then(|m| m.text("LONG")).and_then(|v| degrees(v, 'E', 'W'));
        let entry = self.places.entry(fold(name)).or_insert_with(|| PlaceRec { name: name.to_string(), latitude: None, longitude: None });
        if entry.latitude.is_none() && lat.is_some() && long.is_some() {
            entry.latitude = lat;
            entry.longitude = long;
        }
        for c in &p.children {
            match c.tag.as_str() {
                "MAP" => {}
                "FORM" => self.skip("place name layouts (such as \"City, County, State\")"),
                "NOTE" => notes.push(self.note_of(c)),
                _ => notes.extend(self.keep(c)),
            }
        }
        Some(json!({ "identifier": self.place_id(name) }))
    }

    pub fn note_of(&mut self, n: &Node) -> Value {
        let mut text = match n.pointer() {
            Some(x) => {
                self.used_notes.insert(x.to_string());
                match self.known.notes.get(x) {
                    Some(t) => t.clone(),
                    None => {
                        self.problem(n.line, format!("a note (@{x}@) that isn't in the file"));
                        "(This pointed to a note that isn't in the file.)".to_string()
                    }
                }
            }
            None => n.value.clone(),
        };
        for c in &n.children {
            text.push_str("\n\n");
            text.push_str(&render(c, 1));
        }
        note(None, &text)
    }

    fn citation(&mut self, n: &Node, g: &mut Gathered) {
        let Some(x) = n.pointer() else {
            let mut text = n.value.clone();
            for c in n.children_of("TEXT") {
                text.push('\n');
                text.push_str(&c.value);
            }
            g.notes.push(note(Some("Source"), text.trim()));
            return;
        };
        let Some(id) = self.id_of(x).filter(|_| self.tag_of(x) == Some("SOUR")).map(str::to_string) else {
            self.problem(n.line, format!("a source (@{x}@) that isn't in the file"));
            g.notes.push(note(Some("Source"), &format!("A source that isn't in the file (@{x}@). {}", n.text("PAGE").unwrap_or_default())));
            return;
        };
        let mut cite = json!({ "source": { "identifier": id } });
        let mut said = Vec::new();
        for c in &n.children {
            match c.tag.as_str() {
                "PAGE" if !c.value.trim().is_empty() => cite["locator"] = json!([ { "type": "Page", "value": { "value": c.value.trim() } } ]),
                "PAGE" => {}
                "QUAY" => match rating(&c.value) {
                    Some(words) => {
                        let title = self.known.titles.get(x).map(|t| format!("\u{201c}{t}\u{201d}")).unwrap_or_else(|| "this source".into());
                        said.push(note(Some("Source rating"), &format!("Your old program rated {title} here as {words}.")));
                    }
                    None => said.extend(self.keep(c)),
                },
                "DATA" => {
                    for d in &c.children {
                        match d.tag.as_str() {
                            "TEXT" => said.push(note(Some("Text from the source"), &d.value)),
                            "DATE" => said.push(note(Some("Date given in the source"), &d.value)),
                            "WWW" => said.push(note(Some("Web page"), d.value.trim())),
                            _ => said.extend(self.keep(d)),
                        }
                    }
                }
                "EVEN" => said.push(note(Some("Event the source records"), &render(c, 1))),
                "NOTE" => said.push(self.note_of(c)),
                _ => said.extend(self.keep(c)),
            }
        }
        if !said.is_empty() {
            cite["notes"] = json!(said);
        }
        g.sources.push(cite);
    }

    /// Reads the tags most structures share, and keeps every tag that
    /// isn't in `handled` as a note.
    pub fn gather(&mut self, n: &Node, handled: &[&str]) -> Gathered {
        let mut g = Gathered::default();
        for c in &n.children {
            match c.tag.as_str() {
                "SOUR" => self.citation(c, &mut g),
                "NOTE" => {
                    let v = self.note_of(c);
                    g.notes.push(v);
                }
                "RESN" => match c.value.trim().to_lowercase().as_str() {
                    "privacy" | "confidential" => g.private = true,
                    "locked" => g.notes.push(note(Some(KEPT), "This was marked as locked in your old program, so that it wouldn't be changed.")),
                    _ => g.notes.extend(self.keep(c)),
                },
                "CHAN" => {
                    let day = c.child("DATE").and_then(|d| date::exact_day(&d.value));
                    let time = c.child("DATE").and_then(|d| d.text("TIME")).unwrap_or("00:00:00");
                    let mut t = time.split(':').map(|p| p.trim().split('.').next().unwrap_or("0").parse::<u32>().unwrap_or(0));
                    if let Some((y, m, d)) = day {
                        g.modified = Some(date::millis(y, m, d, t.next().unwrap_or(0), t.next().unwrap_or(0), t.next().unwrap_or(0)));
                    }
                }
                "RIN" => self.skip("record numbers from your old program"),
                "_UID" => {}
                t if handled.contains(&t) => {}
                _ => {
                    let v = self.keep(c);
                    g.notes.extend(v);
                }
            }
        }
        g
    }

    /// A fact that can't be made (no value, or one too long for a list),
    /// kept whole as a note. One missing what it needs is counted for the
    /// summary; a value too long for a list already is.
    fn as_note(&mut self, n: &Node) -> Value {
        let long = !n.value.trim().is_empty() && !vocab::fits(&n.value);
        if self.write && !long {
            *self.report.kept.entry("facts missing a detail Stemma needs, such as which country someone was naturalized in".into()).or_default() += 1;
        }
        note(Some(KEPT), &render(n, 1))
    }

    fn fact(&mut self, n: &Node, ty: Value, mut notes: Vec<Value>) -> Value {
        let mut qualifiers = Vec::new();
        for c in &n.children {
            let v = c.value.trim();
            match c.tag.as_str() {
                "AGE" if !v.is_empty() => qualifiers.push(json!({ "variant": "Age", "payload": { "value": v } })),
                "CAUS" if !v.is_empty() => match self.word("cause", v, c.line) {
                    Some(w) => qualifiers.push(json!({ "variant": "Cause", "payload": { "value": w } })),
                    None => notes.push(note(Some("Cause"), v)),
                },
                "RELI" if !v.is_empty() => match self.word("religion", v, c.line) {
                    Some(w) => qualifiers.push(json!({ "variant": "Religion", "payload": { "value": w } })),
                    None => notes.push(note(Some("Religion"), v)),
                },
                "AGNC" if !v.is_empty() => notes.push(note(Some("Organisation"), v)),
                "ADDR" => notes.push(note(Some("Address"), &address_text(c))),
                "PHON" | "EMAIL" | "FAX" | "WWW" if !v.is_empty() => notes.push(note(Some("Contact"), v)),
                "HUSB" | "WIFE" => {
                    if let Some(age) = c.text("AGE") {
                        let who = if c.tag == "HUSB" { "Husband's age" } else { "Wife's age" };
                        notes.push(note(Some(who), age));
                    }
                }
                _ => {}
            }
        }
        let place = self.place(n, &mut notes);
        let date = self.date(n);
        let mut g = self.gather(n, FACT_TAGS);
        notes.append(&mut g.notes);
        g.notes = notes;
        let mut f = json!({ "conclusion": g.conclusion(), "type": ty });
        if let Some(d) = date {
            f["date"] = d;
        }
        if let Some(p) = place {
            f["place"] = p;
        }
        if !qualifiers.is_empty() {
            f["qualifiers"] = json!(qualifiers);
        }
        f
    }

    /// A fact from one of the tables, or a note when it can't be one.
    fn table_fact(&mut self, n: &Node, kind: F) -> std::result::Result<Value, Value> {
        let value = n.value.trim();
        let mut notes = Vec::new();
        let ty = match kind {
            F::Unit(v) | F::Noted(v, _) => {
                if let F::Noted(_, what) = kind {
                    notes.push(note(None, what));
                }
                if !value.is_empty() && !value.eq_ignore_ascii_case("Y") {
                    notes.push(note(Some("Described as"), value));
                }
                json!(v)
            }
            F::Word(v, list) => match self.word(list, value, n.line) {
                Some(w) if !value.is_empty() => json!({ "variant": v, "payload": { "value": w } }),
                _ => return Err(self.as_note(n)),
            },
            F::MaybeWord(v, list) => {
                let given = if value.is_empty() && n.tag == "ORDN" { n.text("TYPE").unwrap_or_default() } else { value };
                if given.is_empty() {
                    json!(v)
                } else {
                    match self.word(list, given, n.line) {
                        Some(w) => json!({ "variant": v, "payload": { "value": w } }),
                        None => {
                            notes.push(note(Some("Described as"), given));
                            json!(v)
                        }
                    }
                }
            }
            F::Text(v) if !value.is_empty() => json!({ "variant": v, "payload": { "value": { "value": value } } }),
            F::Text(_) => return Err(self.as_note(n)),
            F::Called(v, default) => json!({ "variant": v, "payload": { "value": { "value": if value.is_empty() { default } else { value } } } }),
            F::Int(v) => match value.parse::<i64>() {
                Ok(i) => json!({ "variant": v, "payload": { "value": i } }),
                Err(_) => return Err(self.as_note(n)),
            },
            F::Typed(list) => {
                let named = n.text("TYPE").unwrap_or_default();
                match self.word(list, named, n.line) {
                    Some(w) if !named.is_empty() => {
                        if !value.is_empty() && !value.eq_ignore_ascii_case("Y") {
                            notes.push(note(Some("Described as"), value));
                        }
                        json!(w)
                    }
                    _ => return Err(self.as_note(n)),
                }
            }
        };
        if !matches!(kind, F::Typed(_) | F::MaybeWord("Ordination", _)) {
            if let Some(t) = n.text("TYPE") {
                notes.push(note(Some("Described as"), t));
            }
        }
        if n.tag == "ADOP" {
            if let (Some(fam), Some(child)) = (n.child("FAMC").and_then(Node::pointer), self.current.clone()) {
                self.pedi.insert(format!("{child}|{fam}"), "adopted".into());
            }
        }
        Ok(self.fact(n, ty, notes))
    }

    fn name(&mut self, n: &Node) -> Option<Value> {
        let value = n.value.trim();
        let mut parts = Vec::new();
        let part = |ty: &str, v: &str, q: Option<&str>| {
            let mut p = json!({ "type": ty, "value": v.trim() });
            if let Some(q) = q {
                p["qualifiers"] = json!([q]);
            }
            p
        };
        let tagged = ["NPFX", "GIVN", "NICK", "SPFX", "SURN", "NSFX"].iter().any(|t| n.text(t).is_some());
        if tagged {
            for (tag, ty, q) in [("NPFX", "Prefix", None), ("GIVN", "Given", None), ("NICK", "Given", Some("Familiar")), ("SPFX", "Surname", Some("Particle")), ("SURN", "Surname", None), ("NSFX", "Suffix", None)] {
                if let Some(v) = n.text(tag) {
                    parts.push(part(ty, v, q));
                }
            }
        } else {
            let mut pieces = value.splitn(3, '/');
            let before = pieces.next().unwrap_or_default().trim();
            let inside = pieces.next().map(str::trim).unwrap_or_default();
            let after = pieces.next().map(str::trim).unwrap_or_default();
            if !before.is_empty() {
                parts.push(part("Given", before, None));
            }
            if !inside.is_empty() {
                parts.push(part("Surname", inside, None));
            }
            if !after.is_empty() {
                parts.push(part("Suffix", after, None));
            }
        }
        let mut full = value.replace('/', " ").split_whitespace().collect::<Vec<_>>().join(" ");
        if full.is_empty() {
            full = parts.iter().filter_map(|p| p["value"].as_str()).collect::<Vec<_>>().join(" ");
        }
        if full.is_empty() {
            self.skip("names left blank");
            return None;
        }
        let mut form = json!({ "fullText": full });
        if !parts.is_empty() {
            form["parts"] = json!(parts);
        }
        let mut forms = vec![form];
        for c in n.children.iter().filter(|c| c.tag == "FONE" || c.tag == "ROMN") {
            let t = c.value.replace('/', " ").split_whitespace().collect::<Vec<_>>().join(" ");
            if !t.is_empty() {
                forms.push(json!({ "fullText": t }));
            }
        }
        let mut notes = Vec::new();
        let ty = n.text("TYPE").and_then(|t| match t.to_lowercase().as_str() {
            "birth" | "maiden" => Some("BirthName"),
            "married" => Some("MarriedName"),
            "aka" | "also known as" | "alias" => Some("AlsoKnownAs"),
            "nickname" => Some("Nickname"),
            "religious" => Some("ReligiousName"),
            "adopted" | "adoptive" => Some("AdoptiveName"),
            "formal" => Some("FormalName"),
            _ => {
                notes.push(note(Some("Kind of name"), t));
                None
            }
        });
        let mut g = self.gather(n, &["NPFX", "GIVN", "NICK", "SPFX", "SURN", "NSFX", "TYPE", "FONE", "ROMN"]);
        g.notes.splice(0..0, notes);
        let mut out = json!({ "conclusion": g.conclusion(), "nameForms": forms });
        if let Some(t) = ty {
            out["type"] = json!(t);
        }
        Some(out)
    }

    fn identifier(&self, n: &Node) -> String {
        match n.xref.as_deref() {
            Some(x) => self.id_of(x).map(str::to_string).unwrap_or_else(|| record_id(&self.known.key, n)),
            None => record_id(&self.known.key, n),
        }
    }

    /// The `_id` of the first photo of the artifact `identifier`, and its
    /// title, for when it has no photo.
    fn first_media(&mut self, identifier: &str) -> (Option<String>, Option<String>) {
        let Ok(v) = self.h.lookup("Artifact", identifier, &json!([ { "field": "media", "select": [] }, { "field": "titles", "select": ["value"] } ])) else { return (None, None) };
        let media = items(&v["media"]).first().and_then(id_of).map(str::to_string);
        let title = items(&v["titles"]).first().and_then(|t| t["value"].as_str()).map(str::to_string);
        (media, title)
    }

    /// The artifact an `OBJE` names, made first if it is written out in
    /// place; its identifier.
    fn artifact_of(&mut self, n: &Node) -> Result<Option<String>> {
        if let Some(x) = n.pointer() {
            return Ok(self.id_of(x).filter(|_| self.tag_of(x) == Some("OBJE")).map(str::to_string));
        }
        let id = format!("urn:stemma:gedcom:{}:media:{}", self.known.key, fnv(&render(n, 1)));
        if self.write && self.h.lookup("Artifact", &id, &json!([])).is_err() {
            let a = self.artifact(n, &id);
            self.h.create("Artifact", &a)?;
            self.report.media += 1;
        }
        Ok(Some(id))
    }

    pub fn artifact(&mut self, n: &Node, id: &str) -> Value {
        let mut files: Vec<(&str, Option<&str>)> = n.children_of("FILE").map(|f| (f.value.trim(), f.text("FORM"))).collect();
        if files.is_empty() && !n.value.trim().is_empty() && n.tag == "OBJE" && n.xref.is_none() && n.pointer().is_none() {
            files.push((n.value.trim(), n.text("FORM")));
        }
        let form = n.text("FORM");
        let mut titles: Vec<Value> = Vec::new();
        for t in n.children_of("TITL").chain(n.children_of("FILE").flat_map(|f| f.children_of("TITL"))) {
            if !t.value.trim().is_empty() {
                titles.push(json!({ "value": t.value.trim() }));
            }
        }
        let mut media = Vec::new();
        let mut notes = Vec::new();
        let mut kind = "Document";
        for (i, (path, f)) in files.iter().enumerate() {
            let ext = f.or(form).map(str::to_lowercase).unwrap_or_else(|| base_name(path).rsplit('.').next().unwrap_or_default().to_string());
            let (mime, k) = mime_of(&ext);
            if i == 0 {
                kind = k;
            }
            match media_for(&self.known.media, path) {
                Some(hash) => media.push(json!({ "mime": mime, "data": hash, "types": ["SourceCapture"] })),
                None if !path.is_empty() => {
                    if self.write {
                        self.report.missing_total += 1;
                        if self.report.missing.len() < EXAMPLES && !self.report.missing.iter().any(|m| m == path) {
                            self.report.missing.push(path.to_string());
                        }
                    }
                    notes.push(note(Some("Missing file"), &format!("This file wasn't uploaded with the tree: {path}")));
                }
                None => {
                    if self.write {
                        self.report.no_file += 1;
                    }
                    notes.push(note(Some("Missing file"), "Your old program didn't include this picture or document in the file. You can add it here later."));
                }
            }
        }
        for c in &n.children {
            let v = c.value.trim();
            match c.tag.as_str() {
                "_DSCR" if !v.is_empty() => notes.push(note(Some("Description"), v)),
                "DATE" if !v.is_empty() => notes.push(note(Some("Date"), v)),
                "PLAC" if !v.is_empty() => notes.push(note(Some("Place"), v)),
                _ => {}
            }
        }
        let g = self.gather(n, &["FILE", "TITL", "FORM", "REFN", "BLOB", "_DSCR", "DATE", "PLAC"]);
        let mut a = json!({ "identifiers": [ { "value": id } ], "type": kind });
        if !titles.is_empty() {
            a["titles"] = json!(titles);
        }
        if !media.is_empty() {
            a["media"] = json!(media);
        }
        g.record(&mut a);
        if !notes.is_empty() {
            let mut all = a["notes"].as_array().cloned().unwrap_or_default();
            all.extend(notes);
            a["notes"] = json!(all);
        }
        a
    }

    pub fn person(&mut self, n: &Node) -> Result<Value> {
        let id = self.identifier(n);
        let xref = n.xref.clone().unwrap_or_default();
        self.current = Some(xref.clone());
        let mut names = Vec::new();
        let mut facts = Vec::new();
        let mut notes = Vec::new();
        let mut identifiers = vec![json!({ "value": id })];
        let mut artifacts = Vec::new();
        let mut handled: Vec<&str> = vec!["NAME", "SEX", "FAMC", "FAMS", "OBJE", "AFN", "_FSFTID", "_MARNM", "SUBM", "ANCI", "DESI", "_MTTAG"];
        handled.extend(PERSON_FACTS.iter().chain(COUPLE_FACTS).map(|(t, _)| *t));
        for c in &n.children {
            match c.tag.as_str() {
                "NAME" => names.extend(self.name(c)),
                "_MARNM" => {
                    let full = c.value.replace('/', " ").split_whitespace().collect::<Vec<_>>().join(" ");
                    if !full.is_empty() {
                        names.push(json!({ "conclusion": {}, "type": "MarriedName", "nameForms": [ { "fullText": full } ] }));
                    }
                }
                "SEX" => match c.value.trim().to_uppercase().chars().next() {
                    Some('M') => facts.push(json!({ "conclusion": {}, "type": { "variant": "Gender", "payload": { "value": "Male" } } })),
                    Some('F') => facts.push(json!({ "conclusion": {}, "type": { "variant": "Gender", "payload": { "value": "Female" } } })),
                    Some('X') => facts.push(json!({ "conclusion": {}, "type": { "variant": "Gender", "payload": { "value": "Intersex" } } })),
                    _ => {}
                },
                "FAMC" => {
                    if let Some(fam) = c.pointer() {
                        if let Some(p) = c.text("PEDI") {
                            self.pedi.entry(format!("{xref}|{fam}")).or_insert_with(|| p.to_lowercase());
                        }
                    }
                }
                "FAMS" => {}
                "OBJE" => {
                    if let Some(a) = self.artifact_of(c)? {
                        if self.write {
                            match self.first_media(&a) {
                                (Some(m), _) => artifacts.push(json!({ "target": { "_id": m } })),
                                (None, title) => notes.push(note(Some("Photo"), &format!("{} (the picture itself wasn't in your file)", title.unwrap_or_else(|| "A photo".into())))),
                            }
                        }
                    }
                }
                "_MTTAG" => {
                    if let Some(label) = c.pointer().and_then(|x| self.known.labels.get(x)) {
                        notes.push(note(Some("Ancestry tag"), label));
                    }
                }
                "AFN" if !c.value.trim().is_empty() => identifiers.push(json!({ "type": "External", "value": format!("urn:stemma:afn:{}", enc(&c.value)) })),
                "_FSFTID" if !c.value.trim().is_empty() => {
                    identifiers.push(json!({ "type": "External", "value": format!("https://www.familysearch.org/tree/person/details/{}", enc(&c.value)) }))
                }
                "SUBM" | "ANCI" | "DESI" => self.skip("links to whoever sent the file"),
                tag => {
                    if let Some((_, kind)) = PERSON_FACTS.iter().chain(COUPLE_FACTS).find(|(t, _)| *t == tag) {
                        match self.table_fact(c, *kind) {
                            Ok(f) => facts.push(f),
                            Err(kept) => notes.push(kept),
                        }
                    }
                }
            }
        }
        if self.write {
            for fam in self.known.lone.get(&xref).cloned().unwrap_or_default() {
                if let Some(node) = self.record(&fam)? {
                    for c in &node.children {
                        if let Some((_, kind)) = COUPLE_FACTS.iter().find(|(t, _)| *t == c.tag) {
                            match self.table_fact(c, *kind) {
                                Ok(f) => facts.push(f),
                                Err(kept) => notes.push(kept),
                            }
                        }
                    }
                }
            }
        }
        let mut g = self.gather(n, &handled);
        g.notes.splice(0..0, notes);
        let mut subject = json!({ "conclusion": g.conclusion(), "identifiers": identifiers });
        if !artifacts.is_empty() {
            subject["artifacts"] = json!(artifacts);
        }
        let mut p = json!({ "subject": subject });
        if !names.is_empty() {
            p["names"] = json!(names);
        }
        if !facts.is_empty() {
            p["facts"] = json!(facts);
        }
        self.current = None;
        Ok(p)
    }

    /// Reads one of the file's records again.
    pub fn record(&mut self, xref: &str) -> Result<Option<Node>> {
        let Some(r) = self.known.records.get(xref).cloned() else { return Ok(None) };
        let bytes = self.h.read_file(&self.known.text, r.off, r.len)?;
        let text = String::from_utf8_lossy(&bytes);
        Ok(lines::parse(&text, r.line).0.into_iter().next())
    }

    /// The couple's facts and gathered notes, without saving anything.
    pub fn couple_facts(&mut self, n: &Node) -> (Vec<Value>, Vec<Value>) {
        let mut facts = Vec::new();
        let mut notes = Vec::new();
        for c in &n.children {
            if let Some((_, kind)) = COUPLE_FACTS.iter().find(|(t, _)| *t == c.tag) {
                match self.table_fact(c, *kind) {
                    Ok(f) => facts.push(f),
                    Err(kept) => notes.push(kept),
                }
            }
        }
        (facts, notes)
    }

    fn parent_kind(&self, child: &str, fam: &str, own: Option<&str>) -> std::result::Result<Option<&'static str>, String> {
        let said = own.map(str::to_lowercase).or_else(|| self.known.pedi.get(&format!("{child}|{fam}")).cloned());
        match said.as_deref().map(str::trim) {
            None | Some("") | Some("birth") | Some("natural") | Some("biological") => Ok(Some("BiologicalParent")),
            Some("adopted") | Some("adoptive") => Ok(Some("AdoptiveParent")),
            Some("foster") => Ok(Some("FosterParent")),
            Some("step") | Some("stepchild") => Ok(Some("StepParent")),
            Some("guardian") | Some("ward") => Ok(Some("GuardianParent")),
            Some("sealing") => Err("Sealed to this parent (Latter-day Saints)".into()),
            Some("unknown") => Ok(None),
            Some(other) => Err(format!("Kind of parent: {other}")),
        }
    }

    /// A family: a Couple between its parents, and a ParentChild from each
    /// parent to each child, saved when writing.
    pub fn family(&mut self, n: &Node) -> Result<()> {
        let fam = n.xref.clone().unwrap_or_default();
        let fam_id = self.identifier(n);
        let person = |me: &Self, c: Option<&Node>| -> Option<(String, String)> {
            let x = c?.pointer()?;
            (me.tag_of(x) == Some("INDI")).then(|| (x.to_string(), me.id_of(x).unwrap_or_default().to_string()))
        };
        let husb = person(self, n.child("HUSB"));
        let wife = person(self, n.child("WIFE"));
        for c in n.children.iter().filter(|c| matches!(c.tag.as_str(), "HUSB" | "WIFE" | "CHIL")) {
            if let Some(x) = c.pointer() {
                if self.tag_of(x) != Some("INDI") {
                    self.problem(c.line, format!("a person (@{x}@) that isn't in the file"));
                }
            }
        }
        let (facts, mut notes) = self.couple_facts(n);
        let mut handled: Vec<&str> = vec!["HUSB", "WIFE", "CHIL", "SUBM", "OBJE"];
        handled.extend(COUPLE_FACTS.iter().map(|(t, _)| *t));
        let mut g = self.gather(n, &handled);
        for o in n.children_of("OBJE") {
            if self.artifact_of(o)?.is_some() {
                notes.push(note(Some("Photo"), "A photo was attached to this family in your old file."));
            }
        }
        if !self.write {
            return Ok(());
        }
        let made = self.report.couples + self.report.placeholders + self.report.parents;
        let seen = self.report.already;
        g.notes.splice(0..0, notes);
        let mut parents: Vec<(String, String, &str)> = husb.iter().map(|(x, i)| (x.clone(), i.clone(), "_FREL")).chain(wife.iter().map(|(x, i)| (x.clone(), i.clone(), "_MREL"))).collect();
        match (&husb, &wife) {
            (Some((_, h)), Some((_, w))) => {
                if self.h.lookup("Relationship", &fam_id, &json!([])).is_ok() {
                    self.report.already += 1;
                } else {
                    let mut r = json!({
                        "subject": { "conclusion": g.conclusion(), "identifiers": [ { "value": fam_id } ] },
                        "type": "Couple",
                        "person1": { "identifier": h },
                        "person2": { "identifier": w },
                    });
                    if !facts.is_empty() {
                        r["facts"] = json!(facts);
                    }
                    self.h.create("Relationship", &r)?;
                    self.report.couples += 1;
                }
            }
            (None, None) => {
                let children = n.children_of("CHIL").filter(|c| person(self, Some(c)).is_some()).count();
                if children >= 2 {
                    let id = format!("{fam_id}:unknown-parent");
                    if self.h.lookup("Person", &id, &json!([])).is_ok() {
                        self.report.already += 1;
                    } else {
                        self.h.create("Person", &unknown_parent(&id))?;
                        self.report.placeholders += 1;
                    }
                    parents.push(("unknown-parent".into(), id, ""));
                }
            }
            _ => {}
        }
        for c in n.children_of("CHIL") {
            let Some((child, child_id)) = person(self, Some(c)) else { continue };
            for (parent, parent_id, rel) in &parents {
                let id = format!("{fam_id}:{}:{}", enc(parent), enc(&child));
                if self.h.lookup("Relationship", &id, &json!([])).is_ok() {
                    self.report.already += 1;
                    continue;
                }
                let mut r = json!({
                    "subject": { "conclusion": {}, "identifiers": [ { "value": id } ] },
                    "type": "ParentChild",
                    "person1": { "identifier": parent_id },
                    "person2": { "identifier": child_id },
                });
                match self.parent_kind(&child, &fam, c.text(rel)) {
                    Ok(Some(kind)) => r["facts"] = json!([ { "conclusion": {}, "type": kind } ]),
                    Ok(None) => {}
                    Err(words) => r["subject"]["conclusion"]["notes"] = json!([ note(Some(KEPT), &words) ]),
                }
                self.h.create("Relationship", &r)?;
                self.report.parents += 1;
            }
        }
        let new = self.report.couples + self.report.placeholders + self.report.parents > made;
        let nothing_to_link = self.report.already == seen;
        if new || (nothing_to_link && self.report.people > 0) {
            self.report.families += 1;
        }
        Ok(())
    }

    fn author(&mut self, name: &str) -> Result<Value> {
        let id = format!("urn:stemma:gedcom:{}:author:{}", self.known.key, fnv(&fold(name)));
        if self.write && self.h.lookup("Agent", &id, &json!([])).is_err() {
            self.h.create("Agent", &json!({ "identifiers": [ { "value": id } ], "names": [ { "value": name } ] }))?;
        }
        Ok(json!({ "identifier": id }))
    }

    pub fn source(&mut self, n: &Node) -> Result<Value> {
        let id = self.identifier(n);
        let mut s = json!({ "identifiers": [ { "value": id } ] });
        let mut titles = Vec::new();
        let mut descriptions = Vec::new();
        let mut citations = Vec::new();
        let mut authors = Vec::new();
        let mut notes = Vec::new();
        let mut artifacts = Vec::new();
        for c in &n.children {
            let v = c.value.trim();
            match c.tag.as_str() {
                "TITL" | "ABBR" if !v.is_empty() => titles.push(json!({ "value": v })),
                "AUTH" if !v.is_empty() => authors.push(self.author(v)?),
                "PUBL" if !v.is_empty() => {
                    let mut said = vec![v.to_string()];
                    for k in ["PLAC", "DATE"] {
                        if let Some(x) = c.text(k) {
                            said.push(x.to_string());
                        }
                    }
                    descriptions.push(json!({ "value": format!("Published: {}", said.join(", ")) }));
                }
                "TEXT" if !v.is_empty() => citations.push(json!({ "value": v })),
                "REPO" => match c.pointer().filter(|x| self.tag_of(x) == Some("REPO")) {
                    Some(x) => {
                        s["repository"] = json!({ "identifier": self.id_of(x).unwrap_or_default() });
                        for k in &c.children {
                            match k.tag.as_str() {
                                "CALN" => notes.push(note(Some("Call number"), &render(k, 1))),
                                "NOTE" => notes.push(self.note_of(k)),
                                _ => notes.extend(self.keep(k)),
                            }
                        }
                    }
                    None => notes.push(note(Some("Repository"), &render(c, 1))),
                },
                "DATA" => notes.push(note(Some("What the source covers"), &render(c, 1))),
                "OBJE" => {
                    if let Some(a) = self.artifact_of(c)? {
                        artifacts.push(json!({ "artifact": { "identifier": a } }));
                    }
                }
                _ => {}
            }
        }
        let mut g = self.gather(n, &["TITL", "ABBR", "AUTH", "PUBL", "TEXT", "REPO", "DATA", "OBJE", "REFN"]);
        g.notes.splice(0..0, notes);
        for (k, v) in [("titles", titles), ("descriptions", descriptions), ("citations", citations), ("authors", authors), ("artifacts", artifacts)] {
            if !v.is_empty() {
                s[k] = json!(v);
            }
        }
        g.record(&mut s);
        Ok(s)
    }

    pub fn agent(&mut self, n: &Node) -> Value {
        let id = self.identifier(n);
        let mut a = json!({ "identifiers": [ { "value": id } ] });
        let mut notes = Vec::new();
        let mut phones = Vec::new();
        let mut emails = Vec::new();
        for c in &n.children {
            let v = c.value.trim();
            match c.tag.as_str() {
                "NAME" if !v.is_empty() => a["names"] = json!([ { "value": v } ]),
                "ADDR" => a["addresses"] = json!([address(c)]),
                "PHON" => {
                    let digits: String = v.chars().filter(|ch| ch.is_ascii_digit() || *ch == '+').collect();
                    if digits.is_empty() {
                        notes.push(note(Some("Telephone"), v));
                    } else {
                        phones.push(json!(format!("tel:{digits}")));
                    }
                }
                "EMAIL" if v.contains('@') && !v.contains(' ') => emails.push(json!(format!("mailto:{v}"))),
                "EMAIL" => notes.push(note(Some("Email"), v)),
                "WWW" if !v.contains(' ') && !v.is_empty() => {
                    a["homepage"] = json!(if v.contains("://") { v.to_string() } else { format!("http://{v}") })
                }
                "WWW" => notes.push(note(Some("Website"), v)),
                _ => {}
            }
        }
        if !phones.is_empty() {
            a["phones"] = json!(phones);
        }
        if !emails.is_empty() {
            a["emails"] = json!(emails);
        }
        let mut g = self.gather(n, &["NAME", "ADDR", "PHON", "EMAIL", "WWW", "FAX", "REFN"]);
        g.notes.splice(0..0, notes);
        g.record(&mut a);
        a
    }
}

/// A stand-in for the parent a family in the file never named, so that its
/// children stay brothers and sisters. Merging it with the real parent,
/// once found, moves every child across.
fn unknown_parent(id: &str) -> Value {
    let words = "This person was added because your file listed these children as one family without saying who their parents were. When you find out who this parent was, use Merge to combine them with this person.";
    json!({
        "subject": { "conclusion": { "notes": [ { "title": "Unknown parent", "text": words } ] }, "identifiers": [ { "value": id } ] },
        "names": [ { "conclusion": {}, "nameForms": [ { "fullText": "Unknown parent" } ] } ],
    })
}

fn address(n: &Node) -> Value {
    let mut a = json!({});
    for (tag, field) in [("ADR1", "street"), ("ADR2", "street2"), ("ADR3", "street3"), ("CITY", "city"), ("STAE", "province"), ("POST", "postalCode"), ("CTRY", "country")] {
        if let Some(v) = n.text(tag) {
            a[field] = json!(v);
        }
    }
    if a.get("street").is_none() {
        if let Some(first) = n.value.lines().next().filter(|l| !l.trim().is_empty()) {
            a["street"] = json!(first.trim());
        }
    }
    a
}

fn address_text(n: &Node) -> String {
    let mut lines: Vec<String> = n.value.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect();
    for tag in ["CITY", "STAE", "POST", "CTRY"] {
        if let Some(v) = n.text(tag) {
            if !lines.iter().any(|l| l.contains(v)) {
                lines.push(v.to_string());
            }
        }
    }
    lines.join(", ")
}

fn mime_of(ext: &str) -> (&'static str, &'static str) {
    match ext.trim_start_matches('.') {
        "jpg" | "jpeg" => ("image/jpeg", "Photograph"),
        "png" => ("image/png", "Photograph"),
        "gif" => ("image/gif", "Photograph"),
        "bmp" => ("image/bmp", "Photograph"),
        "tif" | "tiff" => ("image/tiff", "Photograph"),
        "webp" => ("image/webp", "Photograph"),
        "heic" => ("image/heic", "Photograph"),
        "mp3" => ("audio/mpeg", "AudioRecording"),
        "wav" => ("audio/wav", "AudioRecording"),
        "m4a" => ("audio/mp4", "AudioRecording"),
        "mp4" | "m4v" => ("video/mp4", "VideoRecording"),
        "mov" => ("video/quicktime", "VideoRecording"),
        "avi" => ("video/x-msvideo", "VideoRecording"),
        "pdf" => ("application/pdf", "Document"),
        "txt" => ("text/plain", "Document"),
        "htm" | "html" => ("text/html", "Document"),
        "doc" => ("application/msword", "Document"),
        "docx" => ("application/vnd.openxmlformats-officedocument.wordprocessingml.document", "Document"),
        _ => ("application/octet-stream", "Document"),
    }
}

/// A photo's path, compared without capitals, either kind of slash or
/// leading folders that differ.
pub fn media_key(path: &str) -> String {
    path.trim().replace('\\', "/").to_lowercase().split('/').filter(|p| !p.is_empty() && *p != ".").collect::<Vec<_>>().join("/")
}

/// The uploaded photo a `FILE` path means: the one whose path ends the
/// same way for the most folders. The folders a path names were on the old
/// computer, so only the end of it can be matched, but a ZIP keeps its
/// folders, so `1900/john.jpg` and `1950/john.jpg` stay apart.
pub fn media_for<'a>(media: &'a BTreeMap<String, String>, path: &str) -> Option<&'a String> {
    let want: Vec<String> = media_key(path).split('/').rev().map(str::to_string).collect();
    media
        .iter()
        .map(|(k, hash)| (k.split('/').rev().zip(&want).take_while(|(a, b)| a == b).count(), hash))
        .filter(|(n, _)| *n > 0)
        .fold(None, |best: Option<(usize, &String)>, (n, h)| match best {
            Some((b, _)) if b >= n => best,
            _ => Some((n, h)),
        })
        .map(|(_, h)| h)
}

/// The identifier a record keeps across imports: its `_UID`, or the file's
/// key and its xref.
pub fn record_id(key: &str, n: &Node) -> String {
    if let Some(uid) = n.text("_UID") {
        let uid = uid.trim();
        return if uid.contains(':') && !uid.contains(' ') { uid.to_string() } else { format!("urn:stemma:gedcom-uid:{}", enc(uid)) };
    }
    format!("urn:stemma:gedcom:{key}:{}", enc(n.xref.as_deref().unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_fact_fits_the_schema() {
        let schema = crate::gedcom::check::schema();
        for (tag, kind) in PERSON_FACTS.iter().chain(COUPLE_FACTS) {
            let ty = match *kind {
                F::Unit(v) | F::Noted(v, _) => json!(v),
                F::Word(v, _) | F::MaybeWord(v, _) => json!({ "variant": v, "payload": { "value": "Something" } }),
                F::Text(v) | F::Called(v, _) => json!({ "variant": v, "payload": { "value": { "value": "words" } } }),
                F::Int(v) => json!({ "variant": v, "payload": { "value": 1 } }),
                F::Typed(_) => continue,
            };
            let problems = crate::gedcom::check::payload(&schema, "Fact", &json!({ "conclusion": {}, "type": ty }));
            assert!(problems.is_empty(), "{tag}: {problems:?}");
            if let F::MaybeWord(v, _) = *kind {
                let bare = crate::gedcom::check::payload(&schema, "Fact", &json!({ "conclusion": {}, "type": v }));
                assert!(bare.is_empty(), "{tag} without a value: {bare:?}");
            }
        }
    }
}
