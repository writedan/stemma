/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Whole-schema rules: everything the old generator checked, now across
//! dependencies, plus constructibility, identify chains, search paths,
//! containers and dependency cycles.
//!
//! A name is resolved in the schema it was written in: an unqualified name
//! means that schema's own entity, edge, type or scalar (in that order); a
//! qualified one goes through that schema's own `use` aliases. So walking
//! into a dependency's entity switches to resolving names the way the
//! dependency does.

use crate::ir::*;
use crate::{Loc, SchemeError};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The schemas a schema may refer to, by plugin ID. Include every schema
/// that might be reached, not just direct dependencies: a dependency's own
/// fields resolve through *its* dependencies.
#[derive(Debug, Clone, Default)]
pub struct Deps {
    /// The ID of the plugin being validated, if known, for cycle checks.
    pub own_id: Option<String>,
    pub schemas: BTreeMap<String, Schema>,
}

impl Deps {
    pub fn none() -> Self {
        Self::default()
    }

    pub fn new(own_id: impl Into<String>, schemas: BTreeMap<String, Schema>) -> Self {
        Self { own_id: Some(own_id.into()), schemas }
    }
}

#[derive(Clone, Copy)]
struct Ctx<'a> {
    schema: &'a Schema,
    /// `None` for the schema being validated.
    id: Option<&'a str>,
}

#[derive(Clone, Copy)]
enum Target<'a> {
    Entity(Ctx<'a>, &'a EntityDecl),
    Type(Ctx<'a>, &'a TypeDecl),
    Scalar(Option<&'a str>, &'a str),
    Host(&'a str),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Key {
    plugin: String,
    kind: &'static str,
    name: String,
}

impl Target<'_> {
    fn key(&self) -> Key {
        let p = |id: Option<&str>| id.unwrap_or("").to_string();
        match self {
            Target::Entity(c, e) => Key { plugin: p(c.id), kind: "entity", name: e.name.clone() },
            Target::Type(c, t) => Key { plugin: p(c.id), kind: "type", name: t.name.clone() },
            Target::Scalar(id, n) => Key { plugin: p(*id), kind: "scalar", name: n.to_string() },
            Target::Host(n) => Key { plugin: HOST_NS.into(), kind: "scalar", name: n.to_string() },
        }
    }

    fn is_scalar(&self) -> bool {
        matches!(self, Target::Scalar(..) | Target::Host(_))
    }

    fn describe(&self) -> String {
        match self {
            Target::Entity(_, e) => e.name.clone(),
            Target::Type(_, t) => t.name.clone(),
            Target::Scalar(_, n) => n.to_string(),
            Target::Host(n) => format!("host::{n}"),
        }
    }
}

fn all_types(schema: &Schema) -> Vec<&TypeDecl> {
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

/// Every leaf variant name under `t`, groups included.
fn variant_names(t: &TypeDecl, out: &mut BTreeSet<String>) {
    for v in &t.variants {
        out.insert(v.name.clone());
        if let VariantPayload::Group { group } = &v.payload {
            variant_names(group, out);
        }
    }
}

struct V<'a> {
    own: &'a Schema,
    deps: &'a Deps,
    errors: Vec<SchemeError>,
}

