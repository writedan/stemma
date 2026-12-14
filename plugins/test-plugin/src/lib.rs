/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The plugin the phase 4 tests run against (`stemma-server/tests/plugins.rs`).
//! It exercises every export and every host import, and misbehaves on
//! request, so the tests can check the host stops it.
//!
//! Build it with `cargo build --release --target wasm32-wasip2`; the tests
//! do this themselves.

use stemma_plugin_sdk::{host, json, CallContext, Error, Event, InputHint, Op, ParseError, Plugin, Result, Value};

pub struct TestPlugin;

fn grid(input: &str) -> std::result::Result<String, ParseError> {
    let t: String = input.trim().trim_start_matches("grid").trim_start_matches("Grid").chars().filter(|c| !c.is_whitespace()).collect();
    let t = t.to_ascii_uppercase();
    let ok = t.len() == 4 && t[..2].chars().all(|c| c.is_ascii_alphabetic()) && t[2..].chars().all(|c| c.is_ascii_digit());
    if ok {
        Ok(t)
    } else {
        Err(ParseError { message: "Type two letters and two digits, like AB12.".into(), span: Some((0, input.len() as u32)) })
    }
}

fn arg<'a>(args: &'a Value, name: &str) -> &'a str {
    args[name].as_str().unwrap_or_default()
}

fn probe(what: &str, record: &str) -> Result<Value> {
    match what {
        "lock" => host::lock(record).map(|r| json!(r)),
        "spin" => {
            let mut n: u64 = 0;
            loop {
                n = n.wrapping_mul(6364136223846793005).wrapping_add(1);
                if n == 42 {
                    return Ok(json!(n));
                }
            }
        }
        "clock" => {
            let ctx: CallContext = host::context();
            let wasi = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(-1);
            Ok(json!({ "nowMs": ctx.now_ms, "wasi": wasi }))
        }
        "read" => host::query(record, &json!([{ "field": "names", "select": [{ "field": "nameForms", "select": ["fullText"] }] }])),
        "unroll" => host::query(record, &json!([{ "field": "events", "select": ["place"], "edge": [] }])),
        "history" => host::history(record),
        "referrers" => host::referrers(record),
        "search" => host::search("Memo", &json!({ "filter": { "key": "grid", "eq": record } })),
        "lookup" => host::lookup("Memo", record, &json!(["text"])),
        "call" => host::call("github.com/writedan/stemma-test-plugin-2::echo", &json!({ "memo": record })),
        other => Err(Error::new(format!("unknown probe '{other}'"))),
    }
}

fn act(what: &str, record: &str) -> Result<Value> {
    match what {
        "nest-foreign" => host::create("Memo", &json!({ "text": "nested", "names": [ { "conclusion": {}, "nameForms": [ { "fullText": "Ann" } ] } ] })).map(|id| json!(id)),
        "spin-after-write" => {
            host::create("Memo", &json!({ "text": "never kept" }))?;
            probe("spin", record)
        }
        "wait-lock" => {
            let rev = host::lock(record)?;
            host::patch(record, "text", None, &json!({ "set": "waited" }))?;
            Ok(json!(rev))
        }
        "relink" => {
            let (from, to) = record.split_once(' ').ok_or_else(|| Error::new("give two records"))?;
            host::relink(from, to).map(|_| json!(null))
        }
        "move" => {
            let mut parts = record.split(' ');
            let (child, owner) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
            host::move_to(child, owner, "tags").map(|_| json!(null))
        }
        "delete" => host::delete(record, None).map(|_| json!(null)),
        "call" => host::call("github.com/writedan/stemma-test-plugin-2::echo", &json!({ "memo": record })),
        "log" => {
            host::log(host::Level::Info, "the test plugin says hello");
            Ok(json!(null))
        }
        other => Err(Error::new(format!("unknown act '{other}'"))),
    }
}

impl Plugin for TestPlugin {
    fn generate(generator: &str, ctx: &CallContext, _args: Value) -> Result<Value> {
        match generator {
            "serial" => Ok(json!(format!("memo-{:016x}", ctx.seed))),
            other => Err(Error::new(format!("no generator '{other}'"))),
        }
    }

    fn format(scalar: &str, value: &Value, _locale: &str) -> Result<String> {
        let v = value.as_str().unwrap_or_default();
        if v == "QU00" {
            host::query("00000000-0000-0000-0000-000000000000", &json!([]))?;
        }
        match scalar {
            "Grid" if v.len() == 4 => Ok(format!("Grid {} {}", &v[..2], &v[2..])),
            _ => Err(Error::new("not a grid reference")),
        }
    }

