/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! GEDCOM lines (`level [@xref@] TAG [value]`) into a tree.
//!
//! `CONC` and `CONT` lines are joined onto the line they continue. A line
//! that can't be read is reported with its number and skipped; the lines
//! after it carry on, so one broken line never stops an import.

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Node {
    pub tag: String,
    pub xref: Option<String>,
    pub value: String,
    pub line: usize,
    pub children: Vec<Node>,
}

impl Node {
    pub fn child(&self, tag: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.tag == tag)
    }

    pub fn children_of<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a Node> {
        self.children.iter().filter(move |c| c.tag == tag)
    }

    pub fn text(&self, tag: &str) -> Option<&str> {
        self.child(tag).map(|c| c.value.trim()).filter(|v| !v.is_empty())
    }

    /// The xref this node's value points at (`@I1@` → `I1`).
    pub fn pointer(&self) -> Option<&str> {
        pointer(&self.value)
    }
}

pub fn pointer(v: &str) -> Option<&str> {
    let v = v.trim();
    (v.len() > 2 && v.starts_with('@') && v.ends_with('@') && !v[1..v.len() - 1].contains('@')).then(|| &v[1..v.len() - 1])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub line: usize,
    pub text: String,
}

struct Line {
    level: usize,
    xref: Option<String>,
    tag: String,
    value: String,
}

fn read_line(raw: &str) -> Option<Line> {
    let s = raw.trim_start();
    let (level, rest) = s.split_once(' ').unwrap_or((s, ""));
    let level: usize = level.parse().ok().filter(|l| *l < 100)?;
    let rest = rest.trim_start();
    let (xref, rest) = match rest.strip_prefix('@') {
        Some(r) => {
            let end = r.find('@')?;
            (Some(r[..end].to_string()), r[end + 1..].trim_start())
        }
        None => (None, rest),
    };
    let (tag, value) = match rest.split_once(' ') {
        Some((t, v)) => (t, v),
        None => (rest, ""),
    };
    if tag.is_empty() || !tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    Some(Line { level, xref, tag: tag.to_ascii_uppercase(), value: value.to_string() })
}

/// Parses `text`, whose first line is line `first_line` of the file.
pub fn parse(text: &str, first_line: usize) -> (Vec<Node>, Vec<Problem>) {
    let mut roots: Vec<Node> = Vec::new();
    let mut stack: Vec<Node> = Vec::new();
    let mut problems = Vec::new();
    fn close_to(stack: &mut Vec<Node>, roots: &mut Vec<Node>, level: usize) {
        while stack.len() > level {
            let done = stack.pop().expect("checked");
            match stack.last_mut() {
                Some(parent) => parent.children.push(done),
                None => roots.push(done),
            }
        }
    }
    for (i, raw) in text.split('\n').enumerate() {
        let raw = raw.trim_end_matches('\r');
        if raw.trim().is_empty() {
            continue;
        }
        let no = first_line + i;
        let Some(line) = read_line(raw) else {
            problems.push(Problem { line: no, text: raw.chars().take(200).collect() });
            continue;
        };
        if line.tag == "CONC" || line.tag == "CONT" {
            let depth = stack.len();
            match stack.last_mut() {
                Some(target) if line.level == depth => {
                    if line.tag == "CONT" {
                        target.value.push('\n');
                    }
                    target.value.push_str(&line.value);
                }
                _ => problems.push(Problem { line: no, text: raw.chars().take(200).collect() }),
            }
            continue;
        }
        let level = line.level.min(stack.len());
        close_to(&mut stack, &mut roots, level);
        stack.push(Node { tag: line.tag, xref: line.xref, value: line.value, line: no, children: Vec::new() });
    }
    close_to(&mut stack, &mut roots, 0);
    (roots, problems)
}

/// Where each top-level record starts and ends in `text`, by byte, with
/// its line number, tag and xref.
pub fn index(text: &str) -> Vec<(usize, usize, usize, String, Option<String>)> {
    let mut out: Vec<(usize, usize, usize, String, Option<String>)> = Vec::new();
    let mut offset = 0;
    for (i, raw) in text.split('\n').enumerate() {
        let len = raw.len() + 1;
        let t = raw.trim_start();
        if t.starts_with("0 ") || t == "0" {
            if let Some(last) = out.last_mut() {
                last.1 = offset - last.0;
            }
            let line = read_line(t.trim_end_matches('\r'));
            let (tag, xref) = line.map(|l| (l.tag, l.xref)).unwrap_or_default();
            out.push((offset, 0, i + 1, tag, xref));
        }
        offset += len;
    }
    if let Some(last) = out.last_mut() {
        last.1 = text.len().saturating_sub(last.0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_make_a_tree_with_long_text_joined() {
        let text = "0 HEAD\n1 CHAR UTF-8\n0 @I1@ INDI\n1 NAME John /Smith/\n1 NOTE First part\n2 CONC  and more\n2 CONT second line\n1 BIRT\n2 DATE 1 JAN 1900\n0 TRLR\n";
        let (roots, problems) = parse(text, 1);
        assert!(problems.is_empty());
        assert_eq!(roots.len(), 3);
        let indi = &roots[1];
        assert_eq!(indi.xref.as_deref(), Some("I1"));
        assert_eq!(indi.text("NOTE"), Some("First part and more\nsecond line"));
        assert_eq!(indi.child("BIRT").unwrap().text("DATE"), Some("1 JAN 1900"));
        assert_eq!(indi.child("BIRT").unwrap().line, 8);
    }

    #[test]
    fn a_broken_line_is_reported_and_the_rest_carries_on() {
        let (roots, problems) = parse("0 @I1@ INDI\nthis is nonsense\n1 SEX M\n", 10);
        assert_eq!(problems, vec![Problem { line: 11, text: "this is nonsense".into() }]);
        assert_eq!(roots[0].text("SEX"), Some("M"));
    }

    #[test]
    fn pointers_and_index() {
        assert_eq!(pointer("@F12@"), Some("F12"));
        assert_eq!(pointer("text"), None);
        let text = "0 HEAD\n0 @I1@ INDI\n1 SEX M\n0 @F1@ FAM\n0 TRLR";
        let idx = index(text);
        assert_eq!(idx.len(), 4);
        assert_eq!(&text[idx[1].0..idx[1].0 + idx[1].1], "0 @I1@ INDI\n1 SEX M\n");
        assert_eq!((idx[2].2, idx[2].3.as_str(), idx[2].4.as_deref()), (4, "FAM", Some("F1")));
    }
}
