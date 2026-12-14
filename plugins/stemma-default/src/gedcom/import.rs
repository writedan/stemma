/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! `importGedcom`: a GEDCOM file, or a ZIP holding one with its photos,
//! into the tree, in steps the host runs one after another (D38, D57).
//!
//! 1. **unzip** (for a ZIP): its files are stored one by one, the family
//!    tree file to be read and the photos to be linked.
//! 2. **decode**: the file's characters are worked out, the text stored
//!    decoded, and every record found. Nothing is saved to the tree.
//! 3. **collect**: the records are read about 2,000 at a time for the words
//!    for the user's lists, the places, and how children belong to families.
//! 4. **review**: if any of those words are new, the import stops and asks
//!    the person about them, then carries on with their answers.
//! 5. **places**, 6. **records** (repositories, sources, photos, people),
//!    7. **links** (families): about 500 at a time.
//!
//! The steps are small because each call into a plugin has a limit on its
//! memory and work (64 MiB), so no step holds more than one copy of the
//! file, or one photo, at a time.
//!
//! What the read learnt is stored as a file ([`Known`]); the cursor holds
//! its hash, the step, the position and the report so far, so a stopped
//! import carries on where it was. Every record is found by its identifier
//! before it is made, so importing the same file again makes nothing new.

use super::charset;
use super::lines::{self, Node};
use super::map::{record_id, Ctx, Known, PlaceRec, Rec, Report};
use super::vocab::{self, Hit};
use super::{base_name, fnv, zip};
use crate::host::{read_all, Host};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use stemma_plugin_sdk::{json, Error, Result, Step, Value};

const CHUNK: usize = 500;
const FAMILIES: usize = 200;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Cursor {
    step: String,
    pos: usize,
    known: String,
    report: Report,
}

fn save(h: &mut dyn Host, known: &Known) -> Result<String> {
    h.store_file(&stemma_plugin_sdk::serde_json::to_vec(known)?)
}

fn load(h: &mut dyn Host, hash: &str) -> Result<Known> {
    let bytes = read_all(h, hash, u64::MAX)?;
    Ok(stemma_plugin_sdk::serde_json::from_slice(&bytes)?)
}

fn more(c: &Cursor) -> Result<Step> {
    Ok(Step::More(stemma_plugin_sdk::serde_json::to_string(c)?))
}

/// One step of the import.
pub fn step(h: &mut dyn Host, cursor: Option<String>, input: &Value) -> Result<Step> {
    let Some(text) = cursor else { return start(h, input) };
    let mut c: Cursor = stemma_plugin_sdk::serde_json::from_str(&text)?;
    match c.step.as_str() {
        "unzip" => unzip(h, c),
        "decode" => decode(h, c, input),
        "collect" => collect(h, c),
        "review" => review(h, c, input),
        "places" => {
            let known = load(h, &c.known)?;
            let end = (c.pos + CHUNK).min(known.places.len());
            let mut ctx = Ctx::new(h, true, &known, &mut c.report);
            for p in known.places.values().skip(c.pos).take(end - c.pos) {
                place(&mut ctx, p)?;
            }
            c.pos = end;
            if end >= known.places.len() {
                c.step = "records".into();
                c.pos = 0;
            }
            more(&c)
        }
        "records" => {
            let known = load(h, &c.known)?;
            let order = in_order(&known, &["REPO", "SOUR", "OBJE", "INDI"]);
            let end = (c.pos + CHUNK).min(order.len());
            let mut ctx = Ctx::new(h, true, &known, &mut c.report);
            for x in &order[c.pos..end] {
                record(&mut ctx, x)?;
            }
            c.pos = end;
            if end >= order.len() {
                c.step = "links".into();
                c.pos = 0;
            }
            more(&c)
        }
        "links" => {
            let known = load(h, &c.known)?;
            let order = in_order(&known, &["FAM"]);
            let end = (c.pos + FAMILIES).min(order.len());
            let mut ctx = Ctx::new(h, true, &known, &mut c.report);
            for x in &order[c.pos..end] {
                if let Some(n) = ctx.record(x)? {
                    ctx.family(&n)?;
                }
            }
            c.pos = end;
            if end >= order.len() {
                return Ok(Step::Done(Some(summary(&c.report))));
            }
            more(&c)
        }
        other => Err(Error::new(format!("This import stopped at a step ({other}) Stemma doesn't know. Start it again."))),
    }
}

