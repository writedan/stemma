/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The schema IR: what a `.scheme` file means, as plain data.
//!
//! The IR is what the host installs, hashes and compares, and what clients
//! read from `GET /schema`. It serializes to JSON with `ir_version: 1`;
//! anything that changes its meaning must bump the version.
//!
//! Every field name here is already in its wire form (camelCase, `r#`
//! stripped). Type names keep the old convention: `type Name { ... }`
//! declares `NameType`, and a group variant `Group { ... }` declares
//! `GroupType`.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

pub const IR_VERSION: u32 = 1;

/// A possibly-qualified name: `Person`, `stemma::Person`, `host::string`.
/// `ns` is a `use` alias, or `host` for the host's own scalars.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct QualifiedName {
    pub ns: Option<String>,
    pub name: String,
}

impl QualifiedName {
    pub fn local(name: impl Into<String>) -> Self {
        Self { ns: None, name: name.into() }
    }

    pub fn qualified(ns: impl Into<String>, name: impl Into<String>) -> Self {
        Self { ns: Some(ns.into()), name: name.into() }
    }

    pub fn is_host(&self) -> bool {
        self.ns.as_deref() == Some(HOST_NS)
    }
}

/// The namespace of the host's own scalars.
pub const HOST_NS: &str = "host";

/// The host scalars every schema may use as `host::<name>`.
pub const HOST_SCALARS: &[&str] = &[
    "string", "uri", "language", "date", "timestamp", "int", "float", "point", "bool", "blob",
];

impl fmt::Display for QualifiedName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.ns {
            Some(ns) => write!(f, "{ns}::{}", self.name),
            None => f.write_str(&self.name),
        }
    }
}

impl Serialize for QualifiedName {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for QualifiedName {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Ok(match s.split_once("::") {
            Some((ns, name)) => QualifiedName::qualified(ns, name),
            None => QualifiedName::local(s),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Schema {
    pub ir_version: u32,
    pub uses: Vec<Use>,
    pub scalars: Vec<ScalarDecl>,
    pub types: Vec<TypeDecl>,
    pub entities: Vec<EntityDecl>,
    pub triggers: Vec<TriggerDecl>,
    pub searches: Vec<SearchDecl>,
    pub containers: Vec<ContainerDecl>,
    /// Choices added to other types (D54). Not part of the structural
    /// hash: adding a choice never makes a new scheme.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extends: Vec<TypeExtension>,
}

impl Default for Schema {
    fn default() -> Self {
        Self {
            ir_version: IR_VERSION,
            uses: Vec::new(),
            scalars: Vec::new(),
            types: Vec::new(),
            entities: Vec::new(),
            triggers: Vec::new(),
            searches: Vec::new(),
            containers: Vec::new(),
            extends: Vec::new(),
        }
    }
}

/// `use alias = "<plugin-id>" <semver-range>;`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Use {
    pub alias: String,
    pub plugin: String,
    pub range: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScalarDecl {
    pub name: String,
    pub format: String,
    pub display: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeDecl {
    /// Already suffixed: `IdentifierType`.
    pub name: String,
    pub display: Option<String>,
    pub description: Option<String>,
    pub exhaustive: bool,
    pub variants: Vec<VariantDecl>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VariantDecl {
    /// As written: `Primary`, or for a group, `RegionQualifier` (whose type
    /// is `RegionQualifierType`).
    pub name: String,
    pub display: Option<String>,
    pub description: Option<String>,
    /// Whether this is the default child of its parent type.
    pub default: bool,
    pub payload: VariantPayload,
    /// Other ways of writing this choice ("R.C." for Catholic, D55). Typing
    /// or importing one of them picks the choice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spellings: Vec<String>,
}

/// `extend alias::SomeType { ... }`: choices added to a type, or to a group
/// in it. An entry naming a choice the type already has refers to that
/// choice: its spellings are added to it, and the choices inside it are
/// added under it. Every other entry is a new choice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeExtension {
    pub target: QualifiedName,
    pub variants: Vec<VariantDecl>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum VariantPayload {
    Unit,
    /// `Name = [field: Type, ...]`
    Struct { fields: Vec<VariantField> },
    /// `Name = [Type, ...]`; the fields are named `0`, `1`, ...
    Tuple { fields: Vec<VariantField> },
    /// `Name { ... }`: a nested type.
    Group { group: Box<TypeDecl> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VariantField {
    pub name: String,
    pub target: QualifiedName,
    pub is_ref: bool,
    /// `opt`: the choice may be made without this detail ("served in the
    /// military", branch unknown).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityDecl {
    pub name: String,
    pub is_edge: bool,
    pub display: Option<String>,
    pub description: Option<String>,
    pub fields: Vec<FieldDecl>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldDecl {
    pub name: String,
    pub target: QualifiedName,
    pub many: bool,
    pub optional: bool,
    /// The edge entity a `via` field goes through.
    pub via: Option<QualifiedName>,
    pub identify: bool,
    pub kind: bool,
    pub auto: bool,
    pub is_ref: bool,
    pub within: Option<Within>,
    pub generate: Option<String>,
    pub derive: Option<Vec<DeriveHop>>,
    pub display: Option<String>,
    pub description: Option<String>,
}

/// `within scope.list`. `scope` is as written: a sibling field's name or an
/// entity's name; `list` is camelCased.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Within {
    pub scope: String,
    pub list: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeriveHop {
    pub inverse: bool,
    /// Only for an inverse hop: the entity whose field points back.
    pub entity: Option<QualifiedName>,
    pub field: String,
}

impl DeriveHop {
    /// The flat form stored on a derived field's `path`: a forward hop is
    /// its field, an inverse hop `^Entity.field`.
    pub fn path_step(&self) -> String {
        match (&self.entity, self.inverse) {
            (Some(e), true) => format!("^{}.{}", e.name, self.field),
            _ => self.field.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "form")]
pub enum TriggerDecl {
    Via {
        label: String,
        edge: QualifiedName,
    },
    On {
        label: String,
        entity: String,
        from: String,
        to: String,
        kind: Option<QualifiedName>,
    },
}

impl TriggerDecl {
    pub fn label(&self) -> &str {
        match self {
            TriggerDecl::Via { label, .. } | TriggerDecl::On { label, .. } => label,
        }
    }
}

/// `search Entity { key: path, ... }`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchDecl {
    pub entity: String,
    pub keys: Vec<SearchKey>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchKey {
    pub name: String,
    pub path: Vec<PathHop>,
}

/// One hop of a search path: a field, optionally filtered to the list items
/// whose type field `filter.field` is the variant `filter.variant`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PathHop {
    pub field: String,
    pub filter: Option<PathFilter>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PathFilter {
    pub field: String,
    pub variant: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerDecl {
    pub name: String,
    pub display: Option<String>,
    pub description: Option<String>,
    pub members: Vec<ContainerMember>,
    /// Which member's summary labels the container (D29). `None` means the
    /// first member.
    pub summary_from: Option<String>,
    pub fields: Vec<ContainerField>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerMember {
    pub name: String,
    pub target: QualifiedName,
    pub optional: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerField {
    pub name: String,
    pub source: ContainerFieldSource,
    pub display: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum ContainerFieldSource {
    /// `name: from member.path`
    From { member: String, path: Vec<String> },
    /// `name: Type [opt]`, stored on the container itself.
    Own { target: QualifiedName, many: bool, optional: bool },
}