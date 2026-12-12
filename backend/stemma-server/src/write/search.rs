/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Search keys (2j): `(:SearchKey {_plugin, _entity, key, v, vl?, v2?, release})-[:OF]->(root)`.
//!
//! A root's keys are rebuilt from scratch at commit whenever anything under
//! it changed, while the root is locked. Each value found along a search
//! path gives one key: `v` is the neutral key (D37); `vl` the language key,
//! when the value's node has a `lang`; and for a date, `v` and `v2` are the
//! start and end of the time it covers (no span, no key). A path ending at a
//! choice gives the choice's name.

use super::nodes::{ids_param, NodeRec};
use super::tree::{self, Tree};
use super::{ObjId, WriteCtx, WriteError};
use crate::scalars::{HostScalar, KeyConfig};
use crate::schema::{self, FieldTarget};
use query_builder::query;
use query_builder::values::PropertyValue;
use serde_json::Value as Json;
use std::collections::BTreeMap;
use stemma_scheme::PathHop;

/// The `release` recorded on keys the host builds.
pub fn host_release() -> String {
    format!("host@{}", env!("CARGO_PKG_VERSION"))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    pub key: String,
    pub v: String,
    pub vl: Option<String>,
    pub v2: Option<String>,
}

/// The keys `t`'s top node should have.
pub fn keys_for(t: &Tree, config: &KeyConfig) -> Result<Vec<Key>, WriteError> {
    let top = &t.nodes[&t.top];
    let mut out = Vec::new();
    for sk in schema::searches(&top.plugin, &top.entity, top.scheme)? {
        let Some((last, init)) = sk.path.split_last() else { continue };
        let mut cur = vec![t.top];
        for hop in init {
            cur = step(t, &cur, hop)?;
        }
        for id in cur {
            let n = &t.nodes[&id];
            out.extend(leaf_keys(t, n, &sk.name, last, config)?);
        }
    }
    Ok(out)
}

fn step(t: &Tree, from: &[ObjId], hop: &PathHop) -> Result<Vec<ObjId>, WriteError> {
    let mut out = Vec::new();
    for id in from {
        for child in t.children_in(*id, &hop.field) {
            if let Some(filter) = &hop.filter {
                if !has_choice(t, &t.nodes[&child], &filter.field, &filter.variant)? {
                    continue;
                }
            }
            out.push(child);
        }
    }
    Ok(out)
}

fn choices(t: &Tree, n: &NodeRec, field: &str) -> Vec<String> {
    let mut out = match n.props.get(field) {
        Some(PropertyValue::String(s)) => vec![s.clone()],
        Some(PropertyValue::StringArray(a)) => a.clone(),
        _ => Vec::new(),
    };
    for c in t.children_in(n.id, field) {
        out.push(t.nodes[&c].entity.clone());
    }
    out
}

fn has_choice(t: &Tree, n: &NodeRec, field: &str, variant: &str) -> Result<bool, WriteError> {
    let def = n.field(field)?;
    let FieldTarget::Type { plugin, name, version } = &def.target else { return Ok(false) };
    let wanted = schema::variant_names_under(plugin, name, variant, *version)?;
    Ok(choices(t, n, field).iter().any(|c| wanted.contains(c)))
}

fn leaf_keys(t: &Tree, n: &NodeRec, key: &str, hop: &PathHop, config: &KeyConfig) -> Result<Vec<Key>, WriteError> {
    if let Some(filter) = &hop.filter {
        if !has_choice(t, n, &filter.field, &filter.variant)? {
            return Ok(Vec::new());
        }
    }
    let def = n.field(&hop.field)?;
    let mut out = Vec::new();
    match &def.target {
        FieldTarget::Type { .. } => {
            for c in choices(t, n, &hop.field) {
                out.push(Key { key: key.to_string(), v: c, vl: None, v2: None });
            }
        }
        FieldTarget::Scalar { .. } => {
            let Some(h) = def.target.host_scalar() else { return Ok(out) };
            let lang = match n.props.get("lang") {
                Some(PropertyValue::String(l)) if n.fields()?.iter().any(|f| f.name == "lang") => Some(l.clone()),
                _ => None,
            };
            for v in values(n.props.get(&hop.field)) {
                let ks = h.index_key(&v, lang.as_deref(), config).unwrap_or_default();
                match (h, ks.as_slice()) {
                    (HostScalar::Date, [start, end]) => {
                        out.push(Key { key: key.to_string(), v: start.clone(), vl: None, v2: Some(end.clone()) })
                    }
                    (HostScalar::Date, _) => {}
                    (_, [neutral, language]) => out.push(Key {
                        key: key.to_string(),
                        v: neutral.clone(),
                        vl: Some(language.clone()),
                        v2: None,
                    }),
                    (_, [neutral]) => out.push(Key { key: key.to_string(), v: neutral.clone(), vl: None, v2: None }),
                    _ => {}
                }
            }
        }
        FieldTarget::Entity { .. } => {}
    }
    Ok(out)
}

