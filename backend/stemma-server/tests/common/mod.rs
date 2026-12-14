/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The test plugin (`plugins/test-plugin`), built and packed for the phase 4
//! tests, and stemma-default, with or without its WASM.
//!
//! Its WASM is built with `cargo build --release --target wasm32-wasip2`
//! the first time a test needs it (`rustup target add wasm32-wasip2` once).
//! `STEMMA_TEST_PLUGIN_WASM` may name a WASM file to use instead.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const TP: &str = "github.com/writedan/stemma-test-plugin";
pub const TQ: &str = "github.com/writedan/stemma-test-plugin-2";

pub fn plugin_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/test-plugin")
}

pub fn wasm() -> Vec<u8> {
    static WASM: OnceLock<Vec<u8>> = OnceLock::new();
    WASM.get_or_init(|| {
        if let Ok(p) = std::env::var("STEMMA_TEST_PLUGIN_WASM") {
            return std::fs::read(&p).unwrap_or_else(|e| panic!("STEMMA_TEST_PLUGIN_WASM ({p}): {e}"));
        }
        let dir = plugin_dir();
        let status = std::process::Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
            .args(["build", "--release", "--target", "wasm32-wasip2"])
            .current_dir(&dir)
            .status()
            .expect("cargo couldn't be run to build the test plugin");
        assert!(status.success(), "the test plugin didn't build; is the wasm32-wasip2 target installed (rustup target add wasm32-wasip2)?");
        std::fs::read(dir.join("target/wasm32-wasip2/release/stemma_test_plugin.wasm")).expect("the test plugin's WASM is missing")
    })
    .clone()
}

pub fn default_plugin_source() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/stemma-default")
}

/// stemma-default's schema and views without its WASM, as a plugin
/// directory: what the tests of phases 0 to 4 were written against, so the
/// host is tested without the plugin's hooks and summaries.
pub fn default_schema_only() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let from = default_plugin_source();
        let to = std::env::temp_dir().join(format!("stemma-default-schema-{}", std::process::id()));
        std::fs::create_dir_all(&to).unwrap();
        let manifest = std::fs::read_to_string(from.join("manifest.toml")).unwrap();
        let plain = manifest.split("\n[[").next().unwrap().to_string();
        std::fs::write(to.join("manifest.toml"), plain).unwrap();
        for f in ["schema.scheme", "views.json"] {
            std::fs::copy(from.join(f), to.join(f)).unwrap();
        }
        to
    })
    .clone()
}

/// stemma-default's schema as it stood when it was checked against the old
/// generator (`fixtures/phase1-schema.scheme`), as a plugin directory.
pub fn phase1_schema_only() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let to = std::env::temp_dir().join(format!("stemma-default-phase1-{}", std::process::id()));
        std::fs::create_dir_all(&to).unwrap();
        let from = default_schema_only();
        for f in ["manifest.toml", "views.json"] {
            std::fs::copy(from.join(f), to.join(f)).unwrap();
        }
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/phase1-schema.scheme");
        std::fs::copy(fixture, to.join("schema.scheme")).unwrap();
        to
    })
    .clone()
}

/// stemma-default, built. `STEMMA_DEFAULT_WASM` may name a WASM
/// file to use instead of building it.
pub fn default_plugin_dir() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let from = default_plugin_source();
        if let Ok(p) = std::env::var("STEMMA_DEFAULT_WASM") {
            let to = std::env::temp_dir().join(format!("stemma-default-{}", std::process::id()));
            std::fs::create_dir_all(&to).unwrap();
            for f in ["manifest.toml", "schema.scheme", "views.json"] {
                std::fs::copy(from.join(f), to.join(f)).unwrap();
            }
            std::fs::copy(&p, to.join("plugin.wasm")).unwrap_or_else(|e| panic!("STEMMA_DEFAULT_WASM ({p}): {e}"));
            return to;
        }
        let status = std::process::Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
            .args(["build", "--release", "--target", "wasm32-wasip2"])
            .current_dir(&from)
            .status()
            .expect("cargo couldn't be run to build stemma-default");
        assert!(status.success(), "stemma-default didn't build; is the wasm32-wasip2 target installed (rustup target add wasm32-wasip2)?");
        from
    })
    .clone()
}

pub fn text(name: &str) -> String {
    std::fs::read_to_string(plugin_dir().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The test plugin as a `.stemma` file, with its manifest and schema
/// changed by `manifest` and `schema`.
pub fn package(manifest: impl FnOnce(String) -> String, schema: impl FnOnce(String) -> String) -> Vec<u8> {
    let m = manifest(text("manifest.toml"));
    let s = schema(text("schema.scheme"));
    stemma_server::plugins::package::write(&m, &s, Some(&text("views.json")), Some(&wasm())).unwrap()
}

/// The test plugin as it is.
pub fn tp() -> Vec<u8> {
    package(|m| m, |s| s)
}

/// A second copy of the test plugin, under another ID, hooking the first's
/// memos as the first hooks its.
pub fn tq() -> Vec<u8> {
    package(
        |m| {
            m.replace("id = \"github.com/writedan/stemma-test-plugin\"", "id = \"github.com/writedan/stemma-test-plugin-2\"")
                .replace("alias = \"tp\"", "alias = \"tq\"")
                .replace("\"github.com/writedan/stemma-test-plugin-2::Memo\"", "\"github.com/writedan/stemma-test-plugin::Memo\"")
                .replace("[[hooks]]\nentity = \"Memo\"\nops = [\"create\"]\nphase = \"before\"\n\n", "")
        },
        |s| s,
    )
}

/// The test plugin with a different version and nothing else changed.
pub fn tp_version(v: &str) -> Vec<u8> {
    package(|m| m.replace("version = \"1.0.0\"", &format!("version = \"{v}\"")), |s| s)
}
