/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! `exportGedcom`: the tree, or some people and their families, as a
//! GEDCOM 5.5.1 file another program can open (`MAPPING-GEDCOM.md`).
//!
//! The arguments are `{ "people"?: [_id], "include"?: "ancestors" |
//! "descendants" | "both" | "none" }`; with no people, the whole tree. Each
//! record's identifier is written as `_UID`, so bringing the file back into
//! Stemma finds the same records. With photos, the answer is a ZIP holding
//! the `.ged` and a `media` folder. Anything GEDCOM has no place for is
//! written as a note, and the answer says what.
//!
//! The answer is `{ file, name, people, families, notes }`: the stored
//! file's hash and the name to save it as.

use super::date;
use crate::host::{id_of, items, Host};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use stemma_plugin_sdk::{json, Result, Value};

const PERSON_TAGS: &[(&str, &str)] = &[
    ("Birth", "BIRT"),
    ("Christening", "CHR"),
    ("Death", "DEAT"),
    ("Burial", "BURI"),
    ("Cremation", "CREM"),
    ("Adoption", "ADOP"),
    ("Baptism", "BAPM"),
    ("BarMitzvah", "BARM"),
    ("Blessing", "BLES"),
    ("AdultChristening", "CHRA"),
    ("Confirmation", "CONF"),
    ("FirstCommunion", "FCOM"),
    ("Ordination", "ORDN"),
    ("Naturalization", "NATU"),
    ("Emigration", "EMIG"),
    ("Immigration", "IMMI"),
    ("Census", "CENS"),
    ("Probate", "PROB"),
    ("Will", "WILL"),
    ("Retirement", "RETI"),
    ("Caste", "CAST"),
    ("PhysicalDescription", "DSCR"),
    ("Education", "EDUC"),
    ("NationalId", "IDNO"),
    ("Nationality", "NATI"),
    ("NumberOfChildren", "NCHI"),
    ("NumberOfMarriages", "NMR"),
    ("Occupation", "OCCU"),
    ("Property", "PROP"),
    ("Religion", "RELI"),
    ("Residence", "RESI"),
    ("OfficialPosition", "TITL"),
];

const COUPLE_TAGS: &[(&str, &str)] = &[
    ("Marriage", "MARR"),
    ("Divorce", "DIV"),
    ("DivorceFiling", "DIVF"),
    ("Engagement", "ENGA"),
    ("Annulment", "ANUL"),
    ("MarriageBanns", "MARB"),
    ("MarriageContract", "MARC"),
    ("MarriageLicense", "MARL"),
    ("NumberOfChildren", "NCHI"),
];

fn conclusion_sel() -> Value {
    json!({ "field": "conclusion", "select": [
        "private",
        { "field": "notes", "select": ["title", "text"] },
        { "field": "sources", "select": [ { "field": "source", "select": [] }, { "field": "locator", "select": ["type", { "field": "value", "select": ["value"] }] }, { "field": "notes", "select": ["title", "text"] } ] }
    ] })
}

fn fact_sel() -> Value {
    json!({ "field": "facts", "select": [
        "type",
        "qualifiers",
        { "field": "date", "select": ["original", "value"] },
        { "field": "place", "select": [] },
        conclusion_sel()
    ] })
}

fn subject_sel() -> Value {
    json!({ "field": "subject", "select": [
        { "field": "identifiers", "select": ["type", "value"] },
        { "field": "artifacts", "select": [ { "field": "target", "select": [] }, { "field": "artifact", "select": [] } ] },
        conclusion_sel()
    ] })
}

/// The next page of every record of `entity`, or `None` after the last.
/// `cursor` starts as `None` and is kept between calls.
fn next_page(h: &mut dyn Host, entity: &str, select: &Value, cursor: &mut Option<Option<String>>) -> Result<Option<Vec<Value>>> {
    let mut req = json!({ "limit": 500, "select": select });
    match cursor {
        Some(None) => return Ok(None),
        Some(Some(c)) => req["cursor"] = json!(c),
        None => {}
    }
    let page = h.search(entity, &req)?;
    *cursor = Some(page["next"].as_str().filter(|n| !n.is_empty()).map(str::to_string));
    Ok(Some(items(&page["items"]).to_vec()))
}

fn all(h: &mut dyn Host, entity: &str, select: Value) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    let mut cursor = None;
    while let Some(page) = next_page(h, entity, &select, &mut cursor)? {
        out.extend(page);
    }
    Ok(out)
}