fn values(p: Option<&PropertyValue>) -> Vec<Json> {
    match p {
        Some(PropertyValue::String(s)) => vec![Json::String(s.clone())],
        Some(PropertyValue::Integer(i)) => vec![Json::from(*i)],
        Some(PropertyValue::Float(f)) => vec![Json::from(*f)],
        Some(PropertyValue::Boolean(b)) => vec![Json::Bool(*b)],
        Some(PropertyValue::StringArray(a)) => a.iter().cloned().map(Json::String).collect(),
        Some(PropertyValue::IntegerArray(a)) => a.iter().copied().map(Json::from).collect(),
        Some(PropertyValue::FloatArray(a)) => a.iter().copied().map(Json::from).collect(),
        Some(PropertyValue::BooleanArray(a)) => a.iter().copied().map(Json::Bool).collect(),
        _ => Vec::new(),
    }
}

/// Deletes and recreates `root`'s keys. The root must be locked.
pub async fn rebuild(c: &mut WriteCtx, root: ObjId) -> Result<(), WriteError> {
    super::nodes::lock(c, &[root]).await?;
    let q = query!("MATCH (s:SearchKey)-[:OF]->(n:Obj {_id: $id}) DETACH DELETE s").param("id", root.to_string());
    c.write(q).await?;
    let t = match tree::load(c, root).await {
        Ok(t) => t,
        Err(WriteError::NotFound(_)) => return Ok(()),
        Err(e) => return Err(e),
    };
    let top = t.nodes[&root].clone();
    let keys = keys_for(&t, &KeyConfig::from_env())?;
    if keys.is_empty() {
        return Ok(());
    }
    let opt = |v: Option<String>| v.map(PropertyValue::String).unwrap_or(PropertyValue::Null);
    let rows: Vec<BTreeMap<String, PropertyValue>> = keys
        .into_iter()
        .map(|k| {
            BTreeMap::from([
                ("key".to_string(), PropertyValue::String(k.key)),
                ("v".to_string(), PropertyValue::String(k.v)),
                ("vl".to_string(), opt(k.vl)),
                ("v2".to_string(), opt(k.v2)),
            ])
        })
        .collect();
    let q = query!(
        "UNWIND $rows AS row MATCH (n:Obj {_id: $id}) CREATE (:SearchKey {_plugin: $plugin, _entity: $entity, \
         key: row.key, v: row.v, vl: row.vl, v2: row.v2, release: $release})-[:OF]->(n)"
    )
    .param("rows", PropertyValue::MapArray(rows))
    .param("id", root.to_string())
    .param("plugin", top.plugin.as_str())
    .param("entity", top.entity.clone())
    .param("release", host_release());
    c.write(q).await?;
    Ok(())
}

