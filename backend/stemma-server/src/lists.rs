/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The user's own lists (D52–D55): the choices a person adds to plugins'
//! open types ("Christian" → "Catholic" → "Latin"), and the other ways of
//! spelling a choice ("R.C." for Catholic).
//!
//! They live in one local plugin, `local:lists`, whose schema holds nothing
//! but `extend` blocks, so they are published and checked like any other
//! schema: users can't add to a closed list, names never clash, and adding
//! a choice never makes a new scheme. People never see choice names; a
//! choice's name is made from the words they typed, which become its label.
//!
//! Merging one of the user's choices into another moves every record that
//! uses it, through the write path, in one transaction, then removes it and
//! keeps its words as a spelling of the one it was merged into.

use crate::install;
use crate::plugins::registry;
use crate::schema::{self, FieldTarget, PluginId};
use crate::write::{self, Ctx, FieldPatch, ObjId, Principal, TxnSpec, WriteError, WriteOp};
use neo4rs::Graph;
use query_builder::{query, quote_name};
use serde_json::{json, Value as Json};
use std::sync::LazyLock;
use stemma_scheme::{QualifiedName, Schema, TypeDecl, TypeExtension, Use, VariantDecl, VariantPayload};
use tokio::sync::Mutex;

pub const LISTS: &str = "local:lists";

static EDITS: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

fn invalid(m: impl Into<String>) -> WriteError {
    WriteError::Invalid(m.into())
}

fn lists_id() -> PluginId {
    PluginId::new(LISTS)
}

/// The user's lists as they are now.
pub fn current() -> Schema {
    schema::current_version(&lists_id())
        .ok()
        .and_then(|v| schema::published(&lists_id(), v).ok())
        .map(|p| p.ir.clone())
        .unwrap_or_default()
}

fn find<'a>(vs: &'a [VariantDecl], name: &str) -> Option<&'a VariantDecl> {
    for v in vs {
        if v.name == name {
            return Some(v);
        }
        if let VariantPayload::Group { group } = &v.payload {
            if let Some(f) = find(&group.variants, name) {
                return Some(f);
            }
        }
    }
    None
}

fn find_mut<'a>(vs: &'a mut [VariantDecl], name: &str) -> Option<&'a mut VariantDecl> {
    for v in vs.iter_mut() {
        if v.name == name {
            return Some(v);
        }
        if let VariantPayload::Group { group } = &mut v.payload {
            if let Some(f) = find_mut(&mut group.variants, name) {
                return Some(f);
            }
        }
    }
    None
}

fn group_of(v: &mut VariantDecl) -> &mut Vec<VariantDecl> {
    if matches!(v.payload, VariantPayload::Unit) {
        v.payload = VariantPayload::Group {
            group: Box::new(TypeDecl { name: format!("{}Type", v.name), display: None, description: None, exhaustive: false, variants: Vec::new() }),
        };
    }
    match &mut v.payload {
        VariantPayload::Group { group } => &mut group.variants,
        _ => unreachable!(),
    }
}

fn unit(name: &str) -> VariantDecl {
    VariantDecl { name: name.to_string(), display: None, description: None, default: false, payload: VariantPayload::Unit, spellings: Vec::new() }
}

/// The extension entries the user's lists hold for one type, as a tree:
/// the user's own choices where they were put, and anchors naming the
/// plugin's choices that the user added under or spelled differently.
fn entries_mut<'a>(lists: &'a mut Schema, alias: &str, type_name: &str) -> &'a mut Vec<VariantDecl> {
    let target = QualifiedName::qualified(alias, type_name);
    let i = match lists.extends.iter().position(|e| e.target == target) {
        Some(i) => i,
        None => {
            lists.extends.push(TypeExtension { target, variants: Vec::new() });
            lists.extends.len() - 1
        }
    };
    &mut lists.extends[i].variants
}

fn alias_for(lists: &mut Schema, plugin: &PluginId) -> String {
    if let Some(u) = lists.uses.iter().find(|u| u.plugin == plugin.as_str()) {
        return u.alias.clone();
    }
    let wanted = registry::head(plugin).map(|r| r.manifest.alias.clone()).unwrap_or_else(|| "p".into());
    let mut alias = wanted.clone();
    let mut n = 2;
    while lists.uses.iter().any(|u| u.alias == alias) {
        alias = format!("{wanted}{n}");
        n += 1;
    }
    lists.uses.push(Use { alias: alias.clone(), plugin: plugin.as_str().to_string(), range: "*".into() });
    alias
}

