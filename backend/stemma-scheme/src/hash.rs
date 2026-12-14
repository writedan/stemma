/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Telling a real schema change from a reworded one (D41, D45).
//!
//! Changing what a schema *means* (a field, a type, a variant) publishes a
//! new local scheme that existing records stay pinned away from. Changing
//! only how it is *described* (a display label, a description) doesn't: it
//! is applied in place, so records aren't stranded on an old scheme for the
//! sake of a typo fix.

use crate::ir::Schema;
use serde_json::Value;
use sha2::{Digest, Sha256};

const METADATA_KEYS: [&str; 3] = ["display", "description", "spellings"];

fn structural_value(schema: &Schema) -> Value {
    fn strip(v: &mut Value) {
        match v {
            Value::Object(m) => {
                for k in METADATA_KEYS {
                    m.remove(k);
                }
                m.values_mut().for_each(strip);
            }
            Value::Array(a) => a.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(schema).expect("the IR always serializes");
    if let Value::Object(m) = &mut v {
        m.remove("extends");
    }
    strip(&mut v);
    v
}

/// A SHA-256 (hex) of the IR with every `display`, `description` and
/// `spellings` removed, and without `extends`: adding choices to a type is
/// never a structural change (D54).
pub fn structural_hash(schema: &Schema) -> String {
    let text = serde_json::to_string(&structural_value(schema)).expect("the IR always serializes");
    let digest = Sha256::digest(text.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// One changed label or description, by its path in the IR's JSON form
/// (`entities.3.fields.1.display`, say).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetadataChange {
    pub path: String,
    pub old: Option<String>,
    pub new: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaDiff {
    Unchanged,
    /// Only descriptions or display labels changed.
    MetadataOnly(Vec<MetadataChange>),
    /// The meaning changed; this needs a new local scheme.
    Structural,
}

pub fn diff(old: &Schema, new: &Schema) -> SchemaDiff {
    if structural_hash(old) != structural_hash(new) {
        return SchemaDiff::Structural;
    }
    let mut changes = Vec::new();
    fn walk(path: &str, a: &Value, b: &Value, out: &mut Vec<MetadataChange>) {
        match (a, b) {
            (Value::Object(x), Value::Object(y)) => {
                for (k, av) in x {
                    let bv = y.get(k).unwrap_or(&Value::Null);
                    let p = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
                    if METADATA_KEYS.contains(&k.as_str()) || (path.is_empty() && k == "extends") {
                        if av != bv {
                            out.push(MetadataChange {
                                path: p,
                                old: av.as_str().map(str::to_string),
                                new: bv.as_str().map(str::to_string),
                            });
                        }
                    } else {
                        walk(&p, av, bv, out);
                    }
                }
            }
            (Value::Array(x), Value::Array(y)) => {
                for (i, (av, bv)) in x.iter().zip(y).enumerate() {
                    walk(&format!("{path}.{i}"), av, bv, out);
                }
            }
            _ => {}
        }
    }
    let mut a = serde_json::to_value(old).expect("the IR always serializes");
    let mut b = serde_json::to_value(new).expect("the IR always serializes");
    for v in [&mut a, &mut b] {
        if let Value::Object(m) = v {
            m.entry("extends").or_insert(Value::Array(Vec::new()));
        }
    }
    walk("", &a, &b, &mut changes);
    if changes.is_empty() {
        SchemaDiff::Unchanged
    } else {
        SchemaDiff::MetadataOnly(changes)
    }
}