/// The records with these tags, in the order they are made.
fn in_order(known: &Known, tags: &[&str]) -> Vec<String> {
    let mut v: Vec<(usize, u64, &String)> = known
        .records
        .iter()
        .filter_map(|(x, r)| tags.iter().position(|t| *t == r.tag).map(|p| (p, r.off, x)))
        .collect();
    v.sort();
    v.into_iter().map(|(_, _, x)| x.clone()).collect()
}

fn place(ctx: &mut Ctx, p: &PlaceRec) -> Result<()> {
    let id = ctx.place_id(&p.name);
    if ctx.h.lookup("Place", &id, &json!([])).is_ok() {
        ctx.report.already += 1;
        return Ok(());
    }
    let mut v = json!({ "subject": { "conclusion": {}, "identifiers": [ { "value": id } ] }, "names": [ { "value": p.name } ] });
    if let (Some(lat), Some(long)) = (p.latitude, p.longitude) {
        v["latitude"] = json!(lat);
        v["longitude"] = json!(long);
    }
    ctx.h.create("Place", &v)?;
    ctx.report.places += 1;
    Ok(())
}

fn record(ctx: &mut Ctx, xref: &str) -> Result<()> {
    let Some(n) = ctx.record(xref)? else { return Ok(()) };
    let entity = match n.tag.as_str() {
        "INDI" => "Person",
        "SOUR" => "Source",
        "REPO" => "Agent",
        "OBJE" => "Artifact",
        _ => return Ok(()),
    };
    let id = ctx.known.records[xref].id.clone();
    if ctx.h.lookup(entity, &id, &json!([])).is_ok() {
        ctx.report.already += 1;
        return Ok(());
    }
    let payload = match entity {
        "Person" => ctx.person(&n)?,
        "Source" => ctx.source(&n)?,
        "Agent" => ctx.agent(&n),
        _ => ctx.artifact(&n, &id),
    };
    ctx.h.create(entity, &payload)?;
    match entity {
        "Person" => ctx.report.people += 1,
        "Source" => ctx.report.sources += 1,
        "Agent" => ctx.report.repositories += 1,
        _ => ctx.report.media += 1,
    }
    Ok(())
}

fn not_gedcom() -> Error {
    Error::new("This doesn't look like a GEDCOM file. Family tree programs can save one: look for \"Export\" and choose GEDCOM, which makes a file ending in .ged.")
}

const COLLECT: usize = 2000;
const UNZIP_BYTES: u64 = 24 * 1024 * 1024;
const LARGEST: u64 = 40 * 1024 * 1024;

fn too_big() -> Error {
    Error::new("This family tree file is too big for Stemma to read in one go (the limit is about 40 MB). If it's in a ZIP with photos, try the family tree file on its own, and add the photos afterwards.")
}

/// The first step: is it a ZIP, and which photos came with it?
fn start(h: &mut dyn Host, input: &Value) -> Result<Step> {
    let hash = input["hash"].as_str().ok_or_else(|| Error::new("The import was started without a file."))?.to_string();
    let size = input["size"].as_u64().unwrap_or(0);
    if size == 0 {
        return Err(Error::new("The file to import is empty."));
    }
    let mut known = Known::default();
    if let Some(given) = input["media"].as_object() {
        for (name, hash) in given {
            if let Some(hash) = hash.as_str() {
                known.media.insert(super::map::media_key(name), hash.to_string());
            }
        }
    }
    let first = h.read_file(&hash, 0, 4)?;
    let mut c = Cursor::default();
    if zip::is_zip(&first) {
        let mut fetch = |off: u64, len: u32| h.read_file(&hash, off, len);
        known.entries = zip::directory(&mut fetch, size)?;
        known.raw = hash;
        c.step = "unzip".into();
    } else {
        known.raw = hash;
        known.raw_size = size;
        c.step = "decode".into();
    }
    c.known = save(h, &known)?;
    more(&c)
}