/// GEDCOM lines, with long text split by `CONT` and `CONC`.
#[derive(Default)]
struct Out {
    text: String,
}

impl Out {
    fn line(&mut self, level: usize, tag: &str, value: &str) {
        let mut first = true;
        for piece in value.split('\n') {
            let piece = piece.trim_end_matches('\r');
            let (lvl, t) = if first { (level, tag) } else { (level + 1, "CONT") };
            first = false;
            let chars: Vec<char> = piece.chars().collect();
            let mut chunks = chars.chunks(200).map(|c| c.iter().collect::<String>());
            let head = chunks.next().unwrap_or_default();
            if head.is_empty() {
                self.text.push_str(&format!("{lvl} {t}\n"));
            } else {
                self.text.push_str(&format!("{lvl} {t} {head}\n"));
            }
            for rest in chunks {
                self.text.push_str(&format!("{} CONC {rest}\n", lvl + 1));
            }
        }
    }

    fn pointer(&mut self, level: usize, tag: &str, xref: &str) {
        self.text.push_str(&format!("{level} {tag} @{xref}@\n"));
    }
}

struct Ex<'a> {
    h: &'a mut dyn Host,
    out: Out,
    labels: BTreeMap<String, BTreeMap<String, String>>,
    places: BTreeMap<String, (String, Option<f64>, Option<f64>)>,
    xref: BTreeMap<String, String>,
    noted: BTreeMap<String, usize>,
}

