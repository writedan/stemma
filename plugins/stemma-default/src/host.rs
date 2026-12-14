/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The host functions this plugin uses, behind a trait so the rules can be
//! tested natively against a stand-in host, without WASM or a database.

use stemma_plugin_sdk::{host, CallContext, Result, Value};

pub trait Host {
    fn context(&mut self) -> CallContext;
    fn query(&mut self, record: &str, selection: &Value) -> Result<Value>;
    fn lookup(&mut self, entity: &str, identifier: &str, selection: &Value) -> Result<Value>;
    fn search(&mut self, entity: &str, request: &Value) -> Result<Value>;
    fn lock(&mut self, record: &str) -> Result<i64>;
    fn create(&mut self, entity: &str, payload: &Value) -> Result<String>;
    fn patch(&mut self, record: &str, field: &str, patch: &Value) -> Result<()>;
    fn delete(&mut self, record: &str) -> Result<()>;
    fn relink(&mut self, from: &str, to: &str) -> Result<()>;
    fn move_to(&mut self, child: &str, new_owner: &str, field: &str) -> Result<()>;
    fn choices(&mut self, type_name: &str) -> Result<Value>;
    fn read_file(&mut self, hash: &str, offset: u64, length: u32) -> Result<Vec<u8>>;
    fn store_file(&mut self, data: &[u8]) -> Result<String>;
    fn begin_file(&mut self) -> Result<u32>;
    fn write_file(&mut self, handle: u32, data: &[u8]) -> Result<()>;
    fn finish_file(&mut self, handle: u32) -> Result<String>;
}

/// The real host, through the WASM imports. Writes always lock and change
/// the latest revision (`expect-rev = none`).
pub struct Wasm;

static OPEN: std::sync::Mutex<Vec<(u32, host::NewFile)>> = std::sync::Mutex::new(Vec::new());

impl Host for Wasm {
    fn context(&mut self) -> CallContext {
        host::context()
    }

    fn query(&mut self, record: &str, selection: &Value) -> Result<Value> {
        host::query(record, selection)
    }

    fn lookup(&mut self, entity: &str, identifier: &str, selection: &Value) -> Result<Value> {
        host::lookup(entity, identifier, selection)
    }

    fn search(&mut self, entity: &str, request: &Value) -> Result<Value> {
        host::search(entity, request)
    }

    fn lock(&mut self, record: &str) -> Result<i64> {
        host::lock(record)
    }

    fn create(&mut self, entity: &str, payload: &Value) -> Result<String> {
        host::create(entity, payload)
    }

    fn patch(&mut self, record: &str, field: &str, patch: &Value) -> Result<()> {
        host::patch(record, field, None, patch)
    }

    fn delete(&mut self, record: &str) -> Result<()> {
        host::delete(record, None)
    }

    fn relink(&mut self, from: &str, to: &str) -> Result<()> {
        host::relink(from, to)
    }

    fn move_to(&mut self, child: &str, new_owner: &str, field: &str) -> Result<()> {
        host::move_to(child, new_owner, field)
    }

    fn choices(&mut self, type_name: &str) -> Result<Value> {
        host::choices(type_name)
    }

    fn read_file(&mut self, hash: &str, offset: u64, length: u32) -> Result<Vec<u8>> {
        host::read_file(hash, offset, length)
    }

    fn store_file(&mut self, data: &[u8]) -> Result<String> {
        host::store_file(data)
    }

    fn begin_file(&mut self) -> Result<u32> {
        let f = host::NewFile::begin()?;
        let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        let handle = open.iter().map(|(h, _)| *h + 1).max().unwrap_or(1);
        open.push((handle, f));
        Ok(handle)
    }

    fn write_file(&mut self, handle: u32, data: &[u8]) -> Result<()> {
        let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        let f = open.iter_mut().find(|(h, _)| *h == handle).ok_or_else(|| stemma_plugin_sdk::Error::new("that file isn't open"))?;
        f.1.write(data)
    }

    fn finish_file(&mut self, handle: u32) -> Result<String> {
        let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        let i = open.iter().position(|(h, _)| *h == handle).ok_or_else(|| stemma_plugin_sdk::Error::new("that file isn't open"))?;
        open.remove(i).1.finish()
    }
}

/// The whole of a stored file, read in pieces.
pub fn read_all(h: &mut dyn Host, hash: &str, size: u64) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(if size == u64::MAX { 0 } else { size.min(32 * 1024 * 1024) as usize });
    let piece: u32 = 8 * 1024 * 1024;
    while (out.len() as u64) < size {
        let got = h.read_file(hash, out.len() as u64, piece)?;
        if got.is_empty() {
            break;
        }
        out.extend_from_slice(&got);
    }
    Ok(out)
}

/// The `_id` of a rendered record, if it has one.
pub fn id_of(v: &Value) -> Option<&str> {
    v.get("_id").and_then(Value::as_str)
}