/// Stores the files in a ZIP a few at a time.
fn unzip(h: &mut dyn Host, mut c: Cursor) -> Result<Step> {
    let mut known = load(h, &c.known)?;
    let zipped = known.raw.clone();
    let mut done = 0u64;
    while c.pos < known.entries.len() && (done == 0 || done + known.entries[c.pos].packed <= UNZIP_BYTES) {
        let e = known.entries[c.pos].clone();
        c.pos += 1;
        done += e.packed.max(1);
        let ged = e.name.to_lowercase().ends_with(".ged");
        if base_name(&e.name).starts_with('.') || e.name.starts_with("__MACOSX") || (ged && known.raw_size > 0) {
            continue;
        }
        if e.packed > LARGEST || e.size > LARGEST {
            if ged {
                return Err(too_big());
            }
            c.report.problem(0, format!("{} is too big to bring in, so it was left out", base_name(&e.name)));
            continue;
        }
        let mut fetch = |off: u64, len: u32| h.read_file(&zipped, off, len);
        let data = zip::extract(&mut fetch, &e)?;
        let stored = h.store_file(&data)?;
        if ged {
            known.text = stored;
            known.raw_size = data.len() as u64;
        } else {
            known.media.insert(super::map::media_key(&e.name), stored);
        }
    }
    if c.pos >= known.entries.len() {
        if known.raw_size == 0 {
            return Err(Error::new("There's no family tree file (one ending in .ged) inside this ZIP file."));
        }
        known.raw = std::mem::take(&mut known.text);
        known.entries.clear();
        c.step = "decode".into();
        c.pos = 0;
    }
    c.known = save(h, &known)?;
    more(&c)
}

/// Works out the file's characters, stores it decoded, and finds every
/// record in it.
fn decode(h: &mut dyn Host, mut c: Cursor, input: &Value) -> Result<Step> {
    let mut known = load(h, &c.known)?;
    if known.raw_size > LARGEST {
        return Err(too_big());
    }
    let bytes = read_all(h, &known.raw, known.raw_size)?;
    let decoded = charset::decode(bytes);
    let text = decoded.text.trim_start_matches('\u{FEFF}');
    if !text.trim_start().starts_with("0 HEAD") {
        return Err(not_gedcom());
    }
    let index = lines::index(text);
    let head = lines::parse(&text[index[0].0..index[0].0 + index[0].1], index[0].2).0.into_iter().next().ok_or_else(not_gedcom)?;
    let version = head.child("GEDC").and_then(|g| g.text("VERS")).map(str::to_string);
    if version.as_deref().is_some_and(|v| v.starts_with('7')) {
        return Err(Error::new("This file is in the newer GEDCOM 7 format, which Stemma can't read yet. Most family tree programs can also save as GEDCOM 5.5.1; please try that."));
    }
    let program = head.child("SOUR").map(|s| s.text("NAME").unwrap_or(&s.value).trim().to_string()).filter(|s| !s.is_empty());
    let file = input["name"].as_str().map(str::to_string).or_else(|| head.text("FILE").map(str::to_string)).unwrap_or_default();
    let r = &mut c.report;
    r.charset = decoded.charset.name().to_string();
    r.declared = decoded.declared.clone();
    r.mismatch = decoded.mismatch;
    r.program = program.clone();
    r.version = version;
    known.key = fnv(&format!("{}|{}", program.unwrap_or_default(), base_name(&file)));
    known.text = h.store_file(text.as_bytes())?;
    for (off, len, line, tag, xref) in index {
        match (tag.as_str(), xref) {
            ("HEAD" | "TRLR", _) => {}
            ("SUBM" | "SUBN", _) => r.skip("details of who sent the file"),
            ("_MTCAT", _) => {}
            ("INDI" | "FAM" | "SOUR" | "REPO" | "OBJE" | "NOTE" | "_MTTAG", Some(x)) => {
                if known.records.contains_key(&x) {
                    r.problem(line, format!("@{x}@ is used for two records; only the first was brought in"));
                    continue;
                }
                known.order.push(x.clone());
                known.records.insert(x, Rec { tag, id: String::new(), off: off as u64, len: len as u32, line });
            }
            ("INDI" | "FAM" | "SOUR" | "REPO" | "OBJE" | "NOTE", None) => r.problem(line, format!("a {tag} record without its @ label, which couldn't be brought in")),
            ("", _) => {}
            (other, _) => r.skip(format!("records marked \"{other}\", which Stemma doesn't use")),
        }
    }
    c.step = "collect".into();
    c.pos = 0;
    c.known = save(h, &known)?;
    more(&c)
}