impl Ex<'_> {
    fn label(&mut self, ty: &str, name: &str) -> String {
        if !self.labels.contains_key(ty) {
            let mut m = BTreeMap::new();
            fn walk(v: &Value, m: &mut BTreeMap<String, String>) {
                for c in items(v) {
                    if let (Some(n), Some(l)) = (c["name"].as_str(), c["label"].as_str()) {
                        m.insert(n.to_string(), l.to_string());
                    }
                    walk(&c["choices"], m);
                }
            }
            if let Ok(shown) = self.h.choices(ty) {
                walk(&shown["choices"], &mut m);
            }
            self.labels.insert(ty.to_string(), m);
        }
        self.labels[ty].get(name).cloned().unwrap_or_else(|| name.to_string())
    }

    fn noted(&mut self, what: &str) {
        *self.noted.entry(what.to_string()).or_default() += 1;
    }

    fn payload_text(&mut self, item: &Value) -> Option<String> {
        match &item["payload"]["value"] {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            Value::Object(o) => o.get("value").and_then(Value::as_str).map(str::to_string),
            _ => {
                let id = id_of(item)?;
                let v = self.h.query(id, &json!([ { "field": "value", "select": ["value"] } ])).ok()?;
                v["value"]["value"].as_str().map(str::to_string)
            }
        }
    }

    fn date(&mut self, level: usize, d: &Value) {
        let value = d["value"].as_str().unwrap_or_default();
        let original = d["original"].as_str().unwrap_or_default();
        match date::to_gedcom(value) {
            Some(g) => self.out.line(level, "DATE", &g),
            None if !original.is_empty() => self.out.line(level, "DATE", &format!("({})", original.replace(['(', ')'], ""))),
            None => {}
        }
    }

    fn conclusion(&mut self, level: usize, c: &Value) {
        for s in items(&c["sources"]) {
            let Some(x) = id_of(&s["source"]).and_then(|i| self.xref.get(i)).cloned() else { continue };
            self.out.pointer(level, "SOUR", &x);
            for l in items(&s["locator"]) {
                let v = l["value"]["value"].as_str().unwrap_or_default();
                match l["type"].as_str() {
                    Some("Page") | None => self.out.line(level + 1, "PAGE", v),
                    Some(other) => self.out.line(level + 1, "PAGE", &format!("{other} {v}")),
                }
            }
            for n in items(&s["notes"]) {
                let text = n["text"].as_str().unwrap_or_default();
                match n["title"].as_str() {
                    Some(t) if t != "Kept from your old file" => self.out.line(level + 1, "NOTE", &format!("{t}: {text}")),
                    _ => self.out.line(level + 1, "NOTE", text),
                }
            }
        }
        for n in items(&c["notes"]) {
            let text = n["text"].as_str().unwrap_or_default();
            match n["title"].as_str() {
                Some(t) if t != "Kept from your old file" => self.out.line(level, "NOTE", &format!("{t}: {text}")),
                _ => self.out.line(level, "NOTE", text),
            }
        }
    }

    fn place(&mut self, level: usize, p: &Value) {
        let Some((name, lat, long)) = id_of(p).and_then(|i| self.places.get(i)).cloned() else { return };
        self.out.line(level, "PLAC", &name);
        if let (Some(la), Some(lo)) = (lat, long) {
            self.out.line(level + 1, "MAP", "");
            self.out.line(level + 2, "LATI", &format!("{}{}", if la < 0.0 { 'S' } else { 'N' }, la.abs()));
            self.out.line(level + 2, "LONG", &format!("{}{}", if lo < 0.0 { 'W' } else { 'E' }, lo.abs()));
        }
    }

    fn fact(&mut self, f: &Value, couple: bool) {
        let ty = &f["type"];
        let (variant, payload) = match ty {
            Value::String(s) => (s.clone(), None),
            v => (v["variant"].as_str().unwrap_or_default().to_string(), Some(v.clone())),
        };
        let table = if couple { COUPLE_TAGS } else { PERSON_TAGS };
        let mut value = payload.as_ref().and_then(|p| self.payload_text(p)).unwrap_or_default();
        let value_type = match variant.as_str() {
            "Occupation" => Some("OccupationType"),
            "Religion" => Some("ReligionType"),
            "Nationality" | "Naturalization" => Some("NationalityType"),
            "Caste" => Some("CasteType"),
            "OfficialPosition" | "Ordination" => Some("OfficialPositionType"),
            _ => None,
        };
        if let Some(t) = value_type {
            value = self.label(t, &value);
        }
        match table.iter().find(|(v, _)| *v == variant) {
            Some((_, "ORDN")) => {
                self.out.line(1, "ORDN", "");
                if !value.is_empty() {
                    self.out.line(2, "TYPE", &value);
                }
            }
            Some((_, tag)) => self.out.line(1, tag, &value),
            None if payload.is_some() => {
                let label = self.label("FactType", &variant);
                self.out.line(1, "FACT", &value);
                self.out.line(2, "TYPE", &label);
            }
            None => {
                let label = self.label("FactType", &variant);
                self.out.line(1, "EVEN", "");
                self.out.line(2, "TYPE", &label);
            }
        }
        if f["date"].is_object() {
            self.date(2, &f["date"].clone());
        }
        if f["place"].is_object() {
            self.place(2, &f["place"].clone());
        }
        for q in items(&f["qualifiers"]).to_vec() {
            let (name, v) = match &q {
                Value::String(s) => (s.clone(), None),
                o => (o["variant"].as_str().unwrap_or_default().to_string(), self.payload_text(o)),
            };
            match (name.as_str(), v) {
                ("Age", Some(a)) => self.out.line(2, "AGE", &a),
                ("Cause", Some(c)) => {
                    let l = self.label("FactCauseType", &c);
                    self.out.line(2, "CAUS", &l)
                }
                ("Religion", Some(r)) => {
                    let l = self.label("ReligionType", &r);
                    self.out.line(2, "RELI", &l)
                }
                (other, v) => {
                    let l = self.label("FactQualifierType", other);
                    self.out.line(2, "NOTE", &match v {
                        Some(v) => format!("{l}: {v}"),
                        None => l,
                    });
                    self.noted("details of facts GEDCOM has no place for");
                }
            }
        }
        self.conclusion(2, &f["conclusion"].clone());
    }

    fn name(&mut self, n: &Value) {
        let forms = items(&n["nameForms"]).to_vec();
        let Some(form) = forms.first() else { return };
        let parts = items(&form["parts"]).to_vec();
        let get = |ty: &str, q: Option<&str>| -> Vec<String> {
            parts
                .iter()
                .filter(|p| p["type"].as_str() == Some(ty))
                .filter(|p| match q {
                    Some(q) => items(&p["qualifiers"]).iter().any(|x| x.as_str() == Some(q) || x["variant"].as_str() == Some(q)),
                    None => !items(&p["qualifiers"]).iter().any(|x| matches!(x.as_str(), Some("Familiar") | Some("Particle"))),
                })
                .filter_map(|p| p["value"].as_str().map(str::to_string))
                .collect()
        };
        let given = get("Given", None).join(" ");
        let surname = get("Surname", None).join(" ");
        let particle = get("Surname", Some("Particle")).join(" ");
        let prefix = get("Prefix", None).join(" ");
        let suffix = get("Suffix", None).join(" ");
        let nick = get("Given", Some("Familiar")).join(" ");
        let full = form["fullText"].as_str().unwrap_or_default();
        let value = if parts.is_empty() {
            full.to_string()
        } else {
            let sur = [particle.as_str(), surname.as_str()].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" ");
            [prefix.as_str(), given.as_str(), &format!("/{sur}/"), suffix.as_str()].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" ")
        };
        self.out.line(1, "NAME", &value);
        for (tag, v) in [("NPFX", &prefix), ("GIVN", &given), ("NICK", &nick), ("SPFX", &particle), ("SURN", &surname), ("NSFX", &suffix)] {
            if !v.is_empty() {
                self.out.line(2, tag, v);
            }
        }
        match n["type"].as_str() {
            Some("BirthName") => self.out.line(2, "TYPE", "birth"),
            Some("MarriedName") => self.out.line(2, "TYPE", "married"),
            Some("AlsoKnownAs") => self.out.line(2, "TYPE", "aka"),
            Some(other) => {
                let l = self.label("NameType", other);
                self.out.line(2, "TYPE", &l)
            }
            None => {}
        }
        for f in forms.iter().skip(1) {
            if let Some(t) = f["fullText"].as_str() {
                self.out.line(2, "ROMN", t);
            }
        }
        self.conclusion(2, &n["conclusion"]);
    }
}

