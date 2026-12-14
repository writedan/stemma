/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

use crate::*;
use std::collections::BTreeMap;

const DEFAULT_SCHEMA: &str = include_str!("../../../plugins/stemma-default/schema.scheme");

fn errors(src: &str) -> Vec<SchemeError> {
    match check(src, &Deps::none()) {
        Ok(_) => Vec::new(),
        Err(e) => e,
    }
}

#[track_caller]
fn fails(src: &str, needle: &str) {
    let errs = errors(src);
    assert!(
        errs.iter().any(|e| e.message.contains(needle)),
        "expected an error containing {needle:?} for\n{src}\ngot: {errs:#?}"
    );
    for e in &errs {
        assert!(e.span.is_some(), "every error should point somewhere: {e:?}");
    }
}

#[track_caller]
fn passes(src: &str) -> Schema {
    check(src, &Deps::none()).unwrap_or_else(|e| panic!("{src}\n{e:#?}"))
}

const BASE: &str = r#"
    type Kind { A(default), B }
    edge Role { kind: KindType opt kind }
    entity Thing { id: host::uri identify generate("uuid") }
"#;

fn with_base(extra: &str) -> String {
    format!("{BASE}\n{extra}")
}

#[test]
fn the_default_schema_parses_and_validates() {
    let s = passes(DEFAULT_SCHEMA);
    assert_eq!(s.ir_version, 1);
    assert!(s.scalars.is_empty());
    let person = s.entities.iter().find(|e| e.name == "Person").unwrap();
    let events = person.fields.iter().find(|f| f.name == "events").unwrap();
    assert!(events.many && events.is_ref && events.optional);
    assert_eq!(events.via, Some(QualifiedName::local("EventRole")));
    let ident = s.entities.iter().find(|e| e.name == "Identifier").unwrap();
    let value = ident.fields.iter().find(|f| f.name == "value").unwrap();
    assert_eq!(value.target, QualifiedName::qualified("host", "uri"));
    assert_eq!(value.generate.as_deref(), Some("uuidUrn"));
    let account = s.entities.iter().find(|e| e.name == "OnlineAccount").unwrap();
    assert_eq!(account.fields[0].name, "serviceHomepage");
    let rel = s.entities.iter().find(|e| e.name == "Relationship").unwrap();
    assert_eq!(rel.fields[1].name, "type");
    assert_eq!(s.searches.len(), 5);
    let birth = &s.searches[0].keys[1];
    assert_eq!(birth.path[0].filter, Some(PathFilter { field: "type".into(), variant: "Birth".into() }));
    let fact = s.types.iter().find(|t| t.name == "FactType").unwrap();
    let VariantPayload::Group { group } = &fact.variants[0].payload else { panic!() };
    assert_eq!(group.name, "PersonalFactType");
    assert_eq!(fact.variants[0].display.as_deref(), Some("Personal Fact Type"));
    let mref = s.entities.iter().find(|e| e.name == "MediaReference").unwrap();
    assert_eq!(mref.fields[1].derive.as_ref().unwrap()[1].path_step(), "^Artifact.media");
}

#[test]
fn ir_round_trips_through_json() {
    let s = passes(DEFAULT_SCHEMA);
    let json = serde_json::to_string(&s).unwrap();
    assert!(json.contains("\"irVersion\":1"));
    let back: Schema = serde_json::from_str(&json).unwrap();
    assert_eq!(back, s);
}

#[test]
fn every_mistake_is_reported_at_once() {
    let errs = errors(
        "entity A { x: Nope, y: host::string opt identify }\n\
         entity B { z A }\n\
         scalar S\n\
         entity C { w: AlsoNope }",
    );
    assert!(errs.len() >= 4, "{errs:#?}");
    let src = "entity A {\n  x: Nope\n}";
    let e = &errors(src)[0];
    assert_eq!(e.span.unwrap().line_col(src), (2, 3));
    assert!(e.render(src).starts_with("2:3: "));
}

#[test]
fn names_are_camel_cased_and_underscores_reserved() {
    let s = passes("entity A { full_text: host::string opt, type: host::string opt, r#ref: host::string opt }");
    let names: Vec<_> = s.entities[0].fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["fullText", "type", "ref"]);
    fails("entity A { _id: host::string }", "starts with `_`");
}

#[test]
fn host_scalars_and_hints() {
    passes("entity A { a: host::string, b: host::date, c: host::blob, d: [host::int] opt }");
    fails("entity A { a: host::str }", "isn't one of the host's scalars");
    fails("entity A { a: string }", "did you mean `host::string`");
}