    fn parse(scalar: &str, input: &str, _locale: &str) -> std::result::Result<Value, ParseError> {
        match scalar {
            "Grid" => grid(input).map(|g| json!(g)),
            _ => Err(ParseError { message: format!("no scalar '{scalar}'"), span: None }),
        }
    }

    fn input_hint(_scalar: &str, _locale: &str) -> InputHint {
        InputHint { text: "Type two letters and two digits, like AB12.".into(), examples: vec!["AB12".into(), "XY99".into()] }
    }

    fn index_keys(_scalar: &str, value: &Value, _lang: Option<&str>) -> Result<Vec<String>> {
        Ok(vec![value.as_str().unwrap_or_default().to_ascii_lowercase()])
    }

    fn summarize(_entity: &str, obj: &Value, _locale: &str) -> Result<String> {
        match (obj["text"].as_str(), obj["grid"].as_str()) {
            (Some(t), _) if !t.is_empty() => Ok(t.to_string()),
            (_, Some(g)) => Ok(format!("Memo at {g}")),
            _ => Err(Error::new("nothing to show")),
        }
    }

    fn migrate(entity: &str, _from: &str, mut tree: Value) -> Result<Value> {
        if entity != "Memo" {
            return Ok(tree);
        }
        let text = tree["text"].as_str().unwrap_or_default().to_string();
        if text == "fail" {
            return Err(Error::new("this memo can't be updated"));
        }
        if let Some(stolen) = text.strip_prefix("steal ") {
            tree["names"] = json!([{ "_id": stolen, "conclusion": {}, "nameForms": [] }]);
        }
        tree["title"] = json!(if text.is_empty() { "untitled".to_string() } else { text });
        Ok(tree)
    }

    fn call(function: &str, args: Value) -> Result<Value> {
        match function {
            "echo" => host::query(arg(&args, "memo"), &json!(["text", "grid", "count", "tags"])),
            "touch" => {
                let memo = arg(&args, "memo");
                let now = host::query(memo, &json!(["count"]))?;
                let n = now["count"].as_i64().unwrap_or(0) + 1;
                host::patch(memo, "count", None, &json!({ "set": n }))?;
                Ok(json!(memo))
            }
            "probe" => probe(arg(&args, "what"), arg(&args, "record")),
            "act" => act(arg(&args, "what"), arg(&args, "record")),
            other => Err(Error::new(format!("no function '{other}'"))),
        }
    }

    fn import_chunk(_function: &str, _job: &str, cursor: Option<String>, input: &Value) -> Result<Option<String>> {
        let items: Vec<Value> = serde_json_items(input)?;
        let start: usize = cursor.as_deref().and_then(|c| c.parse().ok()).unwrap_or(0);
        let end = (start + 500).min(items.len());
        for item in &items[start..end] {
            if let Some(needed) = item["failUnless"].as_str() {
                if host::lookup("Memo", needed, &json!([])).is_err() {
                    return Err(Error::new(format!("the memo {needed} has to exist first")));
                }
            }
            let key = item["key"].as_str().unwrap_or_default();
            if host::lookup("Memo", key, &json!([])).is_ok() {
                continue;
            }
            host::create("Memo", &json!({ "key": key, "text": item["text"] }))?;
        }
        Ok((end < items.len()).then(|| end.to_string()))
    }

    fn before(evt: &Event) -> Result<Option<Value>> {
        let Some(new) = &evt.new else { return Ok(None) };
        match new["text"].as_str() {
            Some("shout") => {
                let mut v = new.clone();
                v["text"] = json!("SHOUT");
                Ok(Some(v))
            }
            Some("smuggle") => {
                let mut v = new.clone();
                v["names"] = json!([{ "conclusion": {}, "nameForms": [ { "fullText": "Smuggled" } ] }]);
                Ok(Some(v))
            }
            Some("create in before") => host::create("Memo", &json!({ "text": "sneaky" })).map(|_| None),
            Some("refuse") => Err(Error::new("memos may not say that")),
            _ => Ok(None),
        }
    }

    fn after(evt: &Event) -> Result<()> {
        match (evt.op, evt.field.as_deref()) {
            (Op::Patch, Some("count")) => host::patch(&evt.target, "text", None, &json!({ "set": "touched" })),
            (Op::Create, _) => host::create("Memo", &json!({ "text": format!("saw {}", evt.plugin) })).map(|_| ()),
            _ => Ok(()),
        }
    }
}

fn serde_json_items(input: &Value) -> Result<Vec<Value>> {
    let text = input["text"].as_str().ok_or_else(|| Error::new("the import has no text"))?;
    Ok(stemma_plugin_sdk::serde_json::from_str(text)?)
}

stemma_plugin_sdk::plugin!(TestPlugin);
