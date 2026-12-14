/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Plugin packages (4a): a `.stemma` zip holding `manifest.toml`,
//! `schema.scheme`, `views.json` and, optionally, `plugin.wasm`.
//!
//! The limits of 3f apply: at most 50 MiB as uploaded, 200 MiB unpacked,
//! and 1,000 files.

use super::manifest::Manifest;
use anyhow::{anyhow, bail, Context, Result};
use std::io::{Read, Write};
use std::path::Path;
use stemma_scheme::Schema;

pub const MAX_PACKAGE: usize = 50 * 1024 * 1024;
pub const MAX_EXPANDED: u64 = 200 * 1024 * 1024;
pub const MAX_FILES: usize = 1000;

const MANIFEST: &str = "manifest.toml";
const SCHEMA: &str = "schema.scheme";
const VIEWS: &str = "views.json";
const WASM: &str = "plugin.wasm";

/// A package, read and parsed.
#[derive(Debug, Clone)]
pub struct Package {
    pub manifest: Manifest,
    pub manifest_text: String,
    pub schema: Schema,
    pub views: serde_json::Value,
    pub wasm: Option<Vec<u8>>,
}

impl Package {
    pub fn id(&self) -> crate::schema::PluginId {
        crate::schema::PluginId::new(self.manifest.id.clone())
    }
}

fn parse_schema(src: &str) -> Result<Schema> {
    stemma_scheme::parse(src).map_err(|errors| {
        let lines: Vec<String> = errors.iter().map(|e| format!("  schema.scheme:{}", e.render(src))).collect();
        anyhow!("schema.scheme has problems:\n{}", lines.join("\n"))
    })
}

/// Reads the parts of a package, checking the manifest against the schema.
pub fn from_parts(manifest_text: String, schema_text: &str, views: Option<&str>, wasm: Option<Vec<u8>>) -> Result<Package> {
    let manifest = Manifest::parse(&manifest_text)?;
    let schema = parse_schema(schema_text)?;
    manifest.check_dependencies(&schema)?;
    manifest.check(&schema, wasm.is_some())?;
    let views = match views {
        Some(text) => serde_json::from_str(text).context("views.json isn't valid JSON")?,
        None => serde_json::json!({ "views": [] }),
    };
    Ok(Package { manifest, manifest_text, schema, views, wasm })
}

/// Reads a `.stemma` file.
pub fn read(bytes: &[u8]) -> Result<Package> {
    if bytes.len() > MAX_PACKAGE {
        bail!("the package is larger than {} MB", MAX_PACKAGE / (1024 * 1024));
    }
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).context("the package isn't a .stemma (zip) file")?;
    if zip.len() > MAX_FILES {
        bail!("the package holds more than {MAX_FILES} files");
    }
    let mut total: u64 = 0;
    let mut files = std::collections::BTreeMap::new();
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).context("the package can't be read")?;
        if f.is_dir() {
            continue;
        }
        let name = f.name().trim_start_matches("./").to_string();
        let mut data = Vec::new();
        let limit = MAX_EXPANDED.saturating_sub(total) + 1;
        (&mut f).take(limit).read_to_end(&mut data).with_context(|| format!("{name} in the package can't be read"))?;
        total += data.len() as u64;
        if total > MAX_EXPANDED {
            bail!("the package unpacks to more than {} MB", MAX_EXPANDED / (1024 * 1024));
        }
        files.insert(name, data);
    }
    let text = |name: &str| -> Result<Option<String>> {
        files
            .get(name)
            .map(|b| String::from_utf8(b.clone()).with_context(|| format!("{name} isn't text")))
            .transpose()
    };
    let manifest = text(MANIFEST)?.ok_or_else(|| anyhow!("the package has no {MANIFEST}"))?;
    let schema = text(SCHEMA)?.ok_or_else(|| anyhow!("the package has no {SCHEMA}"))?;
    let views = text(VIEWS)?;
    from_parts(manifest, &schema, views.as_deref(), files.get(WASM).cloned())
}

/// Packs the parts of a plugin into a `.stemma` file.
pub fn write(manifest: &str, schema: &str, views: Option<&str>, wasm: Option<&[u8]>) -> Result<Vec<u8>> {
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut put = |name: &str, data: &[u8]| -> Result<()> {
        out.start_file(name, opts)?;
        out.write_all(data)?;
        Ok(())
    };
    put(MANIFEST, manifest.as_bytes())?;
    put(SCHEMA, schema.as_bytes())?;
    if let Some(v) = views {
        put(VIEWS, v.as_bytes())?;
    }
    if let Some(w) = wasm {
        put(WASM, w)?;
    }
    Ok(out.finish()?.into_inner())
}