#[test]
fn identify_chains_must_end_at_a_scalar() {
    fails("entity A { b: B identify }\nentity B { a: A identify }", "goes round in a circle");
    fails("entity A { b: B identify }\nentity B { x: host::string opt }", "has no `identify` field");
}

#[test]
fn constructibility_is_checked_for_auto() {
    passes(&with_base("entity H { things: [Thing] identify auto }"));
    fails(&with_base("entity H { r: R auto }\nentity R { t: Thing ref }"), "is a reference, which can't be made up");
    fails(&with_base("entity H { r: R auto }\nentity R { s: host::string }"), "is a scalar with no `generate");
    passes(&with_base("entity H { r: R auto }\nentity R { k: KindType, inner: Thing }"));
    fails("type NoDefault { A, B }\nentity H { k: NoDefaultType auto }", "has no variant marked `default`");
    passes("type P { V = [x: Inner](default) }\nentity Inner { k: PType opt }\nentity H { p: PType auto }");
}

#[test]
fn qualified_names_resolve_through_dependencies() {
    let dep = passes("entity Person { id: host::uri identify generate(\"uuid\") }\nedge Link { }");
    let mut schemas = BTreeMap::new();
    schemas.insert("github.com/x/dep".to_string(), dep);
    let deps = Deps::new("github.com/x/me", schemas.clone());

    let ok = "use dep = \"github.com/x/dep\" ^1;\nentity Mine { owner: dep::Person ref, things: [dep::Person] opt }";
    let s = check(ok, &deps).unwrap();
    assert_eq!(s.uses[0], Use { alias: "dep".into(), plugin: "github.com/x/dep".into(), range: "^1".into() });

    let errs = check("use dep = \"github.com/x/dep\" ^1;\nentity Mine { owner: dep::Nobody ref }", &deps).unwrap_err();
    assert!(errs[0].message.contains("isn't declared by"), "{errs:?}");
    let errs = check("entity Mine { owner: dep::Person ref }", &deps).unwrap_err();
    assert!(errs[0].message.contains("isn't declared with `use dep"), "{errs:?}");
    let errs = check("use other = \"github.com/x/missing\" >=1.2, <2;\nentity Mine { o: other::P ref }", &deps).unwrap_err();
    assert!(errs[0].message.contains("isn't installed"), "{errs:?}");
    assert!(parse("use bad = \"x\" not-a-range;").is_err());
    assert!(parse("use host = \"x\" ^1;").is_err());
    assert!(parse("use l = \"local:me\" ^1;").is_err());
}

#[test]
fn dependency_cycles_are_refused() {
    let a = parse("use b = \"b\" ^1;\nentity A { id: host::uri identify }").unwrap();
    let mut schemas = BTreeMap::new();
    schemas.insert("a".to_string(), a);
    let errs = check("use a = \"a\" ^1;\nentity B { id: host::uri identify }", &Deps::new("b", schemas)).unwrap_err();
    assert!(errs.iter().any(|e| e.message.contains("go round in a circle")), "{errs:?}");
    let errs = check("use me = \"me\" ^1;", &Deps::new("me", BTreeMap::new())).unwrap_err();
    assert!(errs.iter().any(|e| e.message.contains("can't depend on itself")), "{errs:?}");
}

#[test]
fn search_paths() {
    let base = "type T { Birth, Death }\nentity P { id: host::uri identify, facts: [F] opt, r: Other opt ref, n: N opt }\n\
                entity F { type: TType, date: host::date opt }\nentity N { full: host::string opt }\n\
                entity Other { id: host::uri identify }";
    passes(&format!("{base}\nsearch P {{ birth: facts[type = Birth].date, name: n.full, kind: facts.type }}"));
    for (search, needle) in [
        ("search P { x: facts[type = Wedding].date }", "has no variant `Wedding`"),
        ("search P { x: n[full = Birth].full }", "isn't a list"),
        ("search P { x: r.id }", "only follow fields the entity owns"),
        ("search P { x: facts }", "must end at a scalar or a type field"),
        ("search P { x: nope }", "has no field `nope`"),
        ("search F { x: date }", "has no `identify` field"),
        ("search Missing { x: id }", "isn't an entity or container"),
        ("search P { x: id, x: id }", "two keys named `x`"),
    ] {
        fails(&format!("{base}\n{search}"), needle);
    }
}