impl<'a> V<'a> {
    fn own_ctx(&self) -> Ctx<'a> {
        Ctx { schema: self.own, id: None }
    }

    fn err(&mut self, loc: Loc, message: impl Into<String>) {
        self.errors.push(SchemeError::about(message, loc));
    }

    fn resolve(&self, ctx: Ctx<'a>, qn: &QualifiedName) -> Result<Target<'a>, String> {
        match qn.ns.as_deref() {
            None => {
                if let Some(e) = ctx.schema.entities.iter().find(|e| e.name == qn.name) {
                    return Ok(Target::Entity(ctx, e));
                }
                if let Some(t) = all_types(ctx.schema).into_iter().find(|t| t.name == qn.name) {
                    return Ok(Target::Type(ctx, t));
                }
                if let Some(s) = ctx.schema.scalars.iter().find(|s| s.name == qn.name) {
                    return Ok(Target::Scalar(ctx.id, &s.name));
                }
                let hint = if HOST_SCALARS.contains(&qn.name.as_str()) {
                    format!(" (did you mean `host::{}`?)", qn.name)
                } else {
                    String::new()
                };
                Err(format!("`{qn}` does not resolve to any declared scalar, entity, edge, or type{hint}"))
            }
            Some(HOST_NS) => HOST_SCALARS
                .iter()
                .find(|s| **s == qn.name)
                .map(|s| Target::Host(s))
                .ok_or_else(|| format!("`{qn}` isn't one of the host's scalars ({})", HOST_SCALARS.join(", "))),
            Some(alias) => {
                let u = ctx
                    .schema
                    .uses
                    .iter()
                    .find(|u| u.alias == alias)
                    .ok_or_else(|| format!("`{alias}` in `{qn}` isn't declared with `use {alias} = ...`"))?;
                let (id, schema) = self
                    .deps
                    .schemas
                    .get_key_value(&u.plugin)
                    .ok_or_else(|| format!("`{qn}` needs the plugin `{}`, which isn't installed", u.plugin))?;
                let dep = Ctx { schema, id: Some(id.as_str()) };
                self.resolve(dep, &QualifiedName::local(qn.name.clone()))
                    .map_err(|_| format!("`{qn}` isn't declared by `{}`", u.plugin))
            }
        }
    }

    // ---- uses and names --------------------------------------------------

    fn uses(&mut self) {
        let mut aliases = BTreeSet::new();
        let mut plugins = BTreeSet::new();
        for u in &self.own.uses {
            let loc = Loc::Use(u.alias.clone());
            if !aliases.insert(u.alias.clone()) {
                self.err(loc.clone(), format!("`use {}` appears more than once", u.alias));
            }
            if !plugins.insert(u.plugin.clone()) {
                self.err(loc.clone(), format!("`{}` is used under more than one alias", u.plugin));
            }
            if self.deps.own_id.as_deref() == Some(u.plugin.as_str()) {
                self.err(loc, format!("a plugin can't depend on itself (`{}`)", u.plugin));
            }
        }
    }

    fn names(&mut self) {
        let mut seen: HashMap<String, &'static str> = HashMap::new();
        let mut decls: Vec<(String, &'static str, Loc)> = Vec::new();
        for s in &self.own.scalars {
            decls.push((s.name.clone(), "scalar", Loc::Scalar(s.name.clone())));
        }
        for t in all_types(self.own) {
            decls.push((t.name.clone(), "type", Loc::Type(t.name.clone())));
        }
        for e in &self.own.entities {
            decls.push((e.name.clone(), "entity", Loc::Entity(e.name.clone())));
        }
        for c in &self.own.containers {
            decls.push((c.name.clone(), "container", Loc::Container(c.name.clone())));
        }
        for (name, kind, loc) in decls {
            if let Some(prev) = seen.insert(name.clone(), kind) {
                self.err(loc, format!("`{name}` is declared twice (as a {prev} and as a {kind})"));
            }
        }
    }

    // ---- entities --------------------------------------------------------

    fn entities(&mut self) {
        let ctx = self.own_ctx();
        let mut via_usage: HashMap<Key, (String, String)> = HashMap::new();
        for e in &self.own.entities {
            for f in &e.fields {
                let loc = Loc::Field(e.name.clone(), f.name.clone());
                let target = match self.resolve(ctx, &f.target) {
                    Ok(t) => t,
                    Err(m) => {
                        self.err(loc, m);
                        continue;
                    }
                };
                if f.kind && !matches!(target, Target::Type(..)) {
                    self.err(loc.clone(), format!("`{}`'s `kind` field `{}` must name a declared `type`, not `{}`", e.name, f.name, f.target));
                }
                if let Some(g) = &f.generate {
                    if !target.is_scalar() {
                        self.err(loc.clone(), format!("`{}`'s field `{}` marks `generate(\"{g}\")`, but `{}` is not a scalar", e.name, f.name, f.target));
                    }
                }
                if f.is_ref && target.is_scalar() {
                    self.err(loc.clone(), format!(
                        "`{}`'s field `{}` marks `ref`, but `{}` is a scalar; `ref` only makes sense on a field targeting a declared entity, since a scalar has no identity to look up by",
                        e.name, f.name, f.target
                    ));
                }
                if let Some(edge) = &f.via {
                    if target.is_scalar() {
                        self.err(loc.clone(), format!("`{}`'s field `{}` uses `via`, but `{}` does not resolve to a declared entity or type", e.name, f.name, f.target));
                    }
                    match self.resolve(ctx, edge) {
                        Ok(t @ Target::Entity(_, ed)) if ed.is_edge => {
                            if let Some((po, pf)) = via_usage.insert(t.key(), (e.name.clone(), f.name.clone())) {
                                self.err(loc.clone(), format!(
                                    "edge `{edge}` is used as a `via` target by both `{po}.{pf}` and `{}.{}`; an edge may only ever be reached through one field",
                                    e.name, f.name
                                ));
                            }
                        }
                        Ok(_) => self.err(loc.clone(), format!("`{}.{}` uses `via {edge}`, but `{edge}` was not declared with `edge`", e.name, f.name)),
                        Err(m) => self.err(loc.clone(), m),
                    }
                }
                if f.auto {
                    if target.is_scalar() {
                        self.err(loc.clone(), format!(
                            "`{}.{}` marks `auto`, but `{}` is a scalar; a scalar field generates itself by way of `generate(...)` instead, and `auto` only applies to a field targeting a declared entity or type",
                            e.name, f.name, f.target
                        ));
                    } else if f.via.is_some() {
                        self.err(loc.clone(), format!(
                            "`{}.{}` marks `auto` together with `via`; there's no way to build the target of an edge with no data",
                            e.name, f.name
                        ));
                    } else if let Err(reason) = self.constructible(target, &mut BTreeSet::new()) {
                        self.err(loc.clone(), format!("`{}.{}` marks `auto`, but can't actually be generated automatically: {reason}", e.name, f.name));
                    }
                }
                if let Some(hops) = &f.derive {
                    self.derive(ctx, e, f, hops, target);
                }
                if let Some(w) = &f.within {
                    self.within(ctx, e, f, w, target);
                }
            }
            if e.fields.iter().any(|f| f.identify) {
                if let Err(m) = self.identify_chain(Target::Entity(ctx, e)) {
                    self.err(Loc::Entity(e.name.clone()), m);
                }
            }
        }
    }

    /// Can `target` be built with nothing supplied by the caller?
    fn constructible(&self, target: Target<'a>, seen: &mut BTreeSet<Key>) -> Result<(), String> {
        match target {
            Target::Scalar(..) | Target::Host(_) => Err(format!("`{}` is a scalar with no `generate(...)`", target.describe())),
            Target::Entity(ctx, e) => {
                if !seen.insert(target.key()) {
                    return Ok(());
                }
                for f in &e.fields {
                    if f.optional || f.derive.is_some() || f.auto {
                        continue;
                    }
                    let ft = self.resolve(ctx, &f.target)?;
                    if ft.is_scalar() {
                        if f.generate.is_none() {
                            return Err(format!("entity `{}`'s required field `{}` is a scalar with no `generate(...)`", e.name, f.name));
                        }
                        continue;
                    }
                    if f.is_ref || f.via.is_some() {
                        return Err(format!("entity `{}`'s required field `{}` is a reference, which can't be made up", e.name, f.name));
                    }
                    self.constructible(ft, seen)
                        .map_err(|r| format!("entity `{}`'s required field `{}` can't be auto-filled: {r}", e.name, f.name))?;
                }
                Ok(())
            }
            Target::Type(ctx, t) => {
                if !seen.insert(target.key()) {
                    return Ok(());
                }
                let d = t
                    .variants
                    .iter()
                    .find(|v| v.default)
                    .ok_or_else(|| format!("type `{}` has no variant marked `default`", t.name))?;
                match &d.payload {
                    VariantPayload::Unit => Ok(()),
                    VariantPayload::Group { group } => self.constructible(Target::Type(ctx, group), seen),
                    VariantPayload::Struct { fields } | VariantPayload::Tuple { fields } => {
                        for vf in fields {
                            if vf.is_ref {
                                return Err(format!("type `{}`'s default variant's field `{}` is a reference", t.name, vf.name));
                            }
                            let ft = self.resolve(ctx, &vf.target)?;
                            self.constructible(ft, seen).map_err(|r| {
                                format!("type `{}`'s default variant's field `{}` can't be auto-filled: {r}", t.name, vf.name)
                            })?;
                        }
                        Ok(())
                    }
                }
            }
        }
    }

    /// The `identify` chain from `start` must reach a scalar without going
    /// round in a circle.
    fn identify_chain(&self, start: Target<'a>) -> Result<(), String> {
        let mut seen = BTreeSet::new();
        let mut current = start;
        loop {
            let Target::Entity(ctx, e) = current else {
                return Err(format!("the `identify` chain reaches `{}`, which is a type and can't hold an identity", current.describe()));
            };
            if !seen.insert(current.key()) {
                return Err(format!("the `identify` chain through `{}` goes round in a circle", e.name));
            }
            let Some(f) = e.fields.iter().find(|f| f.identify) else {
                return Err(format!("the `identify` chain reaches `{}`, which has no `identify` field", e.name));
            };
            let t = self.resolve(ctx, &f.target)?;
            if t.is_scalar() {
                return Ok(());
            }
            current = t;
        }
    }

    fn derive(&mut self, ctx: Ctx<'a>, e: &EntityDecl, f: &FieldDecl, hops: &[DeriveHop], declared: Target<'a>) {
        let loc = Loc::Field(e.name.clone(), f.name.clone());
        let mut current = Target::Entity(ctx, e);
        for hop in hops {
            let desc = hop.path_step();
            if hop.inverse {
                let qn = hop.entity.as_ref().expect("inverse hops are qualified");
                let owner = match self.resolve(ctx, qn) {
                    Ok(t @ Target::Entity(..)) => t,
                    _ => {
                        self.err(loc, format!("`{}.{}`'s derive hop `{desc}` names `{qn}`, which is not a declared entity or edge", e.name, f.name));
                        return;
                    }
                };
                let Target::Entity(octx, oe) = owner else { unreachable!() };
                let Some(fd) = oe.fields.iter().find(|x| x.name == hop.field) else {
                    self.err(loc, format!("`{}.{}`'s derive hop `{desc}` names `{qn}.{}`, which is not a declared field", e.name, f.name, hop.field));
                    return;
                };
                if fd.via.is_some() || fd.derive.is_some() {
                    self.err(loc, format!("`{}.{}`'s derive hop `{desc}` goes through a `via` or derived field; only plain fields may be walked", e.name, f.name));
                    return;
                }
                match self.resolve(octx, &fd.target) {
                    Ok(t) if t.key() == current.key() => {}
                    Ok(t) => {
                        self.err(loc, format!(
                            "`{}.{}`'s derive hop `{desc}` does not connect: `{qn}.{}` targets `{}`, but the path has reached `{}`",
                            e.name, f.name, hop.field, t.describe(), current.describe()
                        ));
                        return;
                    }
                    Err(m) => {
                        self.err(loc, m);
                        return;
                    }
                }
                current = owner;
            } else {
                let Target::Entity(hctx, he) = current else {
                    self.err(loc, format!("`{}.{}`'s derive hop `{desc}` tries to walk a field of something that is not an entity", e.name, f.name));
                    return;
                };
                let Some(fd) = he.fields.iter().find(|x| x.name == hop.field) else {
                    self.err(loc, format!("`{}.{}`'s derive hop `{desc}` is not a field of `{}`", e.name, f.name, he.name));
                    return;
                };
                if fd.via.is_some() || fd.derive.is_some() {
                    self.err(loc, format!("`{}.{}`'s derive hop `{desc}` goes through a `via` or derived field; only plain fields may be walked", e.name, f.name));
                    return;
                }
                match self.resolve(hctx, &fd.target) {
                    Ok(t) => current = t,
                    Err(m) => {
                        self.err(loc, m);
                        return;
                    }
                }
            }
        }
        if current.key() != declared.key() {
            self.err(loc, format!("`{}.{}` is declared as `{}`, but its derive path ends at `{}`", e.name, f.name, f.target, current.describe()));
        }
    }

    fn within(&mut self, ctx: Ctx<'a>, e: &EntityDecl, f: &FieldDecl, w: &Within, declared: Target<'a>) {
        let loc = Loc::Field(e.name.clone(), f.name.clone());
        let at = format!("`{}.{}`'s `within {}.{}`", e.name, f.name, w.scope, w.list);
        if declared.is_scalar() {
            return;
        }
        let owner = if let Some(sib) = e.fields.iter().find(|s| s.name == w.scope) {
            if sib.via.is_some() || sib.derive.is_some() {
                self.err(loc, format!("{at} names the sibling field `{}`, but it is a `via` or derived field; `within`'s scope must be a plain field", sib.name));
                return;
            }
            match self.resolve(ctx, &sib.target) {
                Ok(t @ Target::Entity(..)) => t,
                _ => {
                    self.err(loc, format!("{at} names the sibling field `{}`, but it targets `{}`, which is not a declared entity; `within`'s scope must resolve to one", sib.name, sib.target));
                    return;
                }
            }
        } else {
            match self.resolve(ctx, &QualifiedName::local(w.scope.clone())) {
                Ok(t @ Target::Entity(..)) => t,
                _ => {
                    self.err(loc, format!("{at} names `{}`, which is neither a field of `{}` nor a declared entity", w.scope, e.name));
                    return;
                }
            }
        };
        let Target::Entity(octx, oe) = owner else { unreachable!() };
        let Some(lf) = oe.fields.iter().find(|x| x.name == w.list) else {
            self.err(loc, format!("{at} names `{}.{}`, which is not a declared field", oe.name, w.list));
            return;
        };
        if lf.via.is_some() || lf.derive.is_some() {
            self.err(loc, format!("{at} names `{}.{}`, but it is a `via` or derived field; `within` must restrict membership in a plain, stored list", oe.name, lf.name));
            return;
        }
        if !lf.many {
            self.err(loc, format!("{at} names `{}.{}`, which is not a list (`[{}]`); `within` restricts membership in a list field", oe.name, lf.name, lf.target));
            return;
        }
        match self.resolve(octx, &lf.target) {
            Ok(t) if t.key() == declared.key() => {}
            Ok(_) => self.err(loc, format!(
                "`{}.{}` is declared as `{}`, but {at} names `{}.{}`, whose own element type is `{}`; the two must match",
                e.name, f.name, f.target, oe.name, lf.name, lf.target
            )),
            Err(m) => self.err(loc, m),
        }
    }

    // ---- types -----------------------------------------------------------

    fn types(&mut self) {
        let ctx = self.own_ctx();
        for t in all_types(self.own) {
            let mut names = BTreeSet::new();
            for v in &t.variants {
                let loc = Loc::Variant(t.name.clone(), v.name.clone());
                if !names.insert(v.name.clone()) {
                    self.err(loc.clone(), format!("`{}` has two variants named `{}`", t.name, v.name));
                }
                if let VariantPayload::Struct { fields } | VariantPayload::Tuple { fields } = &v.payload {
                    for vf in fields {
                        match self.resolve(ctx, &vf.target) {
                            Ok(tg) if vf.is_ref && tg.is_scalar() => self.err(loc.clone(), format!(
                                "variant `{}`'s field `{}` marks `ref`, but `{}` is a scalar; `ref` only makes sense on a field targeting a declared entity, since a scalar has no identity to look up by",
                                v.name, vf.name, vf.target
                            )),
                            Ok(_) => {}
                            Err(m) => self.err(loc.clone(), m),
                        }
                    }
                }
            }
        }
    }

    // ---- triggers --------------------------------------------------------

    fn triggers(&mut self) {
        let ctx = self.own_ctx();
        let mut by_edge: HashMap<Key, String> = HashMap::new();
        let mut by_on: HashMap<(String, String, String), String> = HashMap::new();
        let mut labels = BTreeSet::new();
        for t in &self.own.triggers {
            let loc = Loc::Trigger(t.label().to_string());
            if !labels.insert(t.label().to_string()) {
                self.err(loc.clone(), format!("there are two triggers labelled `{}`", t.label()));
            }
            match t {
                TriggerDecl::Via { label, edge } => {
                    let et = match self.resolve(ctx, edge) {
                        Ok(et @ Target::Entity(_, e)) if e.is_edge => et,
                        Ok(_) => {
                            self.err(loc, format!("trigger `{label}` names `{edge}`, which was not declared with `edge`"));
                            continue;
                        }
                        Err(m) => {
                            self.err(loc, m);
                            continue;
                        }
                    };
                    if let Some(prev) = by_edge.insert(et.key(), label.clone()) {
                        self.err(loc.clone(), format!("both `{prev}` and `{label}` are defined as triggers for the edge `{edge}`; an edge may only carry one trigger"));
                    }
                    let owner = self.own.entities.iter().find_map(|e| {
                        e.fields.iter().find(|f| {
                            f.via.as_ref().is_some_and(|v| self.resolve(ctx, v).ok().map(|x| x.key()) == Some(et.key()))
                        }).map(|f| (e, f))
                    });
                    match owner {
                        None => self.err(loc, format!("trigger `{label}` names the edge `{edge}`, but no field anywhere uses `via {edge}`")),
                        Some((_, f)) => {
                            if let Ok(t) = self.resolve(ctx, &f.target) {
                                if t.is_scalar() {
                                    self.err(loc, format!("trigger `{label}`'s edge `{edge}` resolves to the scalar `{}`, but a trigger's endpoints must be declared entities or types", f.target));
                                }
                            }
                        }
                    }
                }
                TriggerDecl::On { label, entity, from, to, kind } => {
                    if let Some(prev) = by_on.insert((entity.clone(), from.clone(), to.clone()), label.clone()) {
                        self.err(loc.clone(), format!("both `{prev}` and `{label}` are defined as triggers for `{entity}.{from}`/`{to}`; that pair may only carry one trigger"));
                    }
                    let Some(owner) = self.own.entities.iter().find(|e| &e.name == entity) else {
                        self.err(loc, format!("trigger `{label}` names `{entity}`, which is not a declared entity or edge"));
                        continue;
                    };
                    for fname in [from, to] {
                        let Some(fd) = owner.fields.iter().find(|f| &f.name == fname) else {
                            self.err(loc.clone(), format!("trigger `{label}` names `{entity}.{fname}`, which is not a declared field"));
                            continue;
                        };
                        if fd.via.is_some() {
                            self.err(loc.clone(), format!(
                                "trigger `{label}` names a `via` field; an `on` trigger connects two direct references, not one mediated by an edge (use `trigger ... via ...` for that instead)"
                            ));
                            continue;
                        }
                        if let Ok(t) = self.resolve(ctx, &fd.target) {
                            if t.is_scalar() {
                                self.err(loc.clone(), format!("trigger `{label}`'s `{fname}` field resolves to the scalar `{}`, but a trigger's endpoints must be declared entities or types", fd.target));
                            }
                        }
                    }
                    if let Some(k) = kind {
                        if !matches!(self.resolve(ctx, k), Ok(Target::Type(..))) {
                            self.err(loc, format!("trigger `{label}`'s `kind` names `{k}`, which is not a declared `type`"));
                        }
                    }
                }
            }
        }
    }

    // ---- search ----------------------------------------------------------

    fn searches(&mut self) {
        let ctx = self.own_ctx();
        let mut seen = BTreeSet::new();
        for s in &self.own.searches {
            let loc = Loc::Search(s.entity.clone());
            if !seen.insert(s.entity.clone()) {
                self.err(loc.clone(), format!("`{}` has more than one `search` declaration", s.entity));
            }
            let mut names = BTreeSet::new();
            for k in &s.keys {
                if !names.insert(k.name.clone()) {
                    self.err(Loc::SearchKey(s.entity.clone(), k.name.clone()), format!("`search {}` has two keys named `{}`", s.entity, k.name));
                }
            }
            if let Some(c) = self.own.containers.iter().find(|c| c.name == s.entity) {
                for k in &s.keys {
                    let kloc = Loc::SearchKey(s.entity.clone(), k.name.clone());
                    let own = match k.path.as_slice() {
                        [hop] if hop.filter.is_none() => c.fields.iter().find(|f| {
                            f.name == hop.field && matches!(f.source, ContainerFieldSource::Own { .. })
                        }),
                        _ => None,
                    };
                    match own {
                        Some(ContainerField { source: ContainerFieldSource::Own { target, .. }, .. }) => {
                            match self.resolve(ctx, target) {
                                Ok(t) if t.is_scalar() || matches!(t, Target::Type(..)) => {}
                                Ok(_) => self.err(kloc, format!("search key `{}` must end at a scalar or a type field", k.name)),
                                Err(m) => self.err(kloc, m),
                            }
                        }
                        _ => self.err(kloc, format!(
                            "search key `{}` on the container `{}` may only name one of the container's own fields; its members' keys are searched automatically",
                            k.name, c.name
                        )),
                    }
                }
                continue;
            }
            let Some(e) = self.own.entities.iter().find(|e| e.name == s.entity) else {
                self.err(loc, format!("`search {}` names something that isn't an entity or container declared here", s.entity));
                continue;
            };
            if !e.fields.iter().any(|f| f.identify) {
                self.err(loc.clone(), format!("`{}` can't be searched because it has no `identify` field; only identifiable entities can be searched", e.name));
                continue;
            }
            for k in &s.keys {
                if let Err(m) = self.search_path(Target::Entity(ctx, e), &k.path) {
                    self.err(Loc::SearchKey(s.entity.clone(), k.name.clone()), format!("search key `{}`: {m}", k.name));
                }
            }
        }
    }

    fn search_path(&self, start: Target<'a>, path: &[PathHop]) -> Result<(), String> {
        let mut current = start;
        for (i, hop) in path.iter().enumerate() {
            let last = i + 1 == path.len();
            let Target::Entity(ctx, e) = current else {
                return Err(format!("`{}` goes past `{}`, which has no fields", hop.field, current.describe()));
            };
            let f = e
                .fields
                .iter()
                .find(|f| f.name == hop.field)
                .ok_or_else(|| format!("`{}` has no field `{}`", e.name, hop.field))?;
            if f.via.is_some() || f.derive.is_some() || f.is_ref {
                return Err(format!(
                    "`{}.{}` is a reference, a `via` field or a derived field; search paths only follow fields the entity owns",
                    e.name, f.name
                ));
            }
            let t = self.resolve(ctx, &f.target)?;
            if let Some(filter) = &hop.filter {
                if !f.many {
                    return Err(format!("`{}.{}[...]` filters a field that isn't a list", e.name, f.name));
                }
                let Target::Entity(tctx, te) = t else {
                    return Err(format!("`{}.{}[...]` filters items that aren't entities", e.name, f.name));
                };
                let ff = te
                    .fields
                    .iter()
                    .find(|x| x.name == filter.field)
                    .ok_or_else(|| format!("`{}` has no field `{}` to filter on", te.name, filter.field))?;
                let Ok(Target::Type(_, tt)) = self.resolve(tctx, &ff.target) else {
                    return Err(format!("`{}.{}` isn't a type field, so it can't be filtered by variant", te.name, ff.name));
                };
                let mut names = BTreeSet::new();
                variant_names(tt, &mut names);
                if !names.contains(&filter.variant) {
                    return Err(format!("`{}` has no variant `{}`", tt.name, filter.variant));
                }
            }
            if last {
                if !(t.is_scalar() || matches!(t, Target::Type(..))) {
                    return Err(format!("the path must end at a scalar or a type field, but `{}.{}` is an entity", e.name, f.name));
                }
            } else if !matches!(t, Target::Entity(..)) {
                return Err(format!("`{}.{}` isn't an entity, so the path can't go further", e.name, f.name));
            }
            current = t;
        }
        Ok(())
    }

    // ---- containers ------------------------------------------------------

    fn containers(&mut self) {
        let ctx = self.own_ctx();
        for c in &self.own.containers {
            let loc = Loc::Container(c.name.clone());
            if c.members.is_empty() {
                self.err(loc.clone(), format!("container `{}` has no members", c.name));
            }
            let mut names = BTreeSet::new();
            let mut members: HashMap<String, Target<'a>> = HashMap::new();
            for m in &c.members {
                let mloc = Loc::ContainerEntry(c.name.clone(), m.name.clone());
                if !names.insert(m.name.clone()) {
                    self.err(mloc.clone(), format!("container `{}` uses the name `{}` twice", c.name, m.name));
                }
                match self.resolve(ctx, &m.target) {
                    Ok(t @ Target::Entity(_, e)) if !e.is_edge => {
                        members.insert(m.name.clone(), t);
                    }
                    Ok(_) => self.err(mloc, format!("member `{}` must be an entity, not `{}`", m.name, m.target)),
                    Err(e) => self.err(mloc, e),
                }
            }
            if let Some(s) = &c.summary_from {
                if !c.members.iter().any(|m| &m.name == s) {
                    self.err(loc.clone(), format!("`summary from {s}` doesn't name a member of `{}`", c.name));
                }
            }
            let mut sources = BTreeSet::new();
            for f in &c.fields {
                let floc = Loc::ContainerEntry(c.name.clone(), f.name.clone());
                if !names.insert(f.name.clone()) {
                    self.err(floc.clone(), format!("container `{}` uses the name `{}` twice", c.name, f.name));
                }
                match &f.source {
                    ContainerFieldSource::Own { target, .. } => {
                        if let Err(m) = self.resolve(ctx, target) {
                            self.err(floc, m);
                        }
                    }
                    ContainerFieldSource::From { member, path } => {
                        if !sources.insert((member.clone(), path.clone())) {
                            self.err(floc.clone(), format!("`{}` maps `{member}.{}`, which another field already maps", f.name, path.join(".")));
                        }
                        let Some(mut current) = members.get(member).copied() else {
                            if !c.members.iter().any(|m| &m.name == member) {
                                self.err(floc, format!("`{}: from {member}...` names `{member}`, which isn't a member", f.name));
                            }
                            continue;
                        };
                        for (i, step) in path.iter().enumerate() {
                            let last = i + 1 == path.len();
                            let Target::Entity(ectx, e) = current else {
                                self.err(floc.clone(), format!("`{}`'s path goes past `{}`, which has no fields", f.name, current.describe()));
                                break;
                            };
                            let Some(fd) = e.fields.iter().find(|x| &x.name == step) else {
                                self.err(floc.clone(), format!("`{}` has no field `{step}`", e.name));
                                break;
                            };
                            if !last && (fd.many || fd.via.is_some() || fd.derive.is_some()) {
                                self.err(floc.clone(), format!(
                                    "`{}`'s path goes through `{}.{step}`, but every step before the last must be a single, plain field",
                                    f.name, e.name
                                ));
                                break;
                            }
                            match self.resolve(ectx, &fd.target) {
                                Ok(t) => current = t,
                                Err(m) => {
                                    self.err(floc.clone(), m);
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // ---- dependency cycles -----------------------------------------------

    fn cycles(&mut self) {
        let own = self.deps.own_id.clone().unwrap_or_default();
        let mut graph: BTreeMap<String, Vec<String>> = BTreeMap::new();
        graph.insert(own.clone(), self.own.uses.iter().map(|u| u.plugin.clone()).collect());
        for (id, s) in &self.deps.schemas {
            if id != &own {
                graph.insert(id.clone(), s.uses.iter().map(|u| u.plugin.clone()).collect());
            }
        }
        fn visit(
            node: &str,
            graph: &BTreeMap<String, Vec<String>>,
            stack: &mut Vec<String>,
            done: &mut BTreeSet<String>,
        ) -> Option<Vec<String>> {
            if let Some(i) = stack.iter().position(|s| s == node) {
                let mut cycle = stack[i..].to_vec();
                cycle.push(node.to_string());
                return Some(cycle);
            }
            if done.contains(node) {
                return None;
            }
            stack.push(node.to_string());
            for next in graph.get(node).into_iter().flatten() {
                if let Some(c) = visit(next, graph, stack, done) {
                    return Some(c);
                }
            }
            stack.pop();
            done.insert(node.to_string());
            None
        }
        if let Some(cycle) = visit(&own, &graph, &mut Vec::new(), &mut BTreeSet::new()) {
            let shown: Vec<String> = cycle
                .iter()
                .map(|c| if c.is_empty() { "this plugin".to_string() } else { c.clone() })
                .collect();
            let alias = self.own.uses.first().map(|u| u.alias.clone()).unwrap_or_default();
            self.err(Loc::Use(alias), format!("the dependencies go round in a circle: {}", shown.join(" -> ")));
        }
    }
}

/// Finds the choice or group called `name` anywhere in `t`.
pub fn find_choice<'a>(t: &'a TypeDecl, name: &str) -> Option<&'a VariantDecl> {
    for v in &t.variants {
        if v.name == name {
            return Some(v);
        }
        if let VariantPayload::Group { group } = &v.payload {
            if let Some(found) = find_choice(group, name) {
                return Some(found);
            }
        }
    }
    None
}

impl<'a> V<'a> {
    /// D52, D54: extensions add plain choices and groups; anything they
    /// name that the type already has is that choice; nobody but a plugin
    /// adds to a closed (`exhaustive`) list.
    fn extends(&mut self) {
        let by_user = self.deps.own_id.as_deref().is_some_and(|id| id.starts_with("local:"));
        for ext in &self.own.extends {
            let loc = Loc::Extend(ext.target.to_string());
            let root = match self.resolve(self.own_ctx(), &ext.target) {
                Ok(Target::Type(_, t)) => t,
                Ok(_) => {
                    self.err(loc, format!("`extend {}` names something that isn't a type", ext.target));
                    continue;
                }
                Err(m) => {
                    self.err(loc, m);
                    continue;
                }
            };
            let mut seen = BTreeSet::new();
            self.extension_level(&loc, root, root, &ext.variants, by_user, &mut seen);
        }
    }

    fn extension_level(&mut self, loc: &Loc, root: &TypeDecl, here: &TypeDecl, entries: &[VariantDecl], by_user: bool, seen: &mut BTreeSet<String>) {
        for e in entries {
            if let Some(existing) = find_choice(here, &e.name) {
                match (&e.payload, &existing.payload) {
                    (VariantPayload::Unit, _) => {}
                    (VariantPayload::Group { group }, VariantPayload::Group { group: base }) => {
                        self.extension_level(loc, root, base, &group.variants, by_user, seen);
                    }
                    (VariantPayload::Group { group }, VariantPayload::Unit) => {
                        if here.exhaustive && by_user {
                            self.err(loc.clone(), format!("`{}` is a closed list, so only a plugin can add choices under `{}`", here.name, e.name));
                        } else {
                            self.new_choices(loc, root, &group.variants, seen);
                        }
                    }
                    (VariantPayload::Group { .. }, _) => {
                        self.err(loc.clone(), format!("`{}` is a choice with details in `{}`, so nothing can go inside it", e.name, root.name));
                    }
                    _ => self.err(loc.clone(), format!("`{}` is already a choice of `{}`; an extension can only add spellings to it", e.name, root.name)),
                }
                continue;
            }
            if here.exhaustive && by_user {
                self.err(loc.clone(), format!("`{}` is a closed list, so only a plugin can add `{}` to it", here.name, e.name));
                continue;
            }
            self.new_choices(loc, root, std::slice::from_ref(e), seen);
        }
    }

    fn new_choices(&mut self, loc: &Loc, root: &TypeDecl, entries: &[VariantDecl], seen: &mut BTreeSet<String>) {
        for e in entries {
            if find_choice(root, &e.name).is_some() || !seen.insert(e.name.clone()) {
                self.err(loc.clone(), format!("`{}` is named twice in `{}`", e.name, root.name));
            }
            if e.default {
                self.err(loc.clone(), format!("an added choice can't be the default (`{}`)", e.name));
            }
            match &e.payload {
                VariantPayload::Unit => {}
                VariantPayload::Group { group } => self.new_choices(loc, root, &group.variants, seen),
                _ => self.err(loc.clone(), format!("an added choice can't carry details (`{}`); add a plain choice or a group", e.name)),
            }
        }
    }
}

/// Validates `schema` against `deps`. Every problem is reported.
pub fn validate(schema: &Schema, deps: &Deps) -> Result<(), Vec<SchemeError>> {
    let mut v = V { own: schema, deps, errors: Vec::new() };
    if schema.ir_version != IR_VERSION {
        v.errors.push(SchemeError {
            message: format!("this schema is IR version {}, but only version {IR_VERSION} is understood", schema.ir_version),
            span: None,
            loc: None,
        });
    }
    v.uses();
    v.names();
    v.types();
    v.entities();
    v.triggers();
    v.searches();
    v.containers();
    v.extends();
    v.cycles();
    if v.errors.is_empty() { Ok(()) } else { Err(v.errors) }
}