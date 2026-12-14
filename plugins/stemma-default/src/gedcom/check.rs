/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Checks a payload against stemma-default's schema, as the server would,
//! so the tests catch a missing field or a choice that needs details
//! without a database. A type with a default choice may be left out. A word that isn't one of the schema's own choices
//! is taken to be one of the user's.

use stemma_plugin_sdk::Value;
use stemma_scheme::{EntityDecl, QualifiedName, Schema, TypeDecl, VariantPayload};

pub fn schema() -> Schema {
    stemma_scheme::parse(include_str!("../../schema.scheme")).expect("stemma-default's schema reads")
}

fn types(schema: &Schema) -> Vec<&TypeDecl> {
    fn walk<'a>(t: &'a TypeDecl, out: &mut Vec<&'a TypeDecl>) {
        out.push(t);
        for v in &t.variants {
            if let VariantPayload::Group { group } = &v.payload {
                walk(group, out);
            }
        }
    }
    let mut out = Vec::new();
    for t in &schema.types {
        walk(t, &mut out);
    }
    out
}

fn variant<'a>(t: &'a TypeDecl, name: &str) -> Option<&'a VariantPayload> {
    for v in &t.variants {
        if v.name == name {
            return Some(&v.payload);
        }
        if let VariantPayload::Group { group } = &v.payload {
            if let Some(p) = variant(group, name) {
                return Some(p);
            }
        }
    }
    None
}

fn target(schema: &Schema, t: &QualifiedName, is_ref: bool, v: &Value, at: &str, out: &mut Vec<String>) {
    if t.is_host() {
        if v.is_null() || v.is_object() || v.is_array() {
            out.push(format!("{at}: should be a plain value, is {v}"));
        }
        return;
    }
    if is_ref {
        if v.get("identifier").is_none() && v.get("_id").is_none() {
            out.push(format!("{at}: a reference needs an identifier or _id, is {v}"));
        }
        return;
    }
    if let Some(e) = schema.entities.iter().find(|e| e.name == t.name) {
        entity(schema, e, v, at, out);
        return;
    }
    let Some(ty) = types(schema).into_iter().find(|ty| ty.name == t.name) else { return };
    match v {
        Value::String(name) => {
            if let Some(VariantPayload::Struct { fields } | VariantPayload::Tuple { fields }) = variant(ty, name) {
                if fields.iter().any(|f| !f.optional) {
                    out.push(format!("{at}: the choice {name} needs details"));
                }
            }
        }
        Value::Object(o) => {
            let name = o.get("variant").and_then(Value::as_str).unwrap_or_default();
            match variant(ty, name) {
                Some(VariantPayload::Struct { fields } | VariantPayload::Tuple { fields }) => {
                    for f in fields {
                        match o.get("payload").and_then(|p| p.get(&f.name)) {
                            Some(x) => target(schema, &f.target, f.is_ref, x, &format!("{at}.{name}.{}", f.name), out),
                            None if f.optional => {}
                            None => out.push(format!("{at}: '{}' is required for {name}", f.name)),
                        }
                    }
                }
                _ => out.push(format!("{at}: {name} takes no details")),
            }
        }
        other => out.push(format!("{at}: a choice should be a name, is {other}")),
    }
}

fn entity(schema: &Schema, e: &EntityDecl, v: &Value, at: &str, out: &mut Vec<String>) {
    let Some(o) = v.as_object() else {
        out.push(format!("{at}: a {} should be an object, is {v}", e.name));
        return;
    };
    for k in o.keys() {
        if !e.fields.iter().any(|f| &f.name == k) {
            out.push(format!("{at}: a {} has no field '{k}'", e.name));
        }
    }
    for f in e.fields.iter().filter(|f| f.derive.is_none()) {
        let here = format!("{at}.{}", f.name);
        match o.get(&f.name) {
            None | Some(Value::Null) => {
                let defaulted = types(schema).iter().any(|t| t.name == f.target.name && t.variants.iter().any(|v| v.default));
                if !(f.optional || f.auto || f.generate.is_some() || defaulted) {
                    out.push(format!("{here}: '{}' is required", f.name));
                }
            }
            Some(x) if f.many => match x.as_array() {
                Some(items) => {
                    for (i, item) in items.iter().enumerate() {
                        target(schema, &f.target, f.is_ref, item, &format!("{here}[{i}]"), out);
                    }
                }
                None => out.push(format!("{here}: should be a list")),
            },
            Some(x) => target(schema, &f.target, f.is_ref, x, &here, out),
        }
    }
}

/// Every problem with a payload for `entity`.
pub fn payload(schema: &Schema, name: &str, v: &Value) -> Vec<String> {
    let mut out = Vec::new();
    match schema.entities.iter().find(|e| e.name == name) {
        Some(e) => entity(schema, e, v, name, &mut out),
        None => out.push(format!("there is no entity {name}")),
    }
    out
}