/// Reads the next records for their words, places and families, saving
/// nothing to the tree.
fn collect(h: &mut dyn Host, mut c: Cursor) -> Result<Step> {
    let mut known = load(h, &c.known)?;
    let end = (c.pos + COLLECT).min(known.order.len());
    if c.pos < end {
        let first = known.records[&known.order[c.pos]].clone();
        let last = known.records[&known.order[end - 1]].clone();
        let bytes = h.read_file(&known.text, first.off, (last.off + last.len as u64 - first.off) as u32)?;
        let text = String::from_utf8_lossy(&bytes);
        let (nodes, problems) = lines::parse(&text, first.line);
        for p in problems {
            c.report.problem(p.line, p.text);
        }
        let mut mine = Vec::new();
        for n in nodes {
            let Some(x) = n.xref.clone() else { continue };
            if known.records.get(&x).is_none_or(|r| r.line != n.line) {
                continue;
            }
            match n.tag.as_str() {
                "NOTE" => {
                    known.notes.insert(x, n.value.clone());
                }
                "_MTTAG" => {
                    if let Some(name) = n.text("NAME") {
                        known.labels.insert(x, name.to_string());
                    }
                }
                "FAM" => {
                    lone_parent(&mut known, &n);
                    known.records.get_mut(&x).expect("checked").id = record_id(&known.key, &n);
                    mine.push(n);
                }
                _ => {
                    if n.tag == "SOUR" {
                        if let Some(t) = n.text("TITL").or(n.text("ABBR")) {
                            known.titles.insert(x.clone(), t.to_string());
                        }
                    }
                    known.records.get_mut(&x).expect("checked").id = record_id(&known.key, &n);
                    mine.push(n);
                }
            }
        }
        let words = std::mem::take(&mut known.words);
        let places = std::mem::take(&mut known.places);
        let pedi = std::mem::take(&mut known.pedi);
        let used = std::mem::take(&mut known.used_notes);
        let mut ctx = Ctx::new(h, false, &known, &mut c.report);
        ctx.words = words;
        ctx.places = places;
        ctx.pedi = pedi;
        ctx.used_notes = used;
        for n in &mine {
            match n.tag.as_str() {
                "INDI" => {
                    ctx.person(n)?;
                }
                "FAM" => ctx.family(n)?,
                "SOUR" => {
                    ctx.source(n)?;
                }
                "REPO" => {
                    ctx.agent(n);
                }
                "OBJE" => {
                    ctx.artifact(n, "");
                }
                _ => {}
            }
        }
        let (words, places, pedi, used) = (std::mem::take(&mut ctx.words), std::mem::take(&mut ctx.places), std::mem::take(&mut ctx.pedi), std::mem::take(&mut ctx.used_notes));
        drop(ctx);
        known.words = words;
        known.places = places;
        known.pedi = pedi;
        known.used_notes = used;
    }
    c.pos = end;
    if end < known.order.len() {
        c.known = save(h, &known)?;
        return more(&c);
    }
    let loose = known.notes.keys().filter(|x| !known.used_notes.contains(*x)).count();
    for _ in 0..loose {
        c.report.skip("notes that weren't attached to anyone");
    }
    let words = std::mem::take(&mut known.words);
    let questions = ask(h, &mut known, &words)?;
    c.pos = 0;
    c.step = if questions.is_empty() { "places" } else { "review" }.into();
    c.known = save(h, &known)?;
    if questions.is_empty() {
        return more(&c);
    }
    Ok(Step::Ask(
        stemma_plugin_sdk::serde_json::to_string(&c)?,
        json!({
            "title": "We found some words we haven't seen before",
            "explain": "Your file uses these words for things like jobs and religions. For each one, say whether it's new, or the same as something already in your lists. We've made a guess for each, so if they look right, just press Continue.",
            "lists": questions,
        }),
    ))
}