fn primary(subject_or_record: &Value) -> Option<String> {
    let ids = items(&subject_or_record["identifiers"]);
    ids.iter()
        .find(|i| i["type"].as_str().is_none_or(|t| t == "Primary"))
        .or(ids.first())
        .and_then(|i| i["value"].as_str())
        .map(str::to_string)
}

fn gender(p: &Value) -> Option<&str> {
    items(&p["facts"]).iter().find(|f| f["type"]["variant"].as_str() == Some("Gender")).and_then(|f| f["type"]["payload"]["value"].as_str())
}

/// The people to export: those chosen, and their ancestors or descendants.
fn chosen(args: &Value, people: &[String], rels: &[Value]) -> BTreeSet<String> {
    let all: BTreeSet<String> = people.iter().cloned().collect();
    let picked: Vec<String> = items(&args["people"]).iter().filter_map(Value::as_str).map(str::to_string).collect();
    if picked.is_empty() {
        return all;
    }
    let include = args["include"].as_str().unwrap_or("none");
    let mut keep: BTreeSet<String> = picked.iter().cloned().collect();
    let mut queue: VecDeque<(String, bool)> = VecDeque::new();
    for p in &picked {
        if include == "ancestors" || include == "both" {
            queue.push_back((p.clone(), true));
        }
        if include == "descendants" || include == "both" {
            queue.push_back((p.clone(), false));
        }
    }
    while let Some((p, up)) = queue.pop_front() {
        for r in rels.iter().filter(|r| r["type"].as_str() == Some("ParentChild")) {
            let (parent, child) = (id_of(&r["person1"]).unwrap_or_default(), id_of(&r["person2"]).unwrap_or_default());
            let next = if up && child == p { parent } else if !up && parent == p { child } else { continue };
            if keep.insert(next.to_string()) {
                queue.push_back((next.to_string(), up));
            }
        }
    }
    keep.retain(|k| all.contains(k));
    keep
}

fn person_sel() -> Value {
    json!([
        subject_sel(),
        { "field": "names", "select": ["type", conclusion_sel(), { "field": "nameForms", "select": ["fullText", { "field": "parts", "select": ["type", "value", "qualifiers"] }] }] },
        fact_sel(),
        { "field": "events", "select": ["type", { "field": "date", "select": ["original", "value"] }, { "field": "place", "select": [] }], "edge": ["type"] },
        { "field": "roles", "select": [{ "field": "names", "select": ["value"] }], "edge": ["type"] }
    ])
}

fn source_sel() -> Value {
    json!([
        { "field": "identifiers", "select": ["type", "value"] },
        { "field": "titles", "select": ["value"] },
        { "field": "descriptions", "select": ["value"] },
        { "field": "citations", "select": ["value"] },
        { "field": "notes", "select": ["title", "text"] },
        { "field": "authors", "select": [{ "field": "names", "select": ["value"] }] },
        { "field": "repository", "select": [] }
    ])
}