#[test]
fn containers_parse_and_check() {
    let dep = passes(
        "entity Person { id: host::uri identify, names: [Name] opt, main: Name opt }\nentity Name { text: host::string opt }",
    );
    let mut schemas = BTreeMap::new();
    schemas.insert("github.com/writedan/stemma-default".to_string(), dep);
    let deps = Deps::new("local:mine", schemas);
    let src = r#"
        use stemma = "github.com/writedan/stemma-default" ^1;
        container MyPerson {
            gx: stemma::Person member,
            other: stemma::Person member opt,
            summary from gx,
            names: from gx.names,
            text: from gx.main.text,
            nickname: host::string opt
        }
        search MyPerson { nickname: nickname }
    "#;
    let s = check(src, &deps).unwrap();
    let c = &s.containers[0];
    assert_eq!(c.members.len(), 2);
    assert!(c.members[1].optional);
    assert_eq!(c.summary_from.as_deref(), Some("gx"));
    assert_eq!(c.fields[0].source, ContainerFieldSource::From { member: "gx".into(), path: vec!["names".into()] });

    let bad = |body: &str, needle: &str| {
        let src = format!("use stemma = \"github.com/writedan/stemma-default\" ^1;\ncontainer C {{ gx: stemma::Person member, {body} }}");
        let errs = check(&src, &deps).unwrap_err();
        assert!(errs.iter().any(|e| e.message.contains(needle)), "{body}: {errs:?}");
    };
    bad("summary from nope", "doesn't name a member");
    bad("a: from gx.names.text", "every step before the last must be a single");
    bad("a: from gx.names, b: from gx.names", "another field already maps");
    bad("a: from nobody.names", "isn't a member");
    bad("gx: host::string", "uses the name `gx` twice");
    let errs = check(
        "use stemma = \"github.com/writedan/stemma-default\" ^1;\ncontainer C { gx: stemma::Person member, n: from gx.names }\nsearch C { n: n }",
        &deps,
    )
    .unwrap_err();
    assert!(errs.iter().any(|e| e.message.contains("only name one of the container's own fields")), "{errs:?}");
}