/// A family with one parent: its facts go on that parent.
fn lone_parent(known: &mut Known, n: &Node) {
    let parents: Vec<&str> = ["HUSB", "WIFE"].iter().filter_map(|t| n.child(t).and_then(Node::pointer)).filter(|x| known.records.get(*x).is_some_and(|r| r.tag == "INDI")).collect();
    let has_facts = n.children.iter().any(|c| !matches!(c.tag.as_str(), "HUSB" | "WIFE" | "CHIL" | "_UID" | "RIN" | "CHAN" | "REFN" | "NOTE" | "SOUR" | "OBJE" | "SUBM" | "RESN"));
    if let ([p], true, Some(x)) = (parents.as_slice(), has_facts, &n.xref) {
        let list = known.lone.entry(p.to_string()).or_default();
        if !list.contains(x) {
            list.push(x.clone());
        }
    }
}

/// The questions about new words, one list at a time; words that can't be
/// list entries are marked to be kept as notes.
fn ask(h: &mut dyn Host, known: &mut Known, words: &BTreeMap<String, (String, usize)>) -> Result<Vec<Value>> {
    let mut lists = Vec::new();
    for list in vocab::LISTS {
        let mine: Vec<&(String, usize)> = words.iter().filter(|(k, _)| k.split('|').next() == Some(list.id)).map(|(_, v)| v).collect();
        if mine.is_empty() {
            continue;
        }
        let shown = h.choices(list.ty).unwrap_or(Value::Null);
        let mut rows = Vec::new();
        for (w, count) in mine {
            let key = super::map::word_key(list.id, w);
            match vocab::find(&shown, w) {
                Hit::Plain(_) => {}
                Hit::Details(_) => {
                    known.unknown.insert(key);
                }
                Hit::Miss => {
                    known.asked.push((list.id.to_string(), w.clone()));
                    let mut row = json!({ "words": w, "count": count });
                    if let Some(l) = vocab::spaced(w) {
                        row["label"] = json!(l);
                    }
                    if let Some(s) = vocab::suggest(&shown, w) {
                        row["suggest"] = json!(s);
                    }
                    rows.push(row);
                }
            }
        }
        if rows.is_empty() {
            continue;
        }
        let mut entry = json!({ "plugin": super::PLUGIN, "type": list.ty, "label": list.label, "words": rows });
        if let Some(u) = list.under {
            entry["under"] = json!(u);
        }
        lists.push(entry);
    }
    Ok(lists)
}

/// The person has answered: words still not in their lists are kept as
/// notes, and the summary records what was added or matched.
fn review(h: &mut dyn Host, mut c: Cursor, input: &Value) -> Result<Step> {
    let mut known = load(h, &c.known)?;
    let mut shown: BTreeMap<&str, Value> = BTreeMap::new();
    for (list, w) in known.asked.clone() {
        let l = vocab::list(&list);
        let s = shown.entry(l.ty).or_insert_with(|| h.choices(l.ty).unwrap_or(Value::Null));
        if !matches!(vocab::find(s, &w), Hit::Plain(_)) {
            known.unknown.insert(super::map::word_key(&list, &w));
        }
    }
    for a in input["answers"]["choices"].as_array().map(Vec::as_slice).unwrap_or_default() {
        let words = a["words"].as_str().unwrap_or_default().to_string();
        let choice = a["choice"].as_str().unwrap_or_default().to_string();
        if a["as"].is_object() {
            c.report.matched.push((words, choice));
        } else {
            c.report.added.push(a["label"].as_str().map(str::to_string).unwrap_or(words));
        }
    }
    c.known = save(h, &known)?;
    c.step = "places".into();
    c.pos = 0;
    more(&c)
}

fn number(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", number(n), if n == 1 { one } else { many })
}

fn listing(items: &[String]) -> String {
    match items.len() {
        0 => String::new(),
        1 => items[0].clone(),
        n => format!("{} and {}", items[..n - 1].join(", "), items[n - 1]),
    }
}

