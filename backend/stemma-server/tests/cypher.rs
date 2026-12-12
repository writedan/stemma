/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Checks on the server's Cypher that need no database.
//!
//! * Every `query!("...")` literal parses and resolves in query-builder's
//!   dialect, so none of them can panic at run time.
//! * The write-path guard (phase 2): Cypher that writes (`CREATE`, `MERGE`,
//!   `SET`, `DELETE`) appears only in the modules allowed to write, and each
//!   of those says why in its module documentation.

use regex::Regex;
use std::path::{Path, PathBuf};

const ALLOWED: [&str; 7] = ["write", "install", "scalars", "admin", "blobs", "plugins", "jobs"];

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

fn src_files() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&root, &mut files);
    files
        .into_iter()
        .map(|p| {
            let rel = p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
            (rel, std::fs::read_to_string(&p).unwrap())
        })
        .collect()
}

fn unescape(lit: &str) -> String {
    let continuation = Regex::new(r"\\\n\s*").unwrap();
    continuation.replace_all(lit, "").replace("\\\"", "\"").replace("\\\\", "\\")
}

fn literals(src: &str) -> Vec<String> {
    let re = Regex::new(r#""((?:[^"\\]|\\.|\\\n)*)""#).unwrap();
    re.captures_iter(src).map(|c| unescape(&c[1])).collect()
}

#[test]
fn every_static_query_parses() {
    let re = Regex::new(r#"query!\(\s*"((?:[^"\\]|\\.|\\\n)*)""#).unwrap();
    let mut checked = 0;
    for (file, src) in src_files() {
        for cap in re.captures_iter(&src) {
            let cy = unescape(&cap[1]);
            if let Err(e) = query_builder::Query::parse(&cy) {
                panic!("{file}: {cy}\n{e}");
            }
            checked += 1;
        }
    }
    assert!(checked > 40, "only found {checked} queries");
}

fn allowed(file: &str) -> bool {
    let first = file.split('/').next().unwrap_or_default().trim_end_matches(".rs");
    ALLOWED.contains(&first) || file.starts_with("write/blobs")
}

#[test]
fn only_the_write_path_writes() {
    let writes = Regex::new(r"(?:^|[\s)])(CREATE|MERGE|SET|DELETE)\s+[(`a-zA-Z_]").unwrap();
    let cypherish = Regex::new(r"\b(MATCH|UNWIND|CREATE|MERGE)\b").unwrap();
    let mut offenders = Vec::new();
    for (file, src) in src_files() {
        if allowed(&file) {
            continue;
        }
        for lit in literals(&src) {
            if cypherish.is_match(&lit) && writes.is_match(&lit) {
                offenders.push(format!("{file}: {lit}"));
            }
        }
    }
    assert!(offenders.is_empty(), "Cypher that writes outside the write path:\n{}", offenders.join("\n"));
}

#[test]
fn the_guard_catches_a_write() {
    let writes = Regex::new(r"(?:^|[\s)])(CREATE|MERGE|SET|DELETE)\s+[(`a-zA-Z_]").unwrap();
    assert!(writes.is_match("MATCH (n) SET n.x = 1"));
    assert!(writes.is_match("MATCH (n) DETACH DELETE n"));
    assert!(!writes.is_match("MATCH (n) RETURN n.created"));
}

#[test]
fn every_writing_module_says_why() {
    for (file, src) in src_files() {
        let top = file.split('/').next().unwrap_or_default();
        if !ALLOWED.contains(&top.trim_end_matches(".rs")) || !(file.ends_with("mod.rs") || !file.contains('/')) {
            continue;
        }
        let docs: String = src.lines().filter(|l| l.starts_with("//!")).collect::<Vec<_>>().join(" ");
        assert!(
            docs.contains("directly"),
            "{file} may write Cypher directly, so its module documentation must say why"
        );
    }
}