#[test]
fn metadata_changes_keep_the_structural_hash() {
    let a = passes("/// A thing.\nentity A (display = \"A\") { x: host::string opt }");
    let b = passes("/// Something else entirely.\nentity A (display = \"Eh\") { /// x\n x: host::string opt (display = \"Ex\") }");
    let c = passes("entity A { x: host::string }");
    assert_eq!(structural_hash(&a), structural_hash(&b));
    assert_ne!(structural_hash(&a), structural_hash(&c));
    match diff(&a, &b) {
        SchemaDiff::MetadataOnly(changes) => {
            assert!(changes.iter().any(|c| c.path == "entities.0.display" && c.new.as_deref() == Some("Eh")));
            assert!(changes.iter().any(|c| c.path == "entities.0.fields.0.display"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(diff(&a, &a), SchemaDiff::Unchanged);
    assert_eq!(diff(&a, &c), SchemaDiff::Structural);
    assert_eq!(structural_hash(&passes(DEFAULT_SCHEMA)), structural_hash(&passes(DEFAULT_SCHEMA)));
}

/// Every panic the old `scheme!` generator could raise is now a
/// `SchemeError`. Each entry is a schema that used to panic and part of the
/// message it now gets instead.
#[test]
fn former_panics_are_errors() {
    let cases: &[(&str, &str)] = &[
        ("entity A { x: Thing opt derive() }", "names no hops"),
        ("entity A { x: Thing opt derive(inverse) }", "an `inverse` with nothing after it"),
        ("entity A { x: Thing opt derive(1) }", "is malformed"),
        ("entity A { x: Thing opt derive(inverse Thing) }", "must be written `inverse Entity.field`"),
        ("entity A { x: Thing opt derive(a.b) }", "must be a bare field name"),
        ("entity A { x: Thing ref within Thing }", "is malformed"),
        ("entity A { x Thing }", "is missing its `:`"),
        ("entity A { x: }", "is missing its type"),
        ("entity A { x: [Thing opt }", "missing its closing `]`"),
        ("entity A { x: Thing ref within A.y within A.y, y: [Thing] }", "more than one `within`"),
        ("entity A { x: Thing ref within }", "missing its `Owner.list` path"),
        ("entity A { x: Thing via }", "missing the edge it names"),
        ("entity A { x: host::string generate \"uuid\" }", "needs a generator name in brackets"),
        ("entity A { x: host::string generate() }", "is missing a generator name"),
        ("entity A { x: host::string generate(\"uuid\" }", "missing its closing `)`"),
        ("entity A { t: Thing, x: Thing opt derive(t) derive(t) }", "more than one `derive(...)`"),
        ("entity A { x: Thing opt derive t }", "needs a path in brackets"),
        ("entity A { x: Thing inherit }", "no longer part of the grammar"),
        ("entity A { x: Thing bogus }", "unrecognised modifier `bogus`"),
        ("entity A { x: host::string identify opt }", "marks `identify` and `opt` together"),
        ("entity A { x: Thing within A.y, y: [Thing] }", "marks `within` without `ref`"),
        ("entity A { t: Thing, x: Thing derive(t) }", "must be `opt`"),
        ("entity A { t: Thing, x: Thing opt ref derive(t) }", "may not also be marked"),
        ("type T { V = [a b] }", "malformed field"),
        ("type T { V = [a: host::int, host::int] }", "mixes named and unnamed fields"),
        ("type T { A(default), B(default) }", "are all marked `default`"),
        ("scalar S \"x\"", "needs `= \"format\"`"),
        ("scalar S =", "is missing its format string"),
        ("edge E { a: KindType opt kind, b: KindType opt kind }", "more than one field `kind`"),
        ("entity E { a: KindType opt kind }", "only makes sense on an edge"),
        ("entity E { a: host::uri identify, b: host::uri identify }", "more than one field `identify`"),
        ("trigger T via", "missing the edge named by `via`"),
        ("trigger T on", "missing the entity named by `on`"),
        ("trigger T on Thing to x", "needs `from <field>`"),
        ("trigger T on Thing from", "missing the field named by `from`"),
        ("trigger T on Thing from a", "needs `to <field>`"),
        ("trigger T on Thing from a to", "missing the field named by `to`"),
        ("trigger T on Thing from a to b (colour = Red)", "unrecognised setting `colour`"),
        ("trigger T beside Thing", "needs either `via <edge>` or `on"),
        ("widget W {}", "expected `use`, `scalar`, `entity`"),
        ("entity A { x: Nope }", "does not resolve to any declared scalar, entity, edge, or type"),
        ("entity A { x: host::string auto }", "is a scalar; a scalar field generates itself"),
        ("entity A { x: B auto }\nentity B { s: host::string }", "can't actually be generated automatically"),
        ("entity A { x: Thing opt derive(inverse Nope.x) }", "which is not a declared entity or edge"),
        ("entity A { x: A opt derive(inverse Thing.nope) }", "which is not a declared field"),
        ("entity A { r: [Thing ref] via Role opt, x: Thing opt derive(r) }", "goes through a `via` or derived field"),
        ("entity A { t: Thing, x: A opt derive(t, inverse B.y) }\nentity B { y: A }", "does not connect"),
        ("entity A { k: KindType, x: Thing opt derive(k, z) }", "tries to walk a field of something that is not an entity"),
        ("entity A { x: Thing opt derive(nope) }", "is not a field of `A`"),
        ("entity A { t: Thing, x: A opt derive(t) }", "but its derive path ends at `Thing`"),
        ("entity A { x: host::string ref within A.y, y: [host::string] }", "marks `ref`, but `host::string` is a scalar"),
        ("entity A { s: [Thing ref] via Role opt, x: Thing ref within s.y }", "is a `via` or derived field; `within`'s scope"),
        ("entity A { s: KindType, x: Thing ref within s.y }", "which is not a declared entity; `within`'s scope"),
        ("entity A { x: Thing ref within nobody.y }", "is neither a field of `A` nor a declared entity"),
        ("entity A { x: Thing ref within A.nope }", "`A.nope`, which is not a declared field"),
        ("entity A { y: [Thing ref] via Role opt, x: Thing ref within A.y }", "must restrict membership in a plain, stored list"),
        ("entity A { y: Thing, x: Thing ref within A.y }", "which is not a list"),
        ("entity A { y: [A] opt, x: Thing ref within A.y }", "the two must match"),
        ("edge E2 { k: Thing opt kind }", "must name a declared `type`"),
        ("entity A { x: Thing generate(\"uuid\") }", "marks `generate(\"uuid\")`, but `Thing` is not a scalar"),
        ("entity A { x: host::string ref }", "marks `ref`, but `host::string` is a scalar"),
        ("entity A { x: host::string via Role }", "uses `via`, but `host::string` does not resolve"),
        ("type T { V = [value: host::int ref] }", "variant `V`'s field `value` marks `ref`"),
        ("type T { V = [host::int ref] }", "variant `V`'s field `0` marks `ref`"),
        ("entity A { s: [host::string] via Role opt }\ntrigger T via Role", "endpoints must be declared entities or types"),
        ("entity A { a: [Thing] via Role opt, b: [Thing] via Role opt }", "may only ever be reached through one field"),
        ("entity A { a: [Thing] via Role opt }\ntrigger T1 via Role\ntrigger T2 via Role", "an edge may only carry one trigger"),
        ("trigger T via Role", "no field anywhere uses `via Role`"),
        ("entity A { a: Thing, b: Thing }\ntrigger T1 on A from a to b\ntrigger T2 on A from a to b", "that pair may only carry one trigger"),
        ("trigger T on Nobody from a to b", "which is not a declared entity or edge"),
        ("entity A { a: Thing, b: Thing }\ntrigger T on A from nope to b", "`A.nope`, which is not a declared field"),
        ("entity A { a: Thing, b: Thing }\ntrigger T on A from a to nope", "`A.nope`, which is not a declared field"),
        ("entity A { a: [Thing] via Role opt, b: Thing }\ntrigger T on A from a to b", "names a `via` field"),
        ("entity A { a: Thing, b: Thing }\ntrigger T on A from a to b (kind = Thing)", "which is not a declared `type`"),
        ("entity A { a: Thing via Thing }", "was not declared with `edge`"),
    ];
    for (src, needle) in cases {
        fails(&with_base(src), needle);
    }
}
#[test]
fn extensions_add_choices_and_respect_closed_lists() {
    let dep = passes(
        "type Religion { Christian { Catholic, Orthodox }, Jewish, Other = [text: host::string] }\ntype Region (exhaustive = true) { Page, Line }\nentity P { id: host::uri identify }",
    );
    let mut schemas = BTreeMap::new();
    schemas.insert("github.com/x/base".to_string(), dep);
    let src = r#"
        use base = "github.com/x/base" ^1;
        extend base::ReligionType {
            Christian { Catholic { Latin (display = "Latin Rite") { SSPX } }, Anglican },
            Jewish (spellings = "Jew|Hebrew"),
            Atheist
        }
    "#;
    let s = check(src, &Deps::new("local:mine", schemas.clone())).unwrap();
    assert_eq!(s.extends.len(), 1);
    assert_eq!(s.extends[0].variants[1].spellings, ["Jew", "Hebrew"]);
    let bare = check("use base = \"github.com/x/base\" ^1;", &Deps::new("local:mine", schemas.clone())).unwrap();
    assert_eq!(structural_hash(&s), structural_hash(&bare), "extensions never make a new scheme");
    assert!(matches!(diff(&bare, &s), SchemaDiff::MetadataOnly(_)));

    let user = |body: &str| check(&format!("use base = \"github.com/x/base\" ^1;\nextend {body}"), &Deps::new("local:mine", schemas.clone()));
    let plugin = |body: &str| check(&format!("use base = \"github.com/x/base\" ^1;\nextend {body}"), &Deps::new("github.com/x/plugin", schemas.clone()));
    let msg = |r: Result<Schema, Vec<SchemeError>>| r.unwrap_err().iter().map(|e| e.message.clone()).collect::<Vec<_>>().join("; ");
    assert!(msg(user("base::RegionType { Column }")).contains("closed list"));
    plugin("base::RegionType { Column }").unwrap();
    user("base::ReligionType { Jewish { Reform, Orthodox } }").unwrap_err();
    user("base::ReligionType { Jewish { Reform } }").unwrap();
    assert!(msg(user("base::RegionType { Page { Recto } }")).contains("closed list"));
    assert!(msg(user("base::ReligionType { Quaker, Quaker }")).contains("named twice"));
    assert!(msg(user("base::ReligionType { Odd = [x: host::int] }")).contains("can't carry details"));
    assert!(msg(user("base::ReligionType { Other { Pagan } }")).contains("with details"));
    assert!(msg(user("base::P { X }")).contains("isn't a type"));
}

#[test]
fn a_choice_may_leave_its_details_out() {
    let s = parse("type Fact { Served = [value: host::string opt], Born = [value: host::string] }").unwrap();
    let VariantPayload::Struct { fields } = &s.types[0].variants[0].payload else { panic!() };
    assert!(fields[0].optional);
    let VariantPayload::Struct { fields } = &s.types[0].variants[1].payload else { panic!() };
    assert!(!fields[0].optional);
    let plain = parse("type Fact { Born = [value: host::string] }").unwrap();
    assert!(!serde_json::to_string(&plain).unwrap().contains("optional"), "schemas without `opt` hash as before");
}