/// Adds `entry` under `under` (a choice of the merged type), or at the top
/// when `under` is `None`.
fn place(entries: &mut Vec<VariantDecl>, under: Option<&str>, entry: VariantDecl) {
    let Some(under) = under else {
        entries.push(entry);
        return;
    };
    if let Some(own) = find_mut(entries, under) {
        group_of(own).push(entry);
        return;
    }
    let mut anchor = unit(under);
    group_of(&mut anchor).push(entry);
    entries.push(anchor);
}

/// A choice name made from words: "Roman Catholic" → `RomanCatholic`,
/// unique within the type.
pub fn name_from(label: &str, taken: impl Fn(&str) -> bool) -> String {
    let folded = crate::scalars::text::neutral_key(label);
    let mut base = String::new();
    for word in folded.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()) {
        let mut cs = word.chars();
        if let Some(f) = cs.next() {
            base.push(f.to_ascii_uppercase());
            base.extend(cs);
        }
    }
    if base.is_empty() || base.starts_with(|c: char| c.is_ascii_digit()) {
        base = format!("Choice{base}");
    }
    let mut name = base.clone();
    let mut n = 2;
    while taken(&name) {
        name = format!("{base}{n}");
        n += 1;
    }
    name
}

fn has_choice(t: &TypeDecl, name: &str) -> bool {
    t.name == name || t.variants.iter().any(|v| v.name == name || matches!(&v.payload, VariantPayload::Group { group } if has_choice(group, name)))
}

fn type_target(plugin: &PluginId, type_name: &str) -> Result<TypeDecl, WriteError> {
    let version = schema::current_version(plugin).map_err(|e| WriteError::NotFound(format!("{e:#}")))?;
    schema::choices_of(plugin, type_name, version).map_err(|e| WriteError::NotFound(format!("{e:#}")))
}

async fn save(graph: &Graph, lists: &Schema) -> Result<(), WriteError> {
    let version = schema::current_version(&lists_id()).map(|v| v + 1).unwrap_or(1);
    install::publish(graph, &lists_id(), lists, &format!("0.0.{version}")).await.map_err(|e| invalid(format!("{e:#}")))?;
    Ok(())
}

/// Adds the choice `label` to `plugin`'s `type_name`, under `under` if
/// given, returning the new choice's name.
pub async fn add(graph: &Graph, plugin: &PluginId, type_name: &str, label: &str, under: Option<&str>) -> Result<String, WriteError> {
    let label = label.trim();
    if label.is_empty() {
        return Err(invalid("Please type the words for the new choice."));
    }
    let _guard = EDITS.lock().await;
    let t = type_target(plugin, type_name)?;
    if let Some(u) = under {
        if !has_choice(&t, u) {
            return Err(invalid(format!("There is no choice '{u}' to put it under.")));
        }
    }
    let version = schema::current_version(plugin).unwrap_or(1);
    let existing = schema::resolve_choice(plugin, type_name, label, version).unwrap_or_default();
    if has_choice(&t, &existing) {
        return Err(invalid(format!("\"{label}\" is already a choice.")));
    }
    let name = name_from(label, |n| has_choice(&t, n));
    let mut lists = current();
    let alias = alias_for(&mut lists, plugin);
    let mut entry = unit(&name);
    entry.display = Some(label.to_string());
    place(entries_for(&mut lists, &alias, plugin, type_name), under, entry);
    save(graph, &lists).await?;
    Ok(name)
}

/// The choices leading from the root type down to the group `type_name`
/// (`["Religion"]` for `ReligionType` in `FactValueType`); empty for a
/// root type.
fn group_path(plugin: &PluginId, type_name: &str) -> Vec<String> {
    fn walk(t: &TypeDecl, name: &str, path: &mut Vec<String>) -> bool {
        for v in &t.variants {
            if let VariantPayload::Group { group } = &v.payload {
                path.push(v.name.clone());
                if group.name == name || walk(group, name, path) {
                    return true;
                }
                path.pop();
            }
        }
        false
    }
    let Ok(version) = schema::current_version(plugin) else { return Vec::new() };
    let Ok(p) = schema::published(plugin, version) else { return Vec::new() };
    let mut path = Vec::new();
    for t in &p.ir.types {
        if t.name == type_name {
            return Vec::new();
        }
        if walk(t, type_name, &mut path) {
            return path;
        }
    }
    Vec::new()
}