/// Packs a plugin directory (`manifest.toml`, `schema.scheme`, and
/// optionally `views.json` and `plugin.wasm`) into a `.stemma` file.
///
/// A directory that is also the plugin's Rust crate (it has a
/// `Cargo.toml`) and holds no `plugin.wasm` uses the crate's release
/// build, as `cargo build --release --target wasm32-wasip2` leaves it.
pub fn pack_dir(dir: &Path) -> Result<Vec<u8>> {
    let read = |name: &str| std::fs::read(dir.join(name));
    let need = |name: &str| read(name).with_context(|| format!("couldn't read {name} in {}", dir.display()));
    let manifest = String::from_utf8(need(MANIFEST)?).context("manifest.toml isn't text")?;
    let schema = String::from_utf8(need(SCHEMA)?).context("schema.scheme isn't text")?;
    let views = read(VIEWS).ok().map(String::from_utf8).transpose().context("views.json isn't text")?;
    let wasm = match read(WASM) {
        Ok(w) => Some(w),
        Err(_) => built_wasm(dir)?,
    };
    write(&manifest, &schema, views.as_deref(), wasm.as_deref())
}

/// Where a plugin crate's release build of its WASM is.
pub fn built_wasm_path(dir: &Path) -> Result<Option<std::path::PathBuf>> {
    let Ok(text) = std::fs::read_to_string(dir.join("Cargo.toml")) else { return Ok(None) };
    let cargo: toml::Table = toml::from_str(&text).with_context(|| format!("Cargo.toml in {} can't be read", dir.display()))?;
    let name = cargo
        .get("package")
        .and_then(|p| p.get("name"))
        .and_then(|n| n.as_str())
        .ok_or_else(|| anyhow!("Cargo.toml in {} names no package", dir.display()))?;
    Ok(Some(dir.join("target/wasm32-wasip2/release").join(format!("{}.wasm", name.replace('-', "_")))))
}

fn built_wasm(dir: &Path) -> Result<Option<Vec<u8>>> {
    let Some(path) = built_wasm_path(dir)? else { return Ok(None) };
    match std::fs::read(&path) {
        Ok(w) => Ok(Some(w)),
        Err(_) => bail!(
            "the plugin in {} hasn't been built: run `cargo build --release --target wasm32-wasip2` there (it should make {})",
            dir.display(),
            path.display()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST_TEXT: &str = "id = \"github.com/x/y\"\nalias = \"y\"\nversion = \"1.0.0\"\nir_version = 1\n";

    #[test]
    fn packages_round_trip() {
        let bytes = write(MANIFEST_TEXT, "entity Thing { id: host::string identify }", Some("{\"views\": []}"), None).unwrap();
        let p = read(&bytes).unwrap();
        assert_eq!(p.manifest.id, "github.com/x/y");
        assert!(p.wasm.is_none());
        assert!(p.schema.entities.iter().any(|e| e.name == "Thing"));
    }

    #[test]
    fn broken_packages_are_refused() {
        assert!(read(b"not a zip").is_err());
        let no_schema = {
            let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            out.start_file(MANIFEST, zip::write::SimpleFileOptions::default()).unwrap();
            out.write_all(MANIFEST_TEXT.as_bytes()).unwrap();
            out.finish().unwrap().into_inner()
        };
        assert!(read(&no_schema).unwrap_err().to_string().contains("schema.scheme"));
        let scalars = write(MANIFEST_TEXT, "scalar Colour = \"colour\"", None, None).unwrap();
        assert!(read(&scalars).unwrap_err().to_string().contains("no plugin.wasm"));
    }

    fn default_plugin_copy(wasm: Option<&[u8]>) -> std::path::PathBuf {
        let from = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/stemma-default"));
        let to = std::env::temp_dir().join(format!("stemma-pack-{}-{}", std::process::id(), wasm.is_some()));
        std::fs::create_dir_all(to.join("src")).unwrap();
        for f in ["manifest.toml", "schema.scheme", "views.json", "Cargo.toml"] {
            std::fs::copy(from.join(f), to.join(f)).unwrap();
        }
        if let Some(w) = wasm {
            let built = to.join("target/wasm32-wasip2/release");
            std::fs::create_dir_all(&built).unwrap();
            std::fs::write(built.join("stemma_default.wasm"), w).unwrap();
        }
        to
    }

    #[test]
    fn the_default_plugin_directory_packs_its_build() {
        let dir = default_plugin_copy(Some(b"\0asm"));
        let p = read(&pack_dir(&dir).unwrap()).unwrap();
        assert_eq!(p.manifest.alias, "stemma");
        assert!(p.views["views"].is_array());
        assert_eq!(p.wasm.as_deref(), Some(&b"\0asm"[..]));
    }

    #[test]
    fn an_unbuilt_plugin_crate_says_how_to_build_it() {
        let dir = default_plugin_copy(None);
        let e = pack_dir(&dir).unwrap_err();
        assert!(e.to_string().contains("cargo build --release --target wasm32-wasip2"), "{e}");
    }
}