/// What the person reads when the import is done.
pub fn summary(r: &Report) -> Value {
    let mut lines = Vec::new();
    if r.people + r.families + r.sources + r.places + r.media + r.repositories == 0 && r.already > 0 {
        lines.push(format!("Everything in this file was already in your tree from an earlier import ({}), so nothing was changed.", count(r.already, "record", "records")));
        return json!({ "title": "Nothing new to bring in", "lines": lines, "details": r });
    }
    let mut brought = vec![count(r.people, "person", "people"), count(r.families, "family", "families"), count(r.sources, "source", "sources"), count(r.places, "place", "places")];
    if r.media > 0 {
        brought.push(count(r.media, "photo or document", "photos and documents"));
    }
    lines.push(format!("We brought in {}.", listing(&brought)));
    if r.already > 0 {
        lines.push(format!("{} already in your tree from an earlier import, so we left them as they were.", count(r.already, "record was", "records were")));
    }
    match r.no_file {
        0 => {}
        1 => lines.push("1 photo or document is listed in your file without the picture itself (some programs, such as Ancestry, leave pictures out when they save a file). We brought in its title, so you can add the picture later.".to_string()),
        n => lines.push(format!("{} photos and documents are listed in your file without the pictures themselves (some programs, such as Ancestry, leave pictures out when they save a file). We brought in their titles, so you can add the pictures later.", number(n))),
    }
    match r.placeholders {
        0 => {}
        1 => lines.push("1 family in your file had children but didn't say who their parents were, so we added an “Unknown parent” to keep the children together. When you find out who the parent was, use Merge to combine them.".to_string()),
        n => lines.push(format!("{} families in your file had children but didn't say who their parents were, so we added an “Unknown parent” to each, to keep the children together. When you find out who a parent was, use Merge to combine them.", number(n))),
    }
    if r.mismatch {
        lines.push(format!(
            "Your file said it was written in {}, but it was really written in {}. We read it as {}, so accents and special letters should look right.",
            r.declared.as_deref().unwrap_or("one way"),
            r.charset,
            r.charset
        ));
    }
    if !r.added.is_empty() {
        lines.push(format!("We added {} to your lists: {}. You can arrange your lists under headings later.", count(r.added.len(), "new choice", "new choices"), listing(&r.added)));
    }
    if !r.matched.is_empty() {
        let pairs: Vec<String> = r.matched.iter().map(|(w, c)| format!("\u{201c}{w}\u{201d} as {c}")).collect();
        lines.push(format!("We treated these words as the same as choices you already had: {}.", listing(&pairs)));
    }
    if !r.kept.is_empty() {
        let kinds: Vec<String> = r.kept.iter().map(|(k, n)| format!("{k} ({})", number(*n))).collect();
        lines.push(format!("Some things in your file have no place of their own in Stemma, so we kept them as notes on the records they came from: {}.", listing(&kinds)));
    }
    let quoted = |items: Vec<&String>| listing(&items.into_iter().map(|t| format!("\u{201c}{t}\u{201d}")).collect::<Vec<_>>());
    match r.dates_total {
        0 => {}
        1 => lines.push(format!("1 date couldn't be understood, so we kept it as written: {}.", quoted(r.dates.iter().map(|e| &e.text).collect()))),
        n => lines.push(format!("{} dates couldn't be understood, so we kept them as written. For example: {}.", number(n), quoted(r.dates.iter().take(10).map(|e| &e.text).collect()))),
    }
    match r.long_total {
        0 => {}
        1 => lines.push(format!("1 description was too long to go in a list, so we kept it as a note: {}.", quoted(r.long.iter().map(|e| &e.text).collect()))),
        n => lines.push(format!("{} descriptions were too long to go in a list, so we kept them as notes. For example: {}.", number(n), quoted(r.long.iter().take(3).map(|e| &e.text).collect()))),
    }
    let missing: Vec<String> = r.missing.iter().take(10).map(|m| base_name(m)).collect();
    match r.missing_total {
        0 => {}
        1 => lines.push(format!("1 photo or document wasn't uploaded with your file, so we couldn't add it: {}. You can add it later.", listing(&missing))),
        n => lines.push(format!("{} photos and documents weren't uploaded with your file, so we couldn't add them: {}. You can add them later.", number(n), listing(&missing))),
    }
    if r.problems_total > 0 {
        let shown: Vec<String> = r.problems.iter().take(10).map(|p| format!("line {}: {}", number(p.line), p.text)).collect();
        lines.push(format!("{} in your file couldn't be read and {} skipped. {}.", count(r.problems_total, "part", "parts"), if r.problems_total == 1 { "was" } else { "were" }, shown.join("; ")));
    }
    for (what, n) in &r.skipped {
        lines.push(format!("Not brought in: {what} ({}).", number(*n)));
    }
    json!({ "title": "Your family tree has been brought in", "lines": lines, "details": r })
}