/// The entries for the group at `path`, anchoring each step of it.
fn scoped<'a>(mut entries: &'a mut Vec<VariantDecl>, path: &[String]) -> &'a mut Vec<VariantDecl> {
    for step in path {
        let i = match entries.iter().position(|v| &v.name == step) {
            Some(i) => i,
            None => {
                entries.push(unit(step));
                entries.len() - 1
            }
        };
        entries = group_of(&mut entries[i]);
    }
    entries
}

/// The entries the user's lists hold for `type_name`, which may be a group
/// inside a root type: extensions name root types, so a group's choices go
/// under anchors naming the way down to it.
fn entries_for<'a>(lists: &'a mut Schema, alias: &str, plugin: &PluginId, type_name: &str) -> &'a mut Vec<VariantDecl> {
    let path = group_path(plugin, type_name);
    scoped(entries_mut(lists, alias, &t_root_name(plugin, type_name)), &path)
}

/// Extensions target root types; a group is reached through its root.
fn t_root_name(plugin: &PluginId, type_name: &str) -> String {
    let Ok(version) = schema::current_version(plugin) else { return type_name.to_string() };
    let Ok(p) = schema::published(plugin, version) else { return type_name.to_string() };
    for t in &p.ir.types {
        if has_choice(t, type_name) {
            return t.name.clone();
        }
    }
    type_name.to_string()
}

/// Remembers `spelling` as another way of writing `choice`.
pub async fn add_spelling(graph: &Graph, plugin: &PluginId, type_name: &str, choice: &str, spelling: &str) -> Result<(), WriteError> {
    let spelling = spelling.trim();
    if spelling.is_empty() {
        return Ok(());
    }
    let _guard = EDITS.lock().await;
    let t = type_target(plugin, type_name)?;
    if !has_choice(&t, choice) {
        return Err(invalid(format!("There is no choice '{choice}'.")));
    }
    let mut lists = current();
    let alias = alias_for(&mut lists, plugin);
    let entries = entries_for(&mut lists, &alias, plugin, type_name);
    let target = match find_mut(entries, choice) {
        Some(v) => v,
        None => {
            entries.push(unit(choice));
            entries.last_mut().expect("just pushed")
        }
    };
    if !target.spellings.iter().any(|s| s.eq_ignore_ascii_case(spelling)) {
        target.spellings.push(spelling.to_string());
    }
    save(graph, &lists).await
}

/// The fields, anywhere in any installed schema, that hold a choice of
/// `plugin`'s `root`: (plugin, entity or choice, its type when a choice,
/// field, many).
fn fields_holding(plugin: &PluginId, root: &str) -> Vec<(PluginId, String, Option<String>, String, bool)> {
    let mut out = Vec::new();
    for p in schema::installed_current() {
        let owners: Vec<(String, Option<String>)> = p
            .ir
            .entities
            .iter()
            .map(|e| (e.name.clone(), None))
            .chain(all_payload_variants(&p.ir).into_iter().map(|(t, v)| (v, Some(t))))
            .collect();
        for (owner, ty) in owners {
            let Ok(fields) = schema::node_fields(&p.plugin, &owner, ty.as_deref(), p.scheme) else { continue };
            for f in fields {
                if let FieldTarget::Type { plugin: tp, name, .. } = &f.target {
                    if tp == plugin && name == root {
                        out.push((p.plugin.clone(), owner.clone(), ty.clone(), f.name.clone(), f.many));
                    }
                }
            }
        }
    }
    out
}

fn all_payload_variants(s: &Schema) -> Vec<(String, String)> {
    fn walk(t: &TypeDecl, root: &str, out: &mut Vec<(String, String)>) {
        for v in &t.variants {
            match &v.payload {
                VariantPayload::Struct { .. } | VariantPayload::Tuple { .. } => out.push((root.to_string(), v.name.clone())),
                VariantPayload::Group { group } => walk(group, root, out),
                VariantPayload::Unit => {}
            }
        }
    }
    let mut out = Vec::new();
    for t in &s.types {
        walk(t, &t.name, &mut out);
    }
    out
}