/// Removes every key of `ids`.
pub async fn purge(c: &mut WriteCtx, ids: &[ObjId]) -> Result<(), WriteError> {
    let q = query!("MATCH (s:SearchKey)-[:OF]->(n:Obj) WHERE n._id IN $ids DETACH DELETE s").param("ids", ids_param(ids));
    c.write(q).await?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::schema::{PluginId, Published};
    use crate::write::nodes::NodeRec;
    use std::collections::{BTreeMap, HashMap};
    use uuid::Uuid;

    pub(crate) const GX: &str = "github.com/writedan/stemma-gedcomx";

    pub(crate) fn load_gedcomx() -> PluginId {
        let dir = crate::plugins::load_dir(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/gedcomx")))
            .unwrap();
        let id = PluginId::new(GX);
        schema::cache_insert(Published {
            plugin: id.clone(),
            scheme: 1,
            source: dir.manifest.version.clone(),
            hash: String::new(),
            pins: BTreeMap::new(),
            ir: dir.schema,
        });
        id
    }

    pub(crate) struct Builder {
        pub tree: Tree,
    }

    impl Builder {
        pub(crate) fn new(entity: &str, props: &[(&str, PropertyValue)]) -> Self {
            let rec = node(entity, None, props, true);
            let top = rec.id;
            Builder { tree: Tree { top, nodes: HashMap::from([(top, rec)]), children: HashMap::new() } }
        }

        pub(crate) fn add(&mut self, owner: Uuid, field: &str, entity: &str, ty: Option<&str>, props: &[(&str, PropertyValue)]) -> Uuid {
            let rec = node(entity, ty, props, false);
            let id = rec.id;
            self.tree.nodes.insert(id, rec);
            self.tree.children.entry(owner).or_default().push((field.to_string(), id));
            id
        }
    }

    fn node(entity: &str, ty: Option<&str>, props: &[(&str, PropertyValue)], root: bool) -> NodeRec {
        NodeRec {
            id: Uuid::now_v7(),
            rev: 1,
            plugin: PluginId::new(GX),
            entity: entity.to_string(),
            ty: ty.map(str::to_string),
            scheme: 1,
            root,
            props: props.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
        }
    }

    pub(crate) fn s(v: &str) -> PropertyValue {
        PropertyValue::String(v.to_string())
    }

    fn date(input: &str) -> PropertyValue {
        let v = HostScalar::Date.parse(input, "en").unwrap();
        HostScalar::Date.to_property(&v).unwrap()
    }

    fn span(input: &str) -> (String, String) {
        let v = HostScalar::Date.parse(input, "en").unwrap();
        let keys = HostScalar::Date.index_key(&v, None, &KeyConfig::default()).unwrap();
        (keys[0].clone(), keys[1].clone())
    }

    pub(crate) fn person() -> Builder {
        let mut b = Builder::new("Person", &[]);
        let top = b.tree.top;
        let subject = b.add(top, "subject", "Subject", None, &[]);
        b.add(subject, "identifiers", "Identifier", None, &[("type", s("Primary")), ("value", s("urn:x:1"))]);
        b.add(subject, "identifiers", "Identifier", None, &[("type", s("Deprecated")), ("value", s("urn:x:2"))]);
        let name = b.add(top, "names", "Name", None, &[]);
        b.add(name, "nameForms", "NameForm", None, &[("fullText", s("Müller")), ("lang", s("de"))]);
        b.add(name, "nameForms", "NameForm", None, &[("fullText", s("Istanbul Smith"))]);
        let birth = b.add(top, "facts", "Fact", None, &[("type", s("Birth"))]);
        b.add(birth, "date", "Date", None, &[("value", date("about 1855"))]);
        let census = b.add(top, "facts", "Fact", None, &[("type", s("Census"))]);
        b.add(census, "date", "Date", None, &[("value", date("1880"))]);
        b
    }

    #[test]
    fn a_person_gets_name_and_date_keys() {
        load_gedcomx();
        let b = person();
        let keys = keys_for(&b.tree, &KeyConfig::default()).unwrap();
        let names: Vec<_> = keys.iter().filter(|k| k.key == "name").collect();
        assert_eq!(names.len(), 2);
        assert_eq!(names[0].v, "muller");
        assert_eq!(names[0].vl.as_deref(), Some(crate::scalars::text::language_key("Müller", "de").as_str()));
        assert_eq!(names[1].v, "istanbul smith");
        assert_eq!(names[1].vl, None);
        let births: Vec<_> = keys.iter().filter(|k| k.key == "birth").collect();
        assert_eq!(births.len(), 1, "the census fact is filtered out");
        let (start, end) = span("about 1855");
        assert_eq!(births[0].v, start);
        assert_eq!(births[0].v2.as_deref(), Some(end.as_str()));
        assert!(keys.iter().all(|k| k.key != "death"));
    }

    #[test]
    fn a_choice_at_the_end_of_a_path_is_its_name() {
        let id = load_gedcomx();
        let b = Builder::new("Event", &[("type", s("Birth"))]);
        let keys = keys_for(&b.tree, &KeyConfig::default()).unwrap();
        assert_eq!(keys, vec![Key { key: "type".into(), v: "Birth".into(), vl: None, v2: None }]);
        assert!(schema::searches(&id, "Event", 1).unwrap().iter().any(|k| k.name == "date"));
    }

    #[test]
    fn a_group_filter_matches_the_choices_inside_it() {
        let id = load_gedcomx();
        let names = schema::variant_names_under(&id, "FactType", "PersonalFact", 1).unwrap();
        assert!(names.contains(&"Birth".to_string()) && names.contains(&"PersonalFactType".to_string()));
        assert_eq!(schema::variant_names_under(&id, "FactType", "Birth", 1).unwrap(), vec!["Birth"]);
    }

    #[test]
    fn identifier_values_follow_the_identify_chain() {
        load_gedcomx();
        let b = person();
        let mut v = crate::write::ident::values(&b.tree).unwrap();
        v.sort();
        assert_eq!(v, vec!["urn:x:1", "urn:x:2"]);
        assert_eq!(
            crate::write::ident::key(&PluginId::new(GX), "Person", "urn:x:1"),
            "github.com/writedan/stemma-gedcomx|Person|urn:x:1"
        );
    }

    #[test]
    fn identifiers_are_looked_up_as_stored() {
        let id = load_gedcomx();
        assert_eq!(crate::write::ident::normalize(&id, "Person", "HTTPS://Example.COM/a").unwrap(), "https://example.com/a");
        assert_eq!(crate::write::ident::normalize(&id, "Person", "not a uri").unwrap(), "not a uri");
    }

    #[test]
    fn ownership_follows_the_schema() {
        let id = load_gedcomx();
        let f = |e: &str, name: &str| schema::entity_fields(&id, e, 1).unwrap().into_iter().find(|f| f.name == name).unwrap();
        assert!(f("Person", "names").is_owned());
        assert!(f("Person", "events").is_owned(), "a via field owns its edge entities");
        assert!(!f("Relationship", "person1").is_owned());
        assert!(f("Fact", "type").is_owned());
        assert!(!f("Name", "date").is_ref && f("Name", "date").is_owned());
        assert!(!f("MediaReference", "artifact").is_owned(), "a derived field owns nothing");
        let events = f("Person", "events");
        assert!(matches!(events.edge, Some(FieldTarget::Entity { ref name, .. }) if name == "EventRole"));
        assert!(matches!(events.target, FieldTarget::Entity { ref name, .. } if name == "Event"));
    }
}