/// A family to write: its parents, the couple record if there is one, and
/// its children with how each belongs.
type Family = (Option<String>, Option<String>, Option<Value>, Vec<(String, Option<&'static str>)>);

fn families(rels: &[Value], female: &BTreeSet<String>, ex: &mut Ex) -> Vec<Family> {
    let mut out: Vec<Family> = Vec::new();
    for r in rels.iter().filter(|r| r["type"].as_str() == Some("Couple")) {
        let (a, b) = (id_of(&r["person1"]).unwrap_or_default().to_string(), id_of(&r["person2"]).unwrap_or_default().to_string());
        let (husb, wife) = if female.contains(&a) && !female.contains(&b) { (b, a) } else { (a, b) };
        out.push((Some(husb), Some(wife), Some(r.clone()), Vec::new()));
    }
    let mut parents_of: BTreeMap<(String, &'static str), Vec<String>> = BTreeMap::new();
    for r in rels.iter().filter(|r| r["type"].as_str() == Some("ParentChild")) {
        let kind = items(&r["facts"]).iter().find_map(|f| match f["type"].as_str() {
            Some("AdoptiveParent") => Some("adopted"),
            Some("FosterParent") => Some("foster"),
            Some("BiologicalParent") => Some("birth"),
            _ => None,
        });
        let key = (id_of(&r["person2"]).unwrap_or_default().to_string(), kind.unwrap_or(""));
        parents_of.entry(key).or_default().push(id_of(&r["person1"]).unwrap_or_default().to_string());
    }
    for ((child, kind), mut parents) in parents_of {
        parents.sort();
        parents.dedup();
        let pedi = (!kind.is_empty()).then_some(kind);
        let found = out.iter_mut().find(|f| {
            let mut have: Vec<String> = f.0.iter().chain(f.1.iter()).cloned().collect();
            have.sort();
            have == parents
        });
        match found {
            Some(f) => f.3.push((child, pedi)),
            None => {
                let is_f = |x: &String| female.contains(x);
                let (husb, wife) = match parents.as_slice() {
                    [one] if is_f(one) => (None, Some(one.clone())),
                    [one] => (Some(one.clone()), None),
                    [a, b, ..] if is_f(a) && !is_f(b) => (Some(b.clone()), Some(a.clone())),
                    [a, b, ..] => (Some(a.clone()), Some(b.clone())),
                    [] => (None, None),
                };
                if parents.len() > 2 {
                    ex.noted("children with more than two parents of the same kind (only two could be written)");
                }
                out.push((husb, wife, None, vec![(child, pedi)]));
            }
        }
    }
    out
}

/// A photo to put in the ZIP: its name there and its stored file.
struct Photo {
    name: String,
    hash: String,
}

/// The most photos, in bytes, one export packs: each call into a plugin
/// may only do so much work, and every byte is read twice.
const PHOTO_BUDGET: u64 = 150 * 1024 * 1024;
const PIECE: u32 = 4 * 1024 * 1024;

impl Ex<'_> {
    fn person(&mut self, p: &Value, families: &[Family], photos: &mut Vec<Photo>, objects: &mut Vec<(String, String, String, String)>) -> Result<()> {
        let id = id_of(p).unwrap_or_default().to_string();
        let x = self.xref[&id].clone();
        self.out.text.push_str(&format!("0 @{x}@ INDI\n"));
        let subject = p["subject"].clone();
        if let Some(uid) = primary(&subject) {
            self.out.line(1, "_UID", &uid);
        }
        if subject["conclusion"]["private"].as_bool() == Some(true) {
            self.out.line(1, "RESN", "privacy");
        }
        for n in items(&p["names"]).to_vec() {
            self.name(&n);
        }
        match gender(p) {
            Some("Male") => self.out.line(1, "SEX", "M"),
            Some("Female") => self.out.line(1, "SEX", "F"),
            Some(_) => self.out.line(1, "SEX", "X"),
            None => {}
        }
        for f in items(&p["facts"]).to_vec() {
            if f["type"]["variant"].as_str() != Some("Gender") {
                self.fact(&f, false);
            }
        }
        for e in items(&p["events"]).to_vec() {
            let ty = e["type"].as_str().unwrap_or_default().to_string();
            match PERSON_TAGS.iter().chain(COUPLE_TAGS).find(|(v, _)| *v == ty) {
                Some((_, tag)) => self.out.line(1, tag, ""),
                None => {
                    self.out.line(1, "EVEN", "");
                    let l = self.label("EventType", &ty);
                    self.out.line(2, "TYPE", &l);
                }
            }
            if e["date"].is_object() {
                self.date(2, &e["date"]);
            }
            if e["place"].is_object() {
                self.place(2, &e["place"]);
            }
            if let Some(role) = e["edge"]["type"].as_str().filter(|r| *r != "Principal") {
                let l = self.label("EventRoleType", role);
                self.out.line(2, "NOTE", &format!("Role: {l}"));
                self.noted("roles people played in shared events");
            }
        }
        for g in items(&p["roles"]).to_vec() {
            let name = items(&g["names"]).first().and_then(|n| n["value"].as_str()).unwrap_or("a group").to_string();
            let role = g["edge"]["type"].as_str().map(|r| format!(" ({r})")).unwrap_or_default();
            self.out.line(1, "NOTE", &format!("Member of {name}{role}"));
            self.noted("groups people belonged to");
        }
        for (i, f) in families.iter().enumerate() {
            if f.0.as_deref() == Some(&id) || f.1.as_deref() == Some(&id) {
                self.out.pointer(1, "FAMS", &format!("F{}", i + 1));
            }
            if let Some((_, pedi)) = f.3.iter().find(|(c, _)| *c == id) {
                self.out.pointer(1, "FAMC", &format!("F{}", i + 1));
                if let Some(p) = pedi {
                    self.out.line(2, "PEDI", p);
                }
            }
        }
        for a in items(&subject["artifacts"]).to_vec() {
            let Some(media) = id_of(&a["target"]) else { continue };
            let m = self.h.query(media, &json!(["mime", "data"]))?;
            let Some(hash) = m["data"].as_str().or_else(|| m["data"]["hash"].as_str()).map(str::to_string) else { continue };
            let ext = ext_of(m["mime"].as_str().unwrap_or_default());
            let name = format!("media/{}.{ext}", &hash[..hash.len().min(16)]);
            if !photos.iter().any(|p| p.name == name) {
                photos.push(Photo { name: name.clone(), hash });
            }
            let ox = format!("O{}", objects.len() + 1);
            self.out.pointer(1, "OBJE", &ox);
            let title = id_of(&a["artifact"])
                .and_then(|i| self.h.query(i, &json!([{ "field": "titles", "select": ["value"] }])).ok())
                .and_then(|v| items(&v["titles"]).first().and_then(|t| t["value"].as_str()).map(str::to_string))
                .unwrap_or_default();
            objects.push((ox, name, ext.to_string(), title));
        }
        self.conclusion(1, &subject["conclusion"]);
        Ok(())
    }

    fn source(&mut self, s: &Value, repos: &mut Vec<String>) {
        let x = self.xref[id_of(s).unwrap_or_default()].clone();
        self.out.text.push_str(&format!("0 @{x}@ SOUR\n"));
        if let Some(uid) = primary(s) {
            self.out.line(1, "_UID", &uid);
        }
        let values = |v: &Value| items(v).iter().filter_map(|t| t["value"].as_str()).map(str::to_string).collect::<Vec<_>>();
        if let Some(t) = values(&s["titles"]).first() {
            self.out.line(1, "TITL", t);
        }
        let authors: Vec<String> = items(&s["authors"]).iter().filter_map(|a| items(&a["names"]).first().and_then(|n| n["value"].as_str())).map(str::to_string).collect();
        if !authors.is_empty() {
            self.out.line(1, "AUTH", &authors.join(", "));
        }
        for d in values(&s["descriptions"]) {
            self.out.line(1, "PUBL", d.trim_start_matches("Published: "));
        }
        for t in values(&s["citations"]) {
            self.out.line(1, "TEXT", &t);
        }
        if let Some(r) = id_of(&s["repository"]) {
            let i = match repos.iter().position(|x| x == r) {
                Some(i) => i,
                None => {
                    repos.push(r.to_string());
                    repos.len() - 1
                }
            };
            self.out.pointer(1, "REPO", &format!("R{}", i + 1));
        }
        for n in items(&s["notes"]) {
            self.out.line(1, "NOTE", n["text"].as_str().unwrap_or_default());
        }
    }

    fn repository(&mut self, i: usize, r: &str) -> Result<()> {
        let a = self.h.query(r, &json!([{ "field": "names", "select": ["value"] }, { "field": "identifiers", "select": ["type", "value"] }, "phones", "emails", "homepage"]))?;
        self.out.text.push_str(&format!("0 @R{}@ REPO\n", i + 1));
        if let Some(uid) = primary(&a) {
            self.out.line(1, "_UID", &uid);
        }
        let name = items(&a["names"]).first().and_then(|n| n["value"].as_str()).unwrap_or("Repository").to_string();
        self.out.line(1, "NAME", &name);
        for p in items(&a["phones"]).iter().filter_map(Value::as_str) {
            self.out.line(1, "PHON", p.trim_start_matches("tel:"));
        }
        for e in items(&a["emails"]).iter().filter_map(Value::as_str) {
            self.out.line(1, "EMAIL", e.trim_start_matches("mailto:"));
        }
        if let Some(w) = a["homepage"].as_str() {
            self.out.line(1, "WWW", w);
        }
        Ok(())
    }

    /// The `.ged`, with its photos in a ZIP if there are any, stored a
    /// piece at a time. Photos beyond the budget are left out and listed.
    fn store(&mut self, ged: Vec<u8>, photos: &[Photo]) -> Result<(String, String)> {
        if photos.is_empty() {
            return Ok((self.h.store_file(&ged)?, "family-tree.ged".into()));
        }
        let file = self.h.begin_file()?;
        let mut zip = super::zip::Writer::default();
        let mut used = 0u64;
        for p in photos {
            let mut crc = 0u32;
            let mut size = 0u64;
            loop {
                let piece = self.h.read_file(&p.hash, size, PIECE)?;
                if piece.is_empty() {
                    break;
                }
                crc = super::zip::crc32_update(crc, &piece);
                size += piece.len() as u64;
            }
            if used + size > PHOTO_BUDGET {
                self.noted("photos left out because there were too many to pack at once (save fewer people at a time)");
                continue;
            }
            used += size;
            let head = zip.start(&p.name, crc, size);
            self.h.write_file(file, &head)?;
            let mut at = 0u64;
            while at < size {
                let piece = self.h.read_file(&p.hash, at, PIECE)?;
                if piece.is_empty() {
                    break;
                }
                at += piece.len() as u64;
                self.h.write_file(file, &piece)?;
            }
        }
        let head = zip.start("family-tree.ged", super::zip::crc32(&ged), ged.len() as u64);
        self.h.write_file(file, &head)?;
        self.h.write_file(file, &ged)?;
        self.h.write_file(file, &zip.finish())?;
        Ok((self.h.finish_file(file)?, "family-tree.zip".into()))
    }
}

pub fn export(h: &mut dyn Host, args: &Value) -> Result<Value> {
    let rels = all(h, "Relationship", json!([
        "type",
        { "field": "person1", "select": [] },
        { "field": "person2", "select": [] },
        fact_sel(),
        subject_sel()
    ]))?;
    let mut ids: Vec<String> = Vec::new();
    let mut female: BTreeSet<String> = BTreeSet::new();
    let mut cursor = None;
    while let Some(page) = next_page(h, "Person", &json!([{ "field": "facts", "select": ["type"] }]), &mut cursor)? {
        for p in page {
            let id = id_of(&p).unwrap_or_default().to_string();
            if gender(&p) == Some("Female") {
                female.insert(id.clone());
            }
            ids.push(id);
        }
    }
    let keep = chosen(args, &ids, &rels);
    let rels: Vec<Value> = rels
        .into_iter()
        .filter(|r| [&r["person1"], &r["person2"]].iter().all(|p| id_of(p).is_some_and(|i| keep.contains(i))))
        .collect();
    let places = all(h, "Place", json!([{ "field": "names", "select": ["value"] }, "latitude", "longitude"]))?;
    let sources: Vec<String> = all(h, "Source", json!([]))?.iter().filter_map(id_of).map(str::to_string).collect();

    let mut ex = Ex { h, out: Out::default(), labels: BTreeMap::new(), places: BTreeMap::new(), xref: BTreeMap::new(), noted: BTreeMap::new() };
    for p in &places {
        if let Some(id) = id_of(p) {
            let name = items(&p["names"]).first().and_then(|n| n["value"].as_str()).unwrap_or_default().to_string();
            ex.places.insert(id.to_string(), (name, p["latitude"].as_f64(), p["longitude"].as_f64()));
        }
    }
    drop(places);
    for (i, id) in ids.iter().filter(|i| keep.contains(*i)).enumerate() {
        ex.xref.insert(id.clone(), format!("I{}", i + 1));
    }
    for (i, id) in sources.iter().enumerate() {
        ex.xref.insert(id.clone(), format!("S{}", i + 1));
    }
    let fams = families(&rels, &female, &mut ex);
    drop(rels);

    let now = ex.h.context().now_ms;
    ex.out.line(0, "HEAD", "");
    ex.out.line(1, "SOUR", "STEMMA");
    ex.out.line(2, "NAME", "Stemma");
    ex.out.line(2, "VERS", env!("CARGO_PKG_VERSION"));
    ex.out.line(1, "DATE", &date::to_gedcom(&day_string(now.div_euclid(86_400_000))).unwrap_or_default());
    ex.out.line(1, "SUBM", "@U1@");
    ex.out.line(1, "GEDC", "");
    ex.out.line(2, "VERS", "5.5.1");
    ex.out.line(2, "FORM", "LINEAGE-LINKED");
    ex.out.line(1, "CHAR", "UTF-8");

    let mut photos: Vec<Photo> = Vec::new();
    let mut objects: Vec<(String, String, String, String)> = Vec::new();
    let mut people = 0;
    let mut cursor = None;
    while let Some(page) = next_page(ex.h, "Person", &person_sel(), &mut cursor)? {
        for p in page.iter().filter(|p| id_of(p).is_some_and(|i| keep.contains(i))) {
            ex.person(p, &fams, &mut photos, &mut objects)?;
            people += 1;
        }
    }
    for (i, (husb, wife, rel, children)) in fams.iter().enumerate() {
        ex.out.text.push_str(&format!("0 @F{}@ FAM\n", i + 1));
        if let Some(uid) = rel.as_ref().and_then(|r| primary(&r["subject"])) {
            ex.out.line(1, "_UID", &uid);
        }
        if let Some(x) = husb.as_ref().and_then(|h| ex.xref.get(h)).cloned() {
            ex.out.pointer(1, "HUSB", &x);
        }
        if let Some(x) = wife.as_ref().and_then(|w| ex.xref.get(w)).cloned() {
            ex.out.pointer(1, "WIFE", &x);
        }
        for (c, _) in children {
            if let Some(x) = ex.xref.get(c).cloned() {
                ex.out.pointer(1, "CHIL", &x);
            }
        }
        if let Some(r) = rel {
            for f in items(&r["facts"]).to_vec() {
                ex.fact(&f, true);
            }
            ex.conclusion(1, &r["subject"]["conclusion"].clone());
        }
    }
    let mut repos: Vec<String> = Vec::new();
    let mut cursor = None;
    while let Some(page) = next_page(ex.h, "Source", &source_sel(), &mut cursor)? {
        for src in &page {
            ex.source(src, &mut repos);
        }
    }
    for (i, r) in repos.clone().iter().enumerate() {
        ex.repository(i, r)?;
    }
    for (x, name, ext, title) in &objects {
        ex.out.text.push_str(&format!("0 @{x}@ OBJE\n"));
        ex.out.line(1, "FILE", name);
        ex.out.line(2, "FORM", ext);
        if !title.is_empty() {
            ex.out.line(2, "TITL", title);
        }
    }
    ex.out.text.push_str("0 @U1@ SUBM\n1 NAME Stemma\n0 TRLR\n");
    let ged = std::mem::take(&mut ex.out.text).into_bytes();
    let (file, name) = ex.store(ged, &photos)?;
    let notes: Vec<Value> = ex.noted.iter().map(|(what, n)| json!({ "what": what, "count": n })).collect();
    Ok(json!({ "file": file, "name": name, "people": people, "families": fams.len(), "notes": notes }))
}

fn day_string(days_since_1970: i64) -> String {
    let (y, m, d) = civil(days_since_1970);
    format!("+{y:04}-{m:02}-{d:02}")
}

fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

fn ext_of(mime: &str) -> &'static str {
    match mime {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "image/bmp" => "bmp",
        "image/tiff" => "tif",
        "image/webp" => "webp",
        "image/heic" => "heic",
        "audio/mpeg" => "mp3",
        "audio/wav" => "wav",
        "video/mp4" => "mp4",
        "video/quicktime" => "mov",
        "application/pdf" => "pdf",
        "text/plain" => "txt",
        _ => "bin",
    }
}