fn remove(entries: &mut Vec<VariantDecl>, name: &str) -> Option<VariantDecl> {
    if let Some(i) = entries.iter().position(|v| v.name == name) {
        return Some(entries.remove(i));
    }
    for v in entries.iter_mut() {
        if let VariantPayload::Group { group } = &mut v.payload {
            if let Some(r) = remove(&mut group.variants, name) {
                return Some(r);
            }
        }
    }
    None
}

/// Merges the user's choice `from` into `into`: every record holding `from`
/// holds `into` instead, `from` is removed, and its words become spellings
/// of `into`. Returns how many records changed.
pub async fn merge(graph: &Graph, plugin: &PluginId, type_name: &str, from: &str, into: &str) -> Result<usize, WriteError> {
    if from == into {
        return Err(invalid("A choice can't be merged into itself."));
    }
    let _guard = EDITS.lock().await;
    let t = type_target(plugin, type_name)?;
    if !has_choice(&t, into) {
        return Err(invalid(format!("There is no choice '{into}'.")));
    }
    let root = t_root_name(plugin, type_name);
    let mut lists = current();
    let alias = alias_for(&mut lists, plugin);
    let removed = {
        let entries = entries_mut(&mut lists, &alias, &root);
        match find(entries, from) {
            Some(v) if v.display.is_some() => {}
            _ => return Err(invalid(format!("'{from}' isn't one of your own choices, so it can't be merged away."))),
        }
        if matches!(find(entries, from).map(|v| &v.payload), Some(VariantPayload::Group { group }) if !group.variants.is_empty()) {
            return Err(invalid("That choice has choices under it. Move or merge those first."));
        }
        remove(entries, from).expect("found above")
    };
    let mut moved = 0;
    let holders = fields_holding(plugin, &root);
    let found = {
        let mut ids: Vec<(ObjId, String, bool)> = Vec::new();
        for (p, owner, _, field, many) in &holders {
            let test = if *many { format!("$from IN n.{}", quote_name(field)) } else { format!("n.{} = $from", quote_name(field)) };
            let q = query!(format!("MATCH (n:Obj {{_plugin: $plugin, _entity: $entity}}) WHERE {test} RETURN n._id AS id"))
                .param("plugin", p.as_str())
                .param("entity", owner.as_str())
                .param("from", from);
            let rows = query_builder::neo4rs::execute(graph, &q).await.map_err(|e| WriteError::Database(anyhow::anyhow!("{e}")))?;
            for r in &rows.rows {
                if let Some(id) = write::nodes::id_col(r, "id") {
                    ids.push((id, field.clone(), *many));
                }
            }
        }
        ids
    };
    if !found.is_empty() {
        let (from_s, into_s) = (from.to_string(), into.to_string());
        let r = write::transact(graph, TxnSpec::user(Principal::local()), |ctx: &Ctx| {
            let (found, from_s, into_s) = (found.clone(), from_s.clone(), into_s.clone());
            Box::pin(async move {
                for (id, field, many) in found {
                    let p = if many { json!({ "remove": [from_s], "add": [into_s] }) } else { json!({ "set": into_s }) };
                    let patch: FieldPatch = serde_json::from_value(p).map_err(|e| invalid(e.to_string()))?;
                    write::apply(ctx, WriteOp::Patch { id, field, expect_rev: None, patch }).await?;
                }
                Ok(())
            })
        })
        .await;
        r?;
        moved = found.len();
    }
    let entries = entries_for(&mut lists, &alias, plugin, type_name);
    let mut words: Vec<String> = removed.display.into_iter().chain(removed.spellings).collect();
    let target = match find_mut(entries, into) {
        Some(v) => v,
        None => {
            entries.push(unit(into));
            entries.last_mut().expect("just pushed")
        }
    };
    words.retain(|w| !target.spellings.contains(w));
    target.spellings.extend(words);
    save(graph, &lists).await?;
    Ok(moved)
}

fn tree(t: &TypeDecl, own: &[VariantDecl]) -> Json {
    Json::Array(
        t.variants
            .iter()
            .map(|v| {
                let mine = find(own, &v.name).is_some_and(|o| o.display.is_some());
                let mut j = json!({
                    "name": v.name,
                    "label": v.display.clone().unwrap_or_else(|| v.name.clone()),
                    "spellings": v.spellings,
                    "yours": mine,
                });
                match &v.payload {
                    VariantPayload::Group { group } => {
                        j["choices"] = tree(group, own);
                        j["closed"] = json!(group.exhaustive);
                    }
                    VariantPayload::Unit => {}
                    _ => j["details"] = json!(true),
                }
                j
            })
            .collect(),
    )
}