/// The items of a rendered list field (an absent field is empty).
pub fn items(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

#[cfg(test)]
pub mod fake {
    use super::Host;
    use stemma_plugin_sdk::{json, CallContext, Error, Result, Value};

    /// A stand-in host: reads are answered by `reads`, and every call is
    /// recorded in `calls` as one line of text.
    #[derive(Default)]
    pub struct Fake {
        pub calls: Vec<String>,
        pub reads: Vec<(String, Value)>,
        pub lookups: Vec<(String, Value)>,
        pub searches: Vec<(String, Value)>,
        pub refuse: Vec<String>,
        pub next_id: usize,
        pub files: Vec<(String, Vec<u8>)>,
        pub lists: Vec<(String, Value)>,
        pub open: Vec<(u32, Vec<u8>)>,
    }

    impl Fake {
        pub fn read(mut self, id: &str, v: Value) -> Self {
            self.reads.push((id.to_string(), v));
            self
        }

        fn step(&mut self, line: String) -> Result<()> {
            let refused = self.refuse.iter().any(|r| line.starts_with(r.as_str()));
            self.calls.push(line);
            if refused { Err(Error::new("refused")) } else { Ok(()) }
        }

        pub fn writes(&self) -> Vec<&str> {
            self.calls.iter().map(String::as_str).filter(|c| !c.starts_with("query") && !c.starts_with("lookup") && !c.starts_with("search")).collect()
        }
    }

    impl Host for Fake {
        fn context(&mut self) -> CallContext {
            CallContext { now_ms: 1000, server_url: "http://localhost:3000".into(), seed: 7 }
        }

        fn query(&mut self, record: &str, _selection: &Value) -> Result<Value> {
            self.calls.push(format!("query {record}"));
            self.reads.iter().find(|(id, _)| id == record).map(|(_, v)| v.clone()).ok_or_else(|| Error::new(format!("There is no record {record}.")))
        }

        fn lookup(&mut self, entity: &str, identifier: &str, _selection: &Value) -> Result<Value> {
            self.calls.push(format!("lookup {entity} {identifier}"));
            self.lookups.iter().find(|(i, _)| i == identifier).map(|(_, v)| v.clone()).ok_or_else(|| Error::new("not found"))
        }

        fn search(&mut self, entity: &str, request: &Value) -> Result<Value> {
            let line = format!("search {entity} {request}");
            self.calls.push(line.clone());
            Ok(self.searches.iter().find(|(r, _)| line.contains(r.as_str())).map(|(_, v)| v.clone()).unwrap_or_else(|| json!({ "items": [] })))
        }

        fn lock(&mut self, record: &str) -> Result<i64> {
            self.step(format!("lock {record}"))?;
            Ok(1)
        }

        fn create(&mut self, entity: &str, payload: &Value) -> Result<String> {
            self.step(format!("create {entity} {payload}"))?;
            self.next_id += 1;
            let id = format!("new-{}", self.next_id);
            let named = payload["subject"]["identifiers"].as_array().or(payload["identifiers"].as_array()).cloned().unwrap_or_default();
            for i in named {
                if let Some(v) = i["value"].as_str() {
                    let mut found = payload.clone();
                    found["_id"] = json!(id);
                    self.lookups.push((v.to_string(), found));
                }
            }
            Ok(id)
        }

        fn patch(&mut self, record: &str, field: &str, patch: &Value) -> Result<()> {
            self.step(format!("patch {record} {field} {patch}"))
        }

        fn delete(&mut self, record: &str) -> Result<()> {
            self.step(format!("delete {record}"))
        }

        fn relink(&mut self, from: &str, to: &str) -> Result<()> {
            self.step(format!("relink {from} {to}"))
        }

        fn move_to(&mut self, child: &str, new_owner: &str, field: &str) -> Result<()> {
            self.step(format!("move {child} {new_owner} {field}"))
        }

        fn choices(&mut self, type_name: &str) -> Result<Value> {
            Ok(self.lists.iter().find(|(t, _)| t == type_name).map(|(_, v)| v.clone()).unwrap_or_else(|| json!({ "choices": [] })))
        }

        fn read_file(&mut self, hash: &str, offset: u64, length: u32) -> Result<Vec<u8>> {
            let data = &self.files.iter().find(|(h, _)| h == hash).ok_or_else(|| Error::new("no such file"))?.1;
            let start = (offset as usize).min(data.len());
            let end = (start + length as usize).min(data.len());
            Ok(data[start..end].to_vec())
        }

        fn store_file(&mut self, data: &[u8]) -> Result<String> {
            let hash = format!("file{}", self.files.len());
            self.files.push((hash.clone(), data.to_vec()));
            Ok(hash)
        }

        fn begin_file(&mut self) -> Result<u32> {
            let h = self.open.len() as u32 + 1;
            self.open.push((h, Vec::new()));
            Ok(h)
        }

        fn write_file(&mut self, handle: u32, data: &[u8]) -> Result<()> {
            self.open.iter_mut().find(|(h, _)| *h == handle).ok_or_else(|| Error::new("not open"))?.1.extend_from_slice(data);
            Ok(())
        }

        fn finish_file(&mut self, handle: u32) -> Result<String> {
            let data = std::mem::take(&mut self.open.iter_mut().find(|(h, _)| *h == handle).ok_or_else(|| Error::new("not open"))?.1);
            self.store_file(&data)
        }
    }
}