/// `plugin`'s `type_name` as a person sees it: every choice, with its
/// label, spellings and the choices under it, and which are the user's own.
pub fn show(plugin: &PluginId, type_name: &str) -> Result<Json, WriteError> {
    let t = type_target(plugin, type_name)?;
    let lists = current();
    let alias = lists.uses.iter().find(|u| u.plugin == plugin.as_str()).map(|u| u.alias.clone());
    let root = t_root_name(plugin, type_name);
    let own: Vec<VariantDecl> = alias
        .and_then(|a| lists.extends.iter().find(|e| e.target == QualifiedName::qualified(a.clone(), root.clone())).map(|e| e.variants.clone()))
        .unwrap_or_default();
    Ok(json!({ "plugin": plugin, "type": type_name, "closed": t.exhaustive, "choices": tree(&t, &own) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_from_words_and_never_clash() {
        assert_eq!(name_from("Roman Catholic", |_| false), "RomanCatholic");
        assert_eq!(name_from("Église réformée", |_| false), "EgliseReformee");
        assert_eq!(name_from("1st Baptist", |_| false), "Choice1stBaptist");
        assert_eq!(name_from("Quaker", |n| n == "Quaker"), "Quaker2");
        assert_eq!(name_from("!!!", |_| false), "Choice");
    }

    #[test]
    fn choices_go_under_the_users_own_or_an_anchor() {
        let mut entries = Vec::new();
        place(&mut entries, None, unit("Atheist"));
        place(&mut entries, Some("Catholic"), unit("Latin"));
        place(&mut entries, Some("Latin"), unit("Sspx"));
        place(&mut entries, Some("Catholic"), unit("Byzantine"));
        assert_eq!(entries.len(), 2);
        let catholic = find(&entries, "Catholic").unwrap();
        let VariantPayload::Group { group } = &catholic.payload else { panic!() };
        assert_eq!(group.variants.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["Latin", "Byzantine"]);
        assert!(find(&entries, "Sspx").is_some());
        assert_eq!(remove(&mut entries, "Byzantine").unwrap().name, "Byzantine");
        assert!(find(&entries, "Byzantine").is_none());
    }

    #[test]
    fn a_group_inside_a_type_is_reached_through_its_root() {
        let sd = crate::write::search::tests::load_default();
        assert_eq!(group_path(&sd, "ReligionType"), ["Religion"]);
        assert!(group_path(&sd, "FactType").is_empty());
        assert_eq!(t_root_name(&sd, "ReligionType"), "FactValueType");
        let mut lists = Schema::default();
        place(entries_for(&mut lists, "sd", &sd, "ReligionType"), None, unit("RomanCatholic"));
        place(entries_for(&mut lists, "sd", &sd, "ReligionType"), None, unit("Methodist"));
        assert_eq!(lists.extends.len(), 1);
        assert_eq!(lists.extends[0].target, QualifiedName::qualified("sd", "FactValueType"));
        let top = &lists.extends[0].variants;
        assert_eq!(top.len(), 1);
        assert_eq!(top[0].name, "Religion");
        let VariantPayload::Group { group } = &top[0].payload else { panic!() };
        assert_eq!(group.variants.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["RomanCatholic", "Methodist"]);
        lists.uses.push(Use { alias: "sd".into(), plugin: sd.as_str().to_string(), range: "*".into() });
        let deps = stemma_scheme::Deps::new(LISTS, [(sd.as_str().to_string(), schema::published(&sd, 1).unwrap().ir.clone())].into_iter().collect());
        if let Err(e) = stemma_scheme::validate(&lists, &deps) {
            panic!("{:?}", e.iter().map(|e| e.message.clone()).collect::<Vec<_>>());
        }
        let mut root = schema::published(&sd, 1).unwrap().ir.types.iter().find(|t| t.name == "FactValueType").unwrap().clone();
        schema::merge_choices(&mut root, top);
        let religion = find(&root.variants, "Religion").unwrap();
        let VariantPayload::Group { group } = &religion.payload else { panic!() };
        assert!(group.variants.iter().any(|v| v.name == "RomanCatholic"));
    }
}
