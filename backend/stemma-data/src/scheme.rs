/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

/// # Declarations
///
/// What follows is nothing more than a run of `scalar`, `type`, `entity`,
/// `edge`, and `trigger` declarations, given one after another.
///
/// ```ignore
/// scheme!("github.com/example/plugin";
///     scalar LanguageTag = "bcp47" (display = "Language Tag")
///
///     type EventRole {
///         Principal, Participant, Official, Witness
///     }
///
///     /// A person, organisation, or software acting on genealogical data.
///     entity Agent {
///         identifiers: [Identifier] identify,
///         name: String opt,
///     }
///
///     trigger PARTICIPANT_IN via EventRole
/// );
/// ```
///
/// Every declaration may be preceded by a doc comment (`///`), which is
/// thereby taken as its `description` (this, rather than the meta block
/// below, is the preferred manner of furnishing one), and, where the kind
/// of declaration allows one, by a trailing `(key = "value", flag, ...)`
/// block for whatever else wants saying (at present: `display`, a
/// human-facing label, on a `scalar`, an `entity`/`edge`, a `type`, or
/// one of its variants; the bare `exhaustive` flag or `default` flag on
/// a `type` or one of its variants; and `kind` on an `on`-form
/// `trigger`). Where a
/// `description` is set explicitly in such a block, it is to prevail
/// over any doc comment given on the same item.
///
/// # `scalar`
///
/// Declares a single leaf value type, in the form `scalar Name =
/// "format"`. A field naming `Name` is thereby resolved to a
/// `:SchemeScalar` node carrying that `format` string, which a client or
/// server may consult when it wants to validate or render the field's
/// value: a `"date"` scalar might be checked against a calendar, a
/// `"uri"` scalar against a URI grammar, and so on.
///
/// A scalar's `name` need bear no relation whatsoever to any Rust type.
/// Nothing here ever constructs a `Name` at the Rust level, or expects
/// one to exist; a scalar exists purely so that a field may be given a
/// format worth naming, and the choice of name is the schema author's
/// alone (`scalar Coordinates = "point"` is exactly as legitimate as
/// `scalar String = "string"`, and no more privileged for happening to
/// share a name with a real Rust type).
///
/// A scalar may carry an optional `(display = "...")` in its meta block,
/// giving a human-facing label distinct from its schema name, and, as
/// with any other declaration, a `///` doc comment furnishing its
/// `description`.
///
/// # `type`
///
/// Sets out a vocabulary of variants to be entered into the schema
/// graph. The body is a comma-separated list of variants, of which there
/// are three kinds:
///
/// - `Name`: a bare variant, carrying nothing.
/// - `Name = [field: TypeName, ...]`: a struct-style variant, bearing
///   named fields.
/// - `Name = [TypeName, ...]`: a tuple-style variant, bearing one or
///   more unnamed fields, taken in order.
/// - `Name { ... }`: a group variant, a nested vocabulary entered into
///   the schema graph as a child type (and this recursively, to whatever
///   depth is wanted).
///
/// Either payload-bearing form may mark any one of its fields `ref`,
/// written last, immediately before the field's own comma or the list's
/// closing `]` (`field: TypeName ref` or bare `TypeName ref`) — the very
/// same `ref` an entity/edge field carries (see `ref`, below, under
/// `entity` and `edge`), and, as there, a hard panic on a field
/// resolving to a scalar (`EducationEnrollment = [value: Group ref]`, in
/// the domain model, is the worked example).
///
/// A variant's field list is to be uniformly named or uniformly
/// positional; to mingle the two within one variant (`[a: A, B]`) is a
/// hard panic at generation time, there being no principled way of
/// telling whether the bare entry was meant as a name or a type.
///
/// A variant may carry its own doc comment or `(meta)` block, exactly as
/// a top-level declaration may. The block goes straight after the name
/// (`Primary(default)`) or, for a variant bearing a field list, may
/// instead follow that list (`Name = [value: T] (display = "...")`);
/// where both are given they are merged. This block may carry the bare
/// `default` flag, as in `Primary(default)`, marking that variant (or
/// group) as the one a consumer should fall back to when none is
/// otherwise given. This is recorded on the `HAS_TYPE` relationship
/// joining the variant to its parent, not on the variant's own node,
/// since a variant's "default-ness" is a property of its place *under
/// that particular parent*, not of the variant itself. At most one
/// child of a given parent may be marked `default`; marking two is a
/// hard panic at generation time. At most one field per `entity`/`edge`
/// may itself be marked `identify`, and identify markers are described
/// fully below, under `entity` and `edge`.
///
/// A `type` may also carry the bare `exhaustive` flag. Generation does
/// nothing further with it; no automatic catch-all variant is ever
/// inserted, exhaustive or not. It is recorded purely as a property on
/// the type's own `SchemeType` node, for whatever later consumes the
/// schema graph to act on (an API validator deciding whether to accept
/// an unrecognised variant name, say).
///
/// # `entity` and `edge`
///
/// Both describe a node of the schema graph, together with its fields,
/// and both are generated in exactly the same manner. `edge` exists
/// solely to say "this is here to annotate a connection between two
/// things, and is not meant to be looked up on its own account" (compare
/// `Relationship` against an `EventRole`-style edge in the domain model,
/// for the distinction this is meant to draw). Only an `edge` may name a
/// field `kind`, for the reason given below.
///
/// The body is a comma-separated list of `name: Type [modifiers]`
/// fields:
///
/// | DSL                          | Meaning                            |
/// |-------------------------------|-------------------------------------|
/// | `field: Type`                 | required, single-valued             |
/// | `field: Type opt`             | optional, single-valued              |
/// | `field: [Type]`               | required, multi-valued (non-empty)   |
/// | `field: [Type] opt`           | optional, multi-valued               |
/// | `field: Type via Edge`        | a reference to `Type`, mediated by `Edge` |
/// | `field: Type via Edge opt`    | as above, optional                  |
/// | `field: [Type] via Edge`      | a multi-valued reference via an edge |
/// | `field: [Type] via Edge opt`  | as above, optional                  |
/// | `field: Type ref`             | not owned: lookup-or-create a `Type` |
/// | `field: Type ref within Owner.list` | as above, restricted to members of `Owner.list` |
/// | `field: [Type ref]`           | not owned: a list of lookup-or-create `Type`s |
/// | `field: [Type ref] via Edge`  | as above, additionally mediated by `Edge` |
///
/// `Type` is always a single, bare name. There is no generic or tuple
/// syntax in field position; a value that would once have been written
/// `(usize, usize)` is better given its own `scalar`, as `Point`, say.
///
/// A field's target resolves in this order: first to a declared `entity`
/// or `edge`, failing that to a declared `type`, and failing both, to a
/// declared `scalar`. A name matching none of these is a hard panic at
/// generation time; there is no catch-all left for it to fall through
/// to.
///
/// `identify` marks the one field, if any, through which an instance's
/// identity is to be found. At most one field per `entity`/`edge` may
/// carry it, and it may never be combined with `opt`: an identify field
/// is, by what it means, always there. It may be marked on a field of
/// any shape, entity, list of entities, or scalar alike, and the
/// intended use is a chain of them: `Person.subject identify` says "an
/// instance's identity is to be found by way of its `subject`",
/// `Subject.identifiers identify` says the same of `identifiers`, and
/// `Identifier.value identify` marks the scalar at the very end of that
/// chain as the identity value itself.
///
/// `kind` marks the one field, if any, that discriminates what an
/// `edge` instance actually represents (`EventRole.type`, choosing
/// between `Principal`, `Witness`, and so on). It is legal only inside
/// an `edge`'s own body; a `kind` field on a plain `entity` is a hard
/// panic, there being no cross-entity search for a `trigger` to expose
/// it through. At most one field per edge may carry it, and, unlike
/// `identify`, it may be `opt`. Its target must itself resolve to a
/// declared `type`.
///
/// `via EdgeName` says that a field is not a plain reference to `Type`,
/// but a reference to `Type` by way of `EdgeName`, which carries
/// whatever is true of that particular connection (a role, a date, and
/// so forth), and has no standing of its own in the vocabulary. Every
/// `edge` named this way may be reached through one field only, anywhere
/// in the whole `scheme!` invocation; a second field naming the same
/// edge in a `via` is a hard panic, there being no longer any way to say
/// which of the two the edge's endpoints actually belong to. Where the
/// thing being modelled has a standing of its own, something worth
/// citing a source for, or referring to independently, rather than
/// metadata confined to a single connection, it is better made a plain
/// entity, and referred to by an ordinary (non-`via`) field from each
/// side (`Relationship`, in the domain model, furnishes the worked
/// example).
///
/// `ref` marks a field as *not owned* by its container: rather than the
/// container having sole, exclusive responsibility for the instance the
/// field points to, the client may either look up an existing instance
/// of the target (by way of whatever `identify` chain that target
/// declares) and link it, or supply a fresh payload and have a new one
/// created and linked. A field with no `ref` is, by contrast, *owned*:
/// the container is solely responsible for the instance's lifecycle,
/// and no other field anywhere is expected to point at the very same
/// one. `ref` is meaningless, and a hard panic, on a field whose target
/// resolves to a scalar rather than a declared `entity`/`edge`/`type`,
/// there being no lookup-by-identity to speak of for a scalar value. On
/// a list field, `ref` is written `[Type ref]`, immediately before the
/// closing `]`, and marks every element of the list as not owned in
/// exactly this same sense (`events: [Event ref] via EventRole opt`, in
/// the domain model, is the worked example).
///
/// `within Owner.list` narrows what a `ref` field may be resolved
/// against, and may only be combined with `ref` (a hard panic
/// otherwise): rather than the client being free to look up *any*
/// instance of the target by its own identity, or to create a fresh,
/// independent one, they may only pick an instance already present in
/// `Owner.list`, a plain (non-`via`, non-derived) list field whose own
/// element type matches this field's target exactly. Critically,
/// `within` grants no create capability of its own: an instance that
/// does not yet appear in `Owner.list` cannot be minted through the
/// `within` field at all; it must first be added the ordinary way, by
/// creating or updating whatever owns `Owner.list`, after which it
/// becomes a legal target here. This is the shape of a *weak entity*: a
/// thing meaningful only relative to some owner, never freestanding.
///
/// `Owner` in `within Owner.list` resolves in one of two ways. Written
/// capitalised, matching a declared `entity`, it resolves to *that*
/// entity's own `list` field, and the owner instance itself is left
/// undetermined by this field alone (typically recovered separately, as
/// with a sibling `derive(...)` field walking `inverse Owner.list` back
/// to it — `MediaReference.target`, restricted to `within
/// Artifact.media`, paired with `MediaReference.artifact`, `derive`d via
/// `inverse Artifact.media`, is the worked example). Written in
/// lowercase, matching a field of *this same entity*, the owner
/// instance is not undetermined at all: it is whatever that sibling
/// field itself resolves to, and `list` is looked up as a field of
/// *that* field's own declared target (`ArtifactReference.media`,
/// restricted to `within artifact.media` against its own sibling
/// `artifact` field, is the worked example). Either way, `list` must
/// name a plain, non-optional-as-to-shape list field — that is, a field
/// declared `[Type]`, `via` and `derive` alike excluded — whose element
/// type is exactly this field's own declared target; anything else is a
/// hard panic at generation time.
///
/// A scalar-valued field may carry `generate("name")`, saying that, on
/// creation, a value absent from the client's payload is to be filled
/// in by whatever generator `"name"` names (`generate("uuid")`, say).
/// `generate` is meaningless on anything but a scalar field, and is a
/// hard panic elsewhere.
///
/// A field targeting a declared `entity`/`edge` or `type` may instead
/// carry the bare `auto` flag, saying that a value absent from the
/// client's payload is not an error, but is to be filled in by
/// constructing the target itself, with no data from the caller. This
/// is only ever legitimate where the target can, in fact, build itself
/// unaided: an `auto` entity/edge target must have every one of its own
/// required fields be similarly self-sufficient (a required scalar
/// field by way of `generate`, a required entity/type field
/// recursively by this same rule), and an `auto` type target must carry
/// an unambiguous `default` variant whose own payload fields, if any,
/// are likewise self-sufficient. `auto` on a field resolving to a
/// scalar, or on a target that cannot in fact be built this way, is a
/// hard panic at generation time, checked once, eagerly, over the whole
/// schema, rather than deferred to whatever later tries to act on it.
///
/// # Derived fields
///
/// A field may carry `derive(hop, hop, ...)`, saying that it is not
/// stored at all, but is found by walking a path through the graph
/// starting from the owning instance:
///
/// ```ignore
/// entity MediaReference {
///     target: Media opt ref within Artifact.media,
///     artifact: Artifact opt ref derive(target, inverse Artifact.media),
/// }
/// ```
///
/// Each hop is either `field`, a field of whatever entity the walk
/// has reached so far (initially the owner), followed forwards; or
/// `inverse Entity.field`, meaning "the `Entity`s whose `field`
/// targets wherever the walk has reached", followed backwards. The
/// type where the walk ends must be the field's own declared type.
///
/// A derived field is read-only: it is never accepted from a client
/// payload and never persisted. It must be `opt` (the walk may find
/// nothing), and may not be combined with `identify`, `auto`,
/// `generate`, `kind`, `via`, `ref`, or `within`. No hop may itself be a
/// `via` field or a derived field, which also rules out cycles. It is
/// recorded as an ordinary `HAS_FIELD` relationship, additionally
/// carrying `derived:true` and `path`, a list of strings, one per hop: a
/// forward hop is the field's camelCase name, an inverse hop is
/// `^Entity.fieldName`. This flat summary is the cheap, human-legible
/// account of the path — good for a schema browser, not for a consumer
/// that actually has to execute the walk.
///
/// For that, the walk is separately reified in the schema graph as its
/// own chain: one `:SchemeHop` node per hop, linked from the owning
/// entity by a `HAS_DERIVED_PATH {name}` relationship (`name` being the
/// derived field's own camelCase name) to the first hop, and each hop to
/// the next by `NEXT`. Every `:SchemeHop` carries `direction` (`"forward"`
/// or `"inverse"`), `property` (that hop's own camelCase field name),
/// `cardinality` (`"one"` or `"many"`), and `optional`, and is linked by
/// `FROM`/`TO` to the two schema nodes — `SchemeEntity`, `SchemeType`, or
/// `SchemeScalar` — it connects, in the direction the path is walked. A
/// forward hop's `cardinality`/`optional` are read straight off the field
/// it walks; an inverse hop is always recorded as `cardinality:"many",
/// optional:true`, since nothing constrains how many owners may reference
/// the very same target through a single-valued field, nor guarantees
/// any do.
///
/// A `:SchemeHop`'s own identity is fixed by `{scheme, owner, field,
/// order}` — the entity and field that declared this particular path,
/// and this hop's place within it — never by what the hop happens to
/// connect. This matters because two unrelated derived fields' paths can
/// pass through the very same shared schema node, converging or
/// diverging there (one entity's path routing through `Media` on its way
/// to `Artifact`, another's through `Media` on its way somewhere else
/// entirely); keying a hop by its declaring field, rather than by its
/// position in the shared graph, is what keeps those two chains from
/// being tangled into one where they cross. This is the same reasoning
/// that has a `via` field's edge reified as its own node rather than
/// folded into a bare `HAS_VALUE`/`HAS_TARGET` pair between two shared
/// entities: a connection's identity belongs to the field that declared
/// it, not to whatever it happens to pass through.
///
/// # `trigger`
///
/// A `trigger` declares nothing new about any entity, edge, or type; it
/// says, of a connection already expressed elsewhere in the schema, "and
/// this connection is worth naming for search." It comes in two shapes.
///
/// `trigger LABEL via EdgeName` names a connection already made by some
/// field's `via EdgeName`. Since an edge may be reached through one
/// field only, that field, and hence the connection's two endpoints,
/// need not be, and must not be, restated: the field that owns
/// `EdgeName` gives the "from" side, that field's own resolved type
/// gives the "to" side, and, if `EdgeName` marks one of its own fields
/// `kind`, that field's own name and type give the trigger a filterable
/// discriminant, recorded as a `HAS_KIND` relationship from the trigger
/// to that type, carrying the discriminating field's own camelCase name
/// as a `property`.
///
/// `trigger LABEL on Entity from field1 to field2` names a connection
/// made directly by two of `Entity`'s own fields, neither of them a
/// `via` field (`Relationship`'s `person1`/`person2` pairing is the
/// worked example: there is no edge entity standing between them, so
/// the fields must be named explicitly). It is a hard panic for either
/// field to not exist on `Entity`, to be a `via` field, or to not
/// resolve to a declared entity or type; and, as with the `via` form, at
/// most one `trigger` may claim a given `(Entity, field1, field2)`
/// triple. Since there is no edge here for a `kind`-marked field to live
/// on, this form may instead carry an explicit `(kind = TypeName)` in
/// its own meta block, naming the `type` that discriminates the
/// connection directly. `TypeName` must itself resolve to a declared
/// `type`; where some field of `Entity` happens to hold that very type,
/// that field's camelCase name is recorded as the `HAS_KIND` edge's
/// `property`, exactly as in the `via` form, and where none does, the
/// `HAS_KIND` edge is still recorded, simply without a `property`.
///
/// A `trigger`'s `LABEL` is recorded exactly as written; any prefix a
/// server wants on its native relationships (`X_`, say) is applied
/// there, not here. Both trigger shapes record it under the same
/// property key, `name`, on the `:SchemeTrigger` node itself, so a
/// consumer never has to know which shape produced a given trigger just
/// to read its label back out. Likewise, both shapes record which of
/// the connection's two endpoints is "from" and which is "to" as a
/// `field` property directly on the trigger's own `FROM`/`TO`
/// relationships — exactly the way a `HAS_FIELD` relationship carries
/// its own field's camelCase `name` — since the endpoints' *target
/// types* alone don't say which field is which whenever two fields
/// happen to target the same type (`Relationship.person1`/`person2`,
/// both `Person`, is the worked example). `scheme!` itself does nothing
/// further with a `trigger` beyond recording it as a `:SchemeTrigger`
/// node linked to whatever it names; assembling an actual multi-hop
/// search out of a set of these is a separate concern, left to whatever
/// later reads the schema graph.
///
/// # Cypher Output
///
/// Upon invocation, `scheme!` yields a `String` holding a run of Cypher
/// queries, sufficient to populate a graph database with the schema
/// vocabulary. What comes out is divided into six parts:
///
/// 1. **Scalar definitions**: `:SchemeScalar` nodes for every declared
///    scalar.
/// 2. **Entity skeletons**: `:SchemeEntity` nodes, one for each `entity`
///    and `edge` declared.
/// 3. **Type skeletons**: `:SchemeType` nodes, one for each `type`
///    declared and for its variants.
/// 4. **Entity fields**: `HAS_FIELD` relationships, from entities and
///    edges to whatever `SchemeScalar`, `SchemeEntity`, or `SchemeType`
///    they target (carrying `derived` and `path` where the field is a
///    derived one, and `ref`/`within` where the field is a restricted
///    or unrestricted reference), and `HAS_TARGET` relationships from a
///    `via` field's edge to that field's own ultimate target. A derived
///    field also gets its own chain of `:SchemeHop` nodes, one per hop
///    in its `derive(...)` path, linked from the owning entity by
///    `HAS_DERIVED_PATH` and to one another by `NEXT` — see "Derived
///    fields" above for the shape.
/// 5. **Type hierarchies and payload fields**: `HAS_TYPE` relationships,
///    joining parent types to their child variants (carrying `default`
///    where a child is so marked), and `HAS_FIELD` relationships from
///    payload-bearing variants to whatever they target.
/// 6. **Triggers**: `:SchemeTrigger` nodes, linked to whatever entity,
///    edge, and endpoint types each one names, and, where applicable, a
///    `HAS_KIND` relationship to the type that discriminates it.
///
/// Before any of this is emitted, every field marked `auto` is checked,
/// eagerly, for whether its target can actually be built with no data
/// from the caller (see `auto`, above, under `entity` and `edge`); a
/// field that fails this check is a hard panic, not a malformed node
/// left for something downstream to trip over.
///
/// # Plugin scoping
///
/// The first argument, before a `;`, is the owning plugin's ID. Every
/// schema node emitted carries it as `plugin`, in every `MATCH` and
/// `MERGE` key, so two plugins' same-named declarations never merge.
///
/// The Cypher thus produced is meant to be run against a fresh graph, or
/// else idempotently, by way of `MERGE`, against one already populated,
/// either way standing as the complete schema vocabulary of the Stemma
/// domain model.
#[macro_export]
#[doc(hidden)]
macro_rules! scheme {
    ($plugin:literal; $($body:tt)*) => {{
        scheme_generator!([$plugin] [$($body)*]);
        SCHEME_CYPHER
    }};
}

/// A convenience for declaring a single, standalone `entity` outside of
/// a `scheme!` block. Better, where it can be managed, to fold one's
/// entities into a single `scheme!` call (see its documentation above),
/// since each separate use of this macro still pays for its own full
/// `crabtime` invocation.
#[macro_export]
#[doc(hidden)]
macro_rules! entity {
    ($plugin:literal; $name:ident $(($($meta:tt)*))? { $($body:tt)* }) => {
        scheme!( $plugin; entity $name $(($($meta)*))? { $($body)* } )
    };
}

/// The same, but for a standalone `edge`. The caveat as to cost given
/// under `entity!` applies here without alteration.
#[macro_export]
#[doc(hidden)]
macro_rules! edge {
    ($plugin:literal; $name:ident $(($($meta:tt)*))? { $($body:tt)* }) => {
        scheme!( $plugin; edge $name $(($($meta)*))? { $($body)* } )
    };
}

/// The same again, for a standalone `type`. The same caveat holds.
#[macro_export]
#[doc(hidden)]
macro_rules! types {
    ($plugin:literal; $name:ident $(($($meta:tt)*))? { $($body:tt)* }) => {
        scheme!( $plugin; type $name $(($($meta)*))? { $($body)* } )
    };
}

#[macro_export]
#[doc(hidden)]
#[crabtime::function]
fn scheme_generator(pattern!([$plugin:literal] [$($body:tt)*]): _) -> String {

    const SK: &str = concat!("scheme:1, plugin:", stringify!($plugin));

    // =========================================================================
    // Tokenisation
    // =========================================================================

    // `stringify!` flattens everything down to whitespace-separated text,
    // and so the first order of business is to recover genuine tokens out
    // of it. Punctuation is always split off into its own token, whatever
    // whitespace surrounds it; string literals, plain `"..."`, and the
    // raw `r#"..."#` form that `stringify!` sometimes resorts to for text
    // holding an em dash or a backtick, are kept whole, as one token
    // apiece.
    fn tokenize(input: &str) -> Vec<String> {
        let chars: Vec<char> = input.chars().collect();
        let n = chars.len();
        let mut tokens: Vec<String> = Vec::new();
        let mut current = String::new();
        let mut i = 0;

        macro_rules! flush {
            () => {
                let t = current.trim().to_string();
                if !t.is_empty() { tokens.push(t); }
                current.clear();
            };
        }

        while i < n {
            let ch = chars[i];

            // `r`, `r#"..."#`, `r##"..."##`, and the like. This is only
            // to fire at a token boundary (so it does not misfire
            // mid-identifier, as with `region`), and only where the
            // hashes give way to `"` rather than a letter (so as not to
            // trample a raw identifier such as `r#type`, dealt with
            // below).
            if ch == 'r' && current.is_empty() {
                let mut j = i + 1;
                let mut hashes = 0usize;
                while j < n && chars[j] == '#' { hashes += 1; j += 1; }
                if j < n && chars[j] == '"' {
                    let content_start = j + 1;
                    let mut k = content_start;
                    loop {
                        if k >= n { break; }
                        if chars[k] == '"' {
                            let closed = (0..hashes).all(|h| chars.get(k + 1 + h) == Some(&'#'));
                            if closed { break; }
                        }
                        k += 1;
                    }
                    let inner: String = chars[content_start..k].iter().collect();
                    let escaped = inner.replace('\\', "\\\\").replace('"', "\\\"");
                    tokens.push(format!("\"{escaped}\""));
                    i = (k + 1 + hashes).min(n);
                    continue;
                }
            }

            match ch {
                '"' => {
                    flush!();
                    let start = i;
                    i += 1;
                    while i < n {
                        if chars[i] == '\\' && i + 1 < n {
                            i += 2;
                            continue;
                        }
                        if chars[i] == '"' { i += 1; break; }
                        i += 1;
                    }
                    tokens.push(chars[start..i].iter().collect());
                    continue;
                }
                '[' | ']' | '(' | ')' | '{' | '}' | ',' | ':' | '=' | '#' => {
                    flush!();
                    tokens.push(ch.to_string());
                }
                c if c.is_whitespace() => { flush!(); }
                _ => { current.push(ch); }
            }
            i += 1;
        }
        flush!();

        // `stringify!` renders the raw identifier `r#type` as three
        // separate tokens, `r`, `#`, `type`, and these are merged back
        // into one, here.
        let mut merged: Vec<String> = Vec::with_capacity(tokens.len());
        let mut i = 0;
        while i < tokens.len() {
            if tokens[i] == "r"
                && i + 2 < tokens.len()
                && tokens[i + 1] == "#"
                && tokens[i + 2].chars().next().map(|c| c.is_alphabetic()).unwrap_or(false)
            {
                merged.push(format!("r#{}", tokens[i + 2]));
                i += 3;
            } else {
                merged.push(tokens[i].clone());
                i += 1;
            }
        }
        merged
    }

    fn unquote(tok: &str) -> String {
        let s = tok.trim();
        if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
            s[1..s.len() - 1].replace("\\\"", "\"").replace("\\\\", "\\")
        } else {
            s.to_string()
        }
    }

    /// Escapes text so that it may be embedded within a generated Rust
    /// string literal, since `scheme_generator`'s return value is
    /// spliced back in as a Rust string constant.
    fn escape_str(s: &str) -> String {
        s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")
    }

    /// Escapes text for embedding within a Cypher string literal.
    fn escape_cypher_str(s: &str) -> String {
        s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', " ")
    }

    /// Renders a Rust string as a Cypher string literal, or, should it
    /// be empty, as `null`.
    fn cypher_string_literal(s: &str) -> String {
        if s.is_empty() {
            "null".to_string()
        } else {
            format!("\"{}\"", escape_cypher_str(s))
        }
    }

    /// Turns a Rust field identifier, `snake_case`, and now and again
    /// `r#`-prefixed where it collides with a keyword, into the
    /// `camelCase` form that a serialized field carries on the wire.
    fn to_camel_case(s: &str) -> String {
        let base = s.strip_prefix("r#").unwrap_or(s);
        let mut result = String::with_capacity(base.len());
        for (i, part) in base.split('_').enumerate() {
            if part.is_empty() {
                continue;
            }
            if i == 0 {
                result.push_str(&part.to_lowercase());
            } else {
                let mut chars = part.chars();
                if let Some(first) = chars.next() {
                    result.extend(first.to_uppercase());
                    result.push_str(chars.as_str());
                }
            }
        }
        result
    }

    /// Where `tokens[*i]` amounts to one or more `#[doc = "..."]`
    /// attributes, the shape `stringify!` gives to `///` comments, this
    /// consumes them and hands back their text, joined by `\n`;
    /// otherwise it leaves `*i` as it found it.
    fn consume_doc_comments(tokens: &[String], i: &mut usize) -> Option<String> {
        let mut lines: Vec<String> = Vec::new();
        while *i + 4 < tokens.len()
            && tokens[*i] == "#"
            && tokens[*i + 1] == "["
            && tokens[*i + 2] == "doc"
            && tokens[*i + 3] == "="
        {
            lines.push(unquote(&tokens[*i + 4]).trim().to_string());
            let mut j = *i + 5;
            if j < tokens.len() && tokens[j] == "]" { j += 1; }
            *i = j;
        }
        if lines.is_empty() { None } else { Some(lines.join("\n")) }
    }

    /// Taking it for granted that `tokens[*i] == open`, this reads
    /// through to the matching `close` (keeping count of nesting along
    /// the way), and hands back everything in between, leaving `*i`
    /// sitting just past `close`.
    fn collect_balanced(tokens: &[String], i: &mut usize, open: &str, close: &str) -> Vec<String> {
        *i += 1;
        let start = *i;
        let mut depth = 1usize;
        while *i < tokens.len() && depth > 0 {
            if tokens[*i] == open { depth += 1; }
            else if tokens[*i] == close {
                depth -= 1;
                if depth == 0 { break; }
            }
            *i += 1;
        }
        let inner = tokens[start..*i].to_vec();
        if *i < tokens.len() { *i += 1; }
        inner
    }

    /// Parses `key = "value", flag, ...`; a bare `flag`, lacking any
    /// `=`, comes out as `(flag, "true")`.
    fn parse_meta_tokens(tokens: &[String]) -> Vec<(String, String)> {
        let mut result = Vec::new();
        let mut i = 0;
        while i < tokens.len() {
            if tokens[i] == "," { i += 1; continue; }
            let key = tokens[i].clone();
            i += 1;
            if i < tokens.len() && tokens[i] == "=" {
                i += 1;
                let val = tokens.get(i).map(|t| unquote(t)).unwrap_or_default();
                i += 1;
                result.push((key, val));
            } else {
                result.push((key, "true".to_string()));
            }
            while i < tokens.len() && tokens[i] != "," { i += 1; }
        }
        result
    }

    fn meta_map(meta: &[(String, String)]) -> std::collections::HashMap<&str, &str> {
        meta.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
    }

    /// A doc comment furnishes `description`; where an explicit `(meta)`
    /// block sets that same key, the latter is to win out.
    fn merge_description(doc: Option<String>, explicit: Vec<(String, String)>) -> Vec<(String, String)> {
        let mut meta: Vec<(String, String)> = Vec::new();
        if let Some(d) = doc {
            meta.push(("description".to_string(), d));
        }
        for (k, v) in explicit {
            if let Some(existing) = meta.iter_mut().find(|(ek, _)| ek == &k) {
                existing.1 = v;
            } else {
                meta.push((k, v));
            }
        }
        meta
    }

    // =========================================================================
    // Field parsing
    // =========================================================================

    /// One step of a `derive(...)` path. A forward hop names a field of
    /// wherever the walk has reached (`entity` is `None`); an inverse
    /// hop names `Entity.field` and is followed backwards.
    #[derive(Debug, Clone)]
    struct Hop {
        inverse: bool,
        entity: Option<String>,
        field: String,
    }

    /// A `within Owner.list` restriction on a `ref` field. `scope` is
    /// exactly the text written before the `.`: either a declared
    /// entity's name, or a sibling field's own name, disambiguated at
    /// validation time (once every entity's fields are known) rather
    /// than here. `list` is the text written after the `.`, the owner's
    /// list field this one is restricted to membership in.
    #[derive(Debug, Clone)]
    struct WithinDecl {
        scope: String,
        list: String,
    }

    #[derive(Debug, Clone)]
    struct FieldDecl {
        name: String,
        core: String,
        is_vec: bool,
        is_opt: bool,
        is_identify: bool,
        is_auto: bool,
        is_kind: bool,
        is_ref: bool,
        within: Option<WithinDecl>,
        via_edge: Option<String>,
        generate: Option<String>,
        derive: Option<Vec<Hop>>,
        description: Option<String>,
    }

    /// Raw identifiers (`r#type`) and plain ones (`type`) name the same
    /// field for lookup purposes.
    fn norm(s: &str) -> &str {
        s.strip_prefix("r#").unwrap_or(s)
    }

    /// Parses the tokens inside `derive( ... )` into hops. A group is
    /// `field` (forward, unqualified) or `inverse Entity.field`
    /// (backward, qualified). The `Entity.field` text is rejoined from
    /// its tokens, so it does not matter whether `stringify!` rendered
    /// it as `A.b` or `A . b`.
    fn parse_hops(tokens: &[String], field_name: &str) -> Vec<Hop> {
        let mut groups: Vec<Vec<String>> = Vec::new();
        let mut current: Vec<String> = Vec::new();
        for t in tokens {
            if t == "," {
                if !current.is_empty() { groups.push(std::mem::take(&mut current)); }
            } else {
                current.push(t.clone());
            }
        }
        if !current.is_empty() { groups.push(current); }

        if groups.is_empty() {
            panic!("scheme!: field `{field_name}`'s `derive()` names no hops");
        }

        groups.iter().map(|g| {
            let inverse = g.first().map(|s| s.as_str()) == Some("inverse");
            let rest = if inverse { &g[1..] } else { &g[..] };
            if rest.is_empty() {
                panic!("scheme!: field `{field_name}`'s `derive` has an `inverse` with nothing after it");
            }
            let joined: String = rest.concat();
            let mut parts = joined.split('.');
            let first = parts.next().unwrap_or("").to_string();
            let second = parts.next();
            if parts.next().is_some() || first.is_empty() {
                panic!("scheme!: field `{field_name}`'s derive hop `{joined}` is malformed");
            }
            match (inverse, second) {
                (true, Some(f)) if !f.is_empty() => Hop {
                    inverse: true, entity: Some(first), field: f.to_string(),
                },
                (true, _) => panic!(
                    "scheme!: field `{field_name}`'s inverse hop `{joined}` must be written `inverse Entity.field`"
                ),
                (false, None) => Hop { inverse: false, entity: None, field: first },
                (false, Some(_)) => panic!(
                    "scheme!: field `{field_name}`'s forward hop `{joined}` must be a bare field name; \
                     a forward hop is always a field of wherever the path has reached, \
                     and only an `inverse` hop is qualified"
                ),
            }
        }).collect()
    }

    /// Parses the single token following `within` (`Artifact.media`, or
    /// `artifact.media`) into a `WithinDecl`. As with a `derive` hop,
    /// the text is rejoined before being split on `.`, so it does not
    /// matter whether `stringify!` happened to isolate the `.` into its
    /// own token.
    fn parse_within(raw: &str, field_name: &str) -> WithinDecl {
        let joined: String = raw.split_whitespace().collect();
        let mut parts = joined.split('.');
        let scope = parts.next().unwrap_or("").to_string();
        let list = parts.next().unwrap_or("").to_string();
        if parts.next().is_some() || scope.is_empty() || list.is_empty() {
            panic!(
                "scheme!: field `{field_name}`'s `within {joined}` is malformed; \
                 expected `within Owner.list`, naming either a declared entity or a sibling field before the `.`"
            );
        }
        WithinDecl { scope, list }
    }

    /// Parses an entity/edge body already broken into tokens: a
    /// comma-separated run of `name: [Type] modifiers` fields. `Type` is
    /// always a single, bare token; there is no generic or tuple syntax
    /// in field position.
    fn parse_fields(tokens: &[String]) -> Vec<FieldDecl> {
        let mut fields = Vec::new();
        let mut i = 0;

        while i < tokens.len() {
            if tokens[i] == "," { i += 1; continue; }

            let description = consume_doc_comments(tokens, &mut i);
            if i >= tokens.len() { break; }
            if tokens[i] == "," { i += 1; continue; }

            let field_name = tokens[i].clone();
            i += 1;
            if tokens.get(i).map(|s| s.as_str()) != Some(":") {
                panic!("scheme!: field `{field_name}` is missing its `:`");
            }
            i += 1;

            let is_vec = tokens.get(i).map(|s| s.as_str()) == Some("[");
            if is_vec { i += 1; }
            let core = tokens.get(i)
                .unwrap_or_else(|| panic!("scheme!: field `{field_name}` is missing its type"))
                .clone();
            i += 1;

            // Inside a list, `ref` may appear directly before the closing
            // `]` (`[Event ref]`), marking every element of the list as a
            // not-owned reference, exactly as bare `ref` does for a
            // single-valued field (`Type ref`). This is the list
            // counterpart of that same modifier, not a separate one, so it
            // sets the very same `is_ref` flag a post-bracket `ref` would.
            let mut is_ref = false;
            if is_vec && tokens.get(i).map(|s| s.as_str()) == Some("ref") {
                is_ref = true;
                i += 1;
            }

            if is_vec {
                if tokens.get(i).map(|s| s.as_str()) != Some("]") {
                    panic!("scheme!: field `{field_name}`'s list type is missing its closing `]`");
                }
                i += 1;
            }

            let mut is_opt = false;
            let mut is_identify = false;
            let mut is_auto = false;
            let mut is_kind = false;
            let mut within: Option<WithinDecl> = None;
            let mut via_edge: Option<String> = None;
            let mut generate: Option<String> = None;
            let mut derive: Option<Vec<Hop>> = None;

            while i < tokens.len() && tokens[i] != "," {
                match tokens[i].as_str() {
                    "opt" => { is_opt = true; i += 1; }
                    "identify" => { is_identify = true; i += 1; }
                    "auto" => { is_auto = true; i += 1; }
                    "kind" => { is_kind = true; i += 1; }
                    "ref" => { is_ref = true; i += 1; }
                    "within" => {
                        if within.is_some() {
                            panic!("scheme!: field `{field_name}` has more than one `within`");
                        }
                        i += 1;
                        let raw = tokens.get(i)
                            .unwrap_or_else(|| panic!(
                                "scheme!: field `{field_name}`'s `within` is missing its `Owner.list` path"
                            ))
                            .clone();
                        i += 1;
                        within = Some(parse_within(&raw, &field_name));
                    }
                    "via" => {
                        i += 1;
                        let edge = tokens.get(i)
                            .unwrap_or_else(|| panic!("scheme!: field `{field_name}`'s `via` is missing the edge it names"))
                            .clone();
                        i += 1;
                        via_edge = Some(edge);
                    }
                    "generate" => {
                        i += 1;
                        if tokens.get(i).map(|s| s.as_str()) != Some("(") {
                            panic!("scheme!: field `{field_name}`'s `generate` needs a parenthesised generator name, as in `generate(\"uuid\")`");
                        }
                        i += 1;
                        let name = unquote(
                            tokens.get(i).unwrap_or_else(|| panic!("scheme!: field `{field_name}`'s `generate` is missing a generator name"))
                        );
                        i += 1;
                        if tokens.get(i).map(|s| s.as_str()) != Some(")") {
                            panic!("scheme!: field `{field_name}`'s `generate` is missing its closing `)`");
                        }
                        i += 1;
                        generate = Some(name);
                    }
                    "derive" => {
                        if derive.is_some() {
                            panic!("scheme!: field `{field_name}` has more than one `derive(...)`");
                        }
                        i += 1;
                        if tokens.get(i).map(|s| s.as_str()) != Some("(") {
                            panic!(
                                "scheme!: field `{field_name}`'s `derive` needs a parenthesised path, \
                                 as in `derive(target, inverse Artifact.media)`"
                            );
                        }
                        let inner = collect_balanced(tokens, &mut i, "(", ")");
                        derive = Some(parse_hops(&inner, &field_name));
                    }
                    "inherit" => panic!(
                        "scheme!: field `{field_name}` uses `{}`, which is no longer part of the grammar; \
                         a field's target is resolved by name alone, and an identity chain is expressed with `identify`",
                        tokens[i]
                    ),
                    other => panic!("scheme!: field `{field_name}` has an unrecognised modifier `{other}`"),
                }
            }

            if is_identify && is_opt {
                panic!("scheme!: field `{field_name}` marks `identify` and `opt` together; an identify field is always required");
            }

            if within.is_some() && !is_ref {
                panic!(
                    "scheme!: field `{field_name}` marks `within` without `ref`; `within` only narrows what a `ref` \
                     field may resolve against, and is meaningless on an owned field"
                );
            }

            if derive.is_some() {
                if !is_opt {
                    panic!("scheme!: derived field `{field_name}` must be `opt`; the path it walks may find nothing");
                }
                if is_identify || is_auto || is_kind || via_edge.is_some() || generate.is_some() || is_ref || within.is_some() {
                    panic!(
                        "scheme!: derived field `{field_name}` may not also be marked \
                         `identify`, `auto`, `kind`, `via`, `generate`, `ref`, or `within`; \
                         a derived field is read-only and never stored"
                    );
                }
            }

            fields.push(FieldDecl {
                name: field_name, core, is_vec, is_opt, is_identify, is_auto, is_kind, is_ref, within,
                via_edge, generate, derive, description,
            });
        }

        fields
    }

    // =========================================================================
    // `type` variant parsing
    // =========================================================================

    #[derive(Debug, Clone)]
    enum VariantFields {
        Unit,
        /// (field name, field type, is_ref)
        Struct(Vec<(String, String, bool)>),
        /// (field type, is_ref)
        Tuple(Vec<(String, bool)>),
    }

    #[derive(Debug, Clone)]
    enum VariantInfo {
        Variant {
            name: String,
            meta: Vec<(String, String)>,
            fields: VariantFields,
        },
        Group {
            name: String,
            meta: Vec<(String, String)>,
            children: Vec<VariantInfo>,
        },
    }

    /// A variant or group's own name and meta, regardless of which of
    /// the two it is; used wherever the two need handling uniformly
    /// (default-uniqueness checking, chiefly).
    fn variant_name_and_meta(v: &VariantInfo) -> (&str, &[(String, String)]) {
        match v {
            VariantInfo::Variant { name, meta, .. } => (name.as_str(), meta.as_slice()),
            VariantInfo::Group { name, meta, .. } => (name.as_str(), meta.as_slice()),
        }
    }

    /// Splits a variant's field list, already stripped of its enclosing
    /// `[...]`, into top-level comma-separated groups, then sorts each
    /// as `name: Type` (struct-style) or bare `Type` (tuple-style), in
    /// either case with an optional trailing `ref` — exactly the `ref`
    /// modifier an entity/edge field carries, marking that one payload
    /// field as a not-owned reference rather than something this variant
    /// owns (`EducationEnrollment = [value: Group ref]`, in the domain
    /// model, is the worked example). Since a type is always a single
    /// token, no nesting is possible within a group, and none is tracked.
    fn parse_variant_field_list(tokens: &[String], variant_name: &str) -> VariantFields {
        let mut groups: Vec<Vec<String>> = Vec::new();
        let mut current: Vec<String> = Vec::new();
        for t in tokens {
            if t == "," {
                if !current.is_empty() { groups.push(std::mem::take(&mut current)); }
            } else {
                current.push(t.clone());
            }
        }
        if !current.is_empty() { groups.push(current); }

        let mut struct_fields = Vec::new();
        let mut tuple_fields = Vec::new();
        for g in &groups {
            let (g, is_ref): (&[String], bool) = if g.last().map(|s| s.as_str()) == Some("ref") {
                (&g[..g.len() - 1], true)
            } else {
                (&g[..], false)
            };

            if g.len() == 3 && g[1] == ":" {
                struct_fields.push((g[0].clone(), g[2].clone(), is_ref));
            } else if g.len() == 1 {
                tuple_fields.push((g[0].clone(), is_ref));
            } else {
                panic!(
                    "scheme!: variant `{variant_name}` has a malformed field, expected `name: Type`, \
                     `name: Type ref`, a bare `Type`, or `Type ref`"
                );
            }
        }

        match (struct_fields.is_empty(), tuple_fields.is_empty()) {
            (false, false) => panic!(
                "scheme!: variant `{variant_name}` mingles named and positional fields within a single field list; \
                 a variant's field list must be uniformly named or uniformly positional"
            ),
            (false, true) => VariantFields::Struct(struct_fields),
            _ => VariantFields::Tuple(tuple_fields),
        }
    }

    /// Parses the body of a `type` block into its variants, bare
    /// (`Name`), payload-carrying (`Name = [...]`), or a nested group
    /// (`Name { ... }`). Also enforces, over this one sibling list (and
    /// so, by recursion, over every nested `Group`'s own body too), that
    /// at most one child is marked `default`: two defaults under the
    /// same parent is a hard panic at generation time, there being no
    /// principled way to say which a consumer ought to fall back to.
    fn parse_variant_list(tokens: &[String]) -> Vec<VariantInfo> {
        let mut variants = Vec::new();
        let mut i = 0;
        while i < tokens.len() {
            if tokens[i] == "," { i += 1; continue; }
            let doc = consume_doc_comments(tokens, &mut i);
            if i >= tokens.len() { break; }
            if tokens[i] == "," { i += 1; continue; }

            let name = tokens[i].clone();
            i += 1;

            // A `(meta)` block may come straight after the name
            // (`Primary(default)`, `Group (display = "..") { .. }`), or,
            // for a payload-bearing variant, after its field list
            // (`Name = [value: T] (display = "..")`). Both are accepted,
            // and merged should a variant carry both.
            let mut explicit_meta = Vec::new();
            if i < tokens.len() && tokens[i] == "(" {
                let meta_tokens = collect_balanced(tokens, &mut i, "(", ")");
                explicit_meta = parse_meta_tokens(&meta_tokens);
            }

            let mut group_body: Option<Vec<String>> = None;
            let mut fields = VariantFields::Unit;
            if i < tokens.len() && tokens[i] == "{" {
                group_body = Some(collect_balanced(tokens, &mut i, "{", "}"));
            } else if i < tokens.len() && tokens[i] == "=" {
                i += 1;
                let field_tokens = collect_balanced(tokens, &mut i, "[", "]");
                fields = parse_variant_field_list(&field_tokens, &name);
                if i < tokens.len() && tokens[i] == "(" {
                    let meta_tokens = collect_balanced(tokens, &mut i, "(", ")");
                    explicit_meta.extend(parse_meta_tokens(&meta_tokens));
                }
            }

            let meta = merge_description(doc, explicit_meta);
            match group_body {
                Some(body) => {
                    let children = parse_variant_list(&body);
                    variants.push(VariantInfo::Group { name, meta, children });
                }
                None => variants.push(VariantInfo::Variant { name, meta, fields }),
            }
        }

        let default_names: Vec<&str> = variants.iter()
            .filter_map(|v| {
                let (name, meta) = variant_name_and_meta(v);
                let is_default = meta_map(meta).get("default").map(|&x| x == "true").unwrap_or(false);
                is_default.then_some(name)
            })
            .collect();
        if default_names.len() > 1 {
            panic!(
                "scheme!: {:?} are all marked `default` under the same parent; \
                 at most one child of a given type may be the default",
                default_names
            );
        }

        variants
    }

    /// Maps every declared type name, top-level and nested `Group`
    /// alike, to its own parsed variant list, so that a `default`-variant
    /// lookup (as `is_auto_generatable` below needs to make, arbitrarily
    /// deep into a chain of `auto` targets) need not care whether it's
    /// chasing a top-level `type` or a `Group` buried inside one.
    fn collect_type_variants(types: &[TypeDecl]) -> std::collections::HashMap<String, Vec<VariantInfo>> {
        fn walk(
            type_name: String,
            variants: Vec<VariantInfo>,
            map: &mut std::collections::HashMap<String, Vec<VariantInfo>>,
        ) {
            for v in &variants {
                if let VariantInfo::Group { name, children, .. } = v {
                    walk(format!("{}Type", name), children.clone(), map);
                }
            }
            map.insert(type_name, variants);
        }
        let mut map = std::collections::HashMap::new();
        for t in types {
            walk(format!("{}Type", t.name), parse_variant_list(&t.body), &mut map);
        }
        map
    }

    // =========================================================================
    // Top-level declarations
    // =========================================================================

    struct ScalarDecl {
        name: String,
        format: String,
        meta: Vec<(String, String)>,
    }

    struct EntityDecl {
        is_edge: bool,
        name: String,
        meta: Vec<(String, String)>,
        fields: Vec<FieldDecl>,
    }

    struct TypeDecl {
        name: String,
        meta: Vec<(String, String)>,
        body: Vec<String>,
    }

    enum TriggerDecl {
        Via { label: String, edge: String },
        On { label: String, entity: String, from_field: String, to_field: String, kind: Option<String> },
    }

    struct Declarations {
        scalars: Vec<ScalarDecl>,
        entities: Vec<EntityDecl>,
        types: Vec<TypeDecl>,
        triggers: Vec<TriggerDecl>,
    }

    /// Walks the whole of a `scheme!` invocation's tokens, dispatching
    /// each declaration to its own parser by its leading keyword.
    /// Fields are parsed for an `entity`/`edge` right here, so that the
    /// per-entity `identify`/`kind` cardinality rules below can be
    /// checked once, immediately, rather than deferred to Cypher
    /// generation.
    fn parse_declarations(tokens: &[String]) -> Declarations {
        let mut decls = Declarations {
            scalars: Vec::new(),
            entities: Vec::new(),
            types: Vec::new(),
            triggers: Vec::new(),
        };
        let mut i = 0;

        while i < tokens.len() {
            if tokens[i] == "," || tokens[i] == ";" { i += 1; continue; }

            let doc = consume_doc_comments(tokens, &mut i);
            if i >= tokens.len() { break; }
            if tokens[i] == "," { i += 1; continue; }

            let keyword = tokens[i].clone();
            i += 1;

            match keyword.as_str() {
                "scalar" => {
                    let name = tokens.get(i).cloned().unwrap_or_default();
                    i += 1;
                    if tokens.get(i).map(|s| s.as_str()) != Some("=") {
                        panic!("scheme!: scalar `{name}` needs `= \"format\"`");
                    }
                    i += 1;
                    let format = unquote(
                        tokens.get(i).unwrap_or_else(|| panic!("scheme!: scalar `{name}` is missing its format string"))
                    );
                    i += 1;
                    let mut explicit_meta = Vec::new();
                    if tokens.get(i).map(|s| s.as_str()) == Some("(") {
                        let meta_tokens = collect_balanced(tokens, &mut i, "(", ")");
                        explicit_meta = parse_meta_tokens(&meta_tokens);
                    }
                    let meta = merge_description(doc, explicit_meta);
                    decls.scalars.push(ScalarDecl { name, format, meta });
                }
                "entity" | "edge" => {
                    let is_edge = keyword == "edge";
                    let name = tokens.get(i).cloned().unwrap_or_default();
                    i += 1;
                    let mut explicit_meta = Vec::new();
                    if tokens.get(i).map(|s| s.as_str()) == Some("(") {
                        let meta_tokens = collect_balanced(tokens, &mut i, "(", ")");
                        explicit_meta = parse_meta_tokens(&meta_tokens);
                    }
                    let meta = merge_description(doc, explicit_meta);
                    let body = if tokens.get(i).map(|s| s.as_str()) == Some("{") {
                        collect_balanced(tokens, &mut i, "{", "}")
                    } else {
                        Vec::new()
                    };

                    let fields = parse_fields(&body);

                    let kind_count = fields.iter().filter(|f| f.is_kind).count();
                    if kind_count > 1 {
                        panic!("scheme!: `{name}` marks more than one field `kind`; an edge can have only one discriminant");
                    }
                    if !is_edge {
                        if let Some(f) = fields.iter().find(|f| f.is_kind) {
                            panic!(
                                "scheme!: field `{}` on `{name}` marks `kind`, but `kind` only makes sense on an edge's own discriminant field",
                                f.name
                            );
                        }
                    }
                    let identify_count = fields.iter().filter(|f| f.is_identify).count();
                    if identify_count > 1 {
                        panic!("scheme!: `{name}` marks more than one field `identify`; an entity can have only one identity path");
                    }

                    decls.entities.push(EntityDecl { is_edge, name, meta, fields });
                }
                "type" => {
                    let name = tokens.get(i).cloned().unwrap_or_default();
                    i += 1;
                    let mut explicit_meta = Vec::new();
                    if tokens.get(i).map(|s| s.as_str()) == Some("(") {
                        let meta_tokens = collect_balanced(tokens, &mut i, "(", ")");
                        explicit_meta = parse_meta_tokens(&meta_tokens);
                    }
                    let meta = merge_description(doc, explicit_meta);
                    let body = if tokens.get(i).map(|s| s.as_str()) == Some("{") {
                        collect_balanced(tokens, &mut i, "{", "}")
                    } else {
                        Vec::new()
                    };
                    decls.types.push(TypeDecl { name, meta, body });
                }
                "trigger" => {
                    let label = tokens.get(i).cloned().unwrap_or_default();
                    i += 1;
                    match tokens.get(i).map(|s| s.as_str()) {
                        Some("via") => {
                            i += 1;
                            let edge = tokens.get(i)
                                .unwrap_or_else(|| panic!("scheme!: trigger `{label}` is missing the edge named by `via`"))
                                .clone();
                            i += 1;
                            decls.triggers.push(TriggerDecl::Via { label, edge });
                        }
                        Some("on") => {
                            i += 1;
                            let entity = tokens.get(i)
                                .unwrap_or_else(|| panic!("scheme!: trigger `{label}` is missing the entity named by `on`"))
                                .clone();
                            i += 1;
                            if tokens.get(i).map(|s| s.as_str()) != Some("from") {
                                panic!("scheme!: trigger `{label}` needs `from <field>` after its entity");
                            }
                            i += 1;
                            let from_field = tokens.get(i)
                                .unwrap_or_else(|| panic!("scheme!: trigger `{label}` is missing the field named by `from`"))
                                .clone();
                            i += 1;
                            if tokens.get(i).map(|s| s.as_str()) != Some("to") {
                                panic!("scheme!: trigger `{label}` needs `to <field>` after its `from` field");
                            }
                            i += 1;
                            let to_field = tokens.get(i)
                                .unwrap_or_else(|| panic!("scheme!: trigger `{label}` is missing the field named by `to`"))
                                .clone();
                            i += 1;

                            // An `on` trigger has no edge of its own for a
                            // `kind`-marked field to live on, so its
                            // discriminant, if wanted, is named explicitly
                            // here: `(kind = TypeName)`.
                            let mut kind: Option<String> = None;
                            if tokens.get(i).map(|s| s.as_str()) == Some("(") {
                                let meta_tokens = collect_balanced(tokens, &mut i, "(", ")");
                                for (k, v) in parse_meta_tokens(&meta_tokens) {
                                    match k.as_str() {
                                        "kind" => kind = Some(v),
                                        other => panic!(
                                            "scheme!: trigger `{label}` has an unrecognised meta key `{other}`; \
                                             only `kind` is supported on an `on`-form trigger"
                                        ),
                                    }
                                }
                            }

                            decls.triggers.push(TriggerDecl::On { label, entity, from_field, to_field, kind });
                        }
                        other => panic!(
                            "scheme!: trigger `{label}` needs either `via <edge>` or `on <entity> from <field> to <field>`, found {other:?}"
                        ),
                    }
                }
                other => panic!("scheme!: expected `scalar`, `entity`, `edge`, `type`, or `trigger`, found `{other}`"),
            }
        }

        decls
    }

    // =========================================================================
    // Resolution
    // =========================================================================

    /// What a field's type actually comes to, once resolved, in the
    /// schema graph. A name resolves first to a declared `entity`/`edge`
    /// or `type`, and failing that to a declared `scalar`; a name
    /// matching none of these is a hard panic, there being no catch-all
    /// left for it to fall through to.
    #[derive(Clone, PartialEq, Eq)]
    enum FieldTarget {
        /// A declared `entity`/`edge` or `type`. This already exists,
        /// courtesy of the bulk skeleton passes, and so is MATCHed by
        /// its declared `name` rather than created afresh.
        Graph { kind: &'static str, name: String },
        /// A declared `scalar`. MERGEd on `name` alone, so that it lands
        /// on the node the scalar-definitions pass already seeded.
        Scalar { name: String },
    }

    impl FieldTarget {
        fn resolve(
            type_name: &str,
            entity_names: &std::collections::HashSet<String>,
            type_names: &std::collections::HashSet<String>,
            scalar_names: &std::collections::HashSet<String>,
        ) -> FieldTarget {
            if entity_names.contains(type_name) {
                FieldTarget::Graph { kind: "SchemeEntity", name: type_name.to_string() }
            } else if type_names.contains(type_name) {
                FieldTarget::Graph { kind: "SchemeType", name: type_name.to_string() }
            } else if scalar_names.contains(type_name) {
                FieldTarget::Scalar { name: type_name.to_string() }
            } else {
                panic!(
                    "scheme!: `{type_name}` does not resolve to any declared scalar, entity, edge, or type"
                );
            }
        }

        fn is_scalar(&self) -> bool {
            matches!(self, FieldTarget::Scalar { .. })
        }

        /// The `(var:Kind {name:"...", scheme:1, plugin:"..."})` fragment used when
        /// this target is folded into a larger MATCH clause. Meaningful
        /// only for `Graph`.
        fn pattern(&self, var: &str) -> String {
            match self {
                FieldTarget::Graph { kind, name } => format!(
                    "({var}:{kind} {{name:\"{}\", {SK}}})",
                    escape_cypher_str(name)
                ),
                FieldTarget::Scalar { .. } => unreachable!("only Graph targets are folded into a combined MATCH pattern"),
            }
        }

        /// This target's own MERGE line, standing alone. Meaningful
        /// only for `Scalar`.
        fn merge_line(&self, var: &str) -> String {
            match self {
                FieldTarget::Scalar { name } => format!(
                    "MERGE ({var}:SchemeScalar {{{SK}, name:\"{}\"}})\n",
                    escape_cypher_str(name)
                ),
                FieldTarget::Graph { .. } => unreachable!("Graph targets are MATCHed, not MERGEd"),
            }
        }

        /// This target's own MATCH line, standing alone. Meaningful
        /// only for `Graph`.
        fn match_line(&self, var: &str) -> String {
            match self {
                FieldTarget::Graph { kind, name } => format!(
                    "MATCH ({var}:{kind} {{name:\"{}\", {SK}}})\n",
                    escape_cypher_str(name)
                ),
                FieldTarget::Scalar { .. } => unreachable!("only Graph targets get a standalone MATCH line"),
            }
        }
    }

    /// A standalone `(var:Label {name:"...", scheme:1, plugin:"..."})` MATCH fragment
    /// for any `FieldTarget`, `Scalar` included (unlike `FieldTarget::pattern`,
    /// which panics on `Scalar` since every existing caller filters
    /// scalars out beforehand). A derived path's hops may legitimately
    /// land on a `SchemeScalar` node as their very last step, so the hop
    /// chain below needs a MATCH fragment that covers all three schema
    /// node kinds uniformly.
    fn hop_node_pattern(var: &str, target: &FieldTarget) -> String {
        match target {
            FieldTarget::Graph { kind, name } => format!(
                "({var}:{kind} {{name:\"{}\", {SK}}})",
                escape_cypher_str(name)
            ),
            FieldTarget::Scalar { name } => format!(
                "({var}:SchemeScalar {{name:\"{}\", {SK}}})",
                escape_cypher_str(name)
            ),
        }
    }

    fn get_or_add_target(
        targets: &mut Vec<(String, FieldTarget)>,
        target: FieldTarget,
        scalar_counter: &mut usize,
        graph_counter: &mut usize,
    ) -> String {
        if let Some((var, _)) = targets.iter().find(|(_, t)| t == &target) {
            return var.clone();
        }
        let var = if target.is_scalar() {
            let v = format!("scalar{}", *scalar_counter);
            *scalar_counter += 1;
            v
        } else {
            let v = format!("tgt{}", *graph_counter);
            *graph_counter += 1;
            v
        };
        targets.push((var.clone(), target));
        var
    }

    // =========================================================================
    // `auto` generatability validation
    // =========================================================================

    /// Whether `target` can be filled in without the caller supplying a
    /// value: an entity/edge qualifies if every one of its own required
    /// fields is generatable (a required scalar field by way of
    /// `generate`, a required entity/type field by recursing on this
    /// same rule), and a type qualifies if it has an unambiguous
    /// `default` variant whose own payload fields, if any, are likewise
    /// generatable (a variant field, unlike a `FieldDecl`, has no
    /// `generate` of its own to lean on, so a scalar payload field
    /// always fails this check). `seen` breaks any cycle — an entity
    /// that (directly or by way of some chain of defaults) requires
    /// itself — by treating a repeat visit as already satisfied, rather
    /// than recursing forever.
    fn is_auto_generatable(
        target: &FieldTarget,
        entities_by_name: &std::collections::HashMap<String, &EntityDecl>,
        type_variants: &std::collections::HashMap<String, Vec<VariantInfo>>,
        entity_names: &std::collections::HashSet<String>,
        type_names: &std::collections::HashSet<String>,
        scalar_names: &std::collections::HashSet<String>,
        seen: &mut std::collections::HashSet<String>,
    ) -> Result<(), String> {
        match target {
            FieldTarget::Scalar { name } => Err(format!(
                "`{name}` is a scalar, and a variant payload field has no `generate(...)` of its own"
            )),
            FieldTarget::Graph { kind, name } if *kind == "SchemeEntity" => {
                if !seen.insert(name.clone()) {
                    return Ok(());
                }
                let decl = entities_by_name.get(name.as_str()).unwrap_or_else(|| {
                    panic!("scheme!: `{name}` resolved as a declared entity, but has no declaration on record")
                });
                for f in &decl.fields {
                    if f.is_opt { continue; }
                    let ftarget = FieldTarget::resolve(&f.core, entity_names, type_names, scalar_names);
                    if ftarget.is_scalar() {
                        if f.generate.is_none() {
                            return Err(format!(
                                "entity `{name}`'s required field `{}` is a scalar with no `generate(...)`",
                                f.name
                            ));
                        }
                    } else {
                        is_auto_generatable(
                            &ftarget, entities_by_name, type_variants, entity_names, type_names, scalar_names, seen,
                        ).map_err(|e| format!(
                            "entity `{name}`'s required field `{}` can't be auto-filled: {e}", f.name
                        ))?;
                    }
                }
                Ok(())
            }
            FieldTarget::Graph { kind, name } if *kind == "SchemeType" => {
                if !seen.insert(name.clone()) {
                    return Ok(());
                }
                let variants = type_variants.get(name.as_str()).unwrap_or_else(|| {
                    panic!("scheme!: `{name}` resolved as a declared type, but has no declaration on record")
                });
                let default_variant = variants.iter().find(|v| {
                    let (_, meta) = variant_name_and_meta(v);
                    meta_map(meta).get("default").map(|&x| x == "true").unwrap_or(false)
                }).ok_or_else(|| format!("type `{name}` has no variant marked `default`"))?;

                match default_variant {
                    VariantInfo::Variant { fields, .. } => {
                        let field_types: Vec<(String, String)> = match fields {
                            VariantFields::Unit => Vec::new(),
                            VariantFields::Struct(fs) => {
                                fs.iter().map(|(n, t, _)| (n.clone(), t.clone())).collect()
                            }
                            VariantFields::Tuple(ts) => {
                                ts.iter().enumerate().map(|(i, (t, _))| (i.to_string(), t.clone())).collect()
                            }
                        };
                        for (fname, ftype) in field_types {
                            let ftarget = FieldTarget::resolve(&ftype, entity_names, type_names, scalar_names);
                            is_auto_generatable(
                                &ftarget, entities_by_name, type_variants, entity_names, type_names, scalar_names, seen,
                            ).map_err(|e| format!(
                                "type `{name}`'s default variant's field `{fname}` can't be auto-filled: {e}"
                            ))?;
                        }
                        Ok(())
                    }
                    VariantInfo::Group { name: gname, .. } => {
                        let gtarget = FieldTarget::Graph { kind: "SchemeType", name: format!("{}Type", gname) };
                        is_auto_generatable(
                            &gtarget, entities_by_name, type_variants, entity_names, type_names, scalar_names, seen,
                        )
                    }
                }
            }
            _ => unreachable!("FieldTarget::Graph only ever carries \"SchemeEntity\" or \"SchemeType\""),
        }
    }

    /// Walks every `entity`/`edge` field marked `auto` and hard-panics,
    /// at generation time, unless that field's target can actually be
    /// constructed with no data supplied by the caller. Run once, eagerly,
    /// over the whole schema, before any Cypher is emitted, so that a bad
    /// `auto` field is caught up front rather than surfacing later as a
    /// silently-unfillable node.
    fn validate_auto_fields(
        entities: &[EntityDecl],
        entity_names: &std::collections::HashSet<String>,
        type_names: &std::collections::HashSet<String>,
        scalar_names: &std::collections::HashSet<String>,
        type_variants: &std::collections::HashMap<String, Vec<VariantInfo>>,
    ) {
        let entities_by_name: std::collections::HashMap<String, &EntityDecl> =
            entities.iter().map(|e| (e.name.clone(), e)).collect();

        for e in entities {
            for f in &e.fields {
                if !f.is_auto { continue; }

                let target = FieldTarget::resolve(&f.core, entity_names, type_names, scalar_names);
                if target.is_scalar() {
                    panic!(
                        "scheme!: `{}.{}` marks `auto`, but `{}` is a scalar; a scalar field generates \
                         itself by way of `generate(...)` instead, and `auto` only applies to a field \
                         targeting a declared entity or type",
                        e.name, f.name, f.core
                    );
                }

                let mut seen = std::collections::HashSet::new();
                if let Err(reason) = is_auto_generatable(
                    &target, &entities_by_name, type_variants, entity_names, type_names, scalar_names, &mut seen,
                ) {
                    panic!(
                        "scheme!: `{}.{}` marks `auto`, but can't actually be generated automatically: {reason}",
                        e.name, f.name
                    );
                }
            }
        }
    }

    // =========================================================================
    // `derive` path validation
    // =========================================================================

    /// Walks every `derive(...)` path and hard-panics, at generation
    /// time, unless it type-checks: each forward hop must be a plain
    /// field of wherever the walk has reached (which must be an
    /// entity), each inverse hop must name a plain field whose target
    /// is wherever the walk has reached, and the walk must end at the
    /// field's own declared type. Hops may not be `via` or derived
    /// fields.
    fn validate_derived_fields(
        entities: &[EntityDecl],
        entity_names: &std::collections::HashSet<String>,
        type_names: &std::collections::HashSet<String>,
        scalar_names: &std::collections::HashSet<String>,
    ) {
        let entities_by_name: std::collections::HashMap<&str, &EntityDecl> =
            entities.iter().map(|e| (e.name.as_str(), e)).collect();

        for e in entities {
            for f in &e.fields {
                let Some(hops) = &f.derive else { continue };
                let declared = FieldTarget::resolve(&f.core, entity_names, type_names, scalar_names);
                let mut current = FieldTarget::Graph { kind: "SchemeEntity", name: e.name.clone() };

                for hop in hops {
                    let hop_desc = match (&hop.entity, hop.inverse) {
                        (Some(ent), true) => format!("inverse {ent}.{}", hop.field),
                        _ => hop.field.clone(),
                    };

                    if hop.inverse {
                        let owner_name = hop.entity.as_deref().expect("parse_hops always qualifies an inverse hop");
                        let owner = entities_by_name.get(owner_name).unwrap_or_else(|| panic!(
                            "scheme!: `{}.{}`'s derive hop `{hop_desc}` names `{owner_name}`, which is not a declared entity or edge",
                            e.name, f.name
                        ));
                        let fd = owner.fields.iter().find(|x| norm(&x.name) == norm(&hop.field)).unwrap_or_else(|| panic!(
                            "scheme!: `{}.{}`'s derive hop `{hop_desc}` names `{owner_name}.{}`, which is not a declared field",
                            e.name, f.name, hop.field
                        ));
                        if fd.via_edge.is_some() || fd.derive.is_some() {
                            panic!(
                                "scheme!: `{}.{}`'s derive hop `{hop_desc}` goes through a `via` or derived field; \
                                 only plain fields may be walked",
                                e.name, f.name
                            );
                        }
                        let fd_target = FieldTarget::resolve(&fd.core, entity_names, type_names, scalar_names);
                        if fd_target != current {
                            panic!(
                                "scheme!: `{}.{}`'s derive hop `{hop_desc}` does not connect: `{owner_name}.{}` targets `{}`, \
                                 but the path has reached `{}`",
                                e.name, f.name, hop.field, fd.core,
                                match &current { FieldTarget::Graph { name, .. } | FieldTarget::Scalar { name } => name }
                            );
                        }
                        current = FieldTarget::Graph { kind: "SchemeEntity", name: owner_name.to_string() };
                    } else {
                        let here = match &current {
                            FieldTarget::Graph { kind, name } if *kind == "SchemeEntity" => name.clone(),
                            _ => panic!(
                                "scheme!: `{}.{}`'s derive hop `{hop_desc}` tries to walk a field of something that is not an entity",
                                e.name, f.name
                            ),
                        };
                        let owner = entities_by_name.get(here.as_str()).unwrap_or_else(|| panic!(
                            "scheme!: `{}.{}`'s derive path reached `{here}`, which has no declaration on record",
                            e.name, f.name
                        ));
                        let fd = owner.fields.iter().find(|x| norm(&x.name) == norm(&hop.field)).unwrap_or_else(|| panic!(
                            "scheme!: `{}.{}`'s derive hop `{hop_desc}` is not a field of `{here}`",
                            e.name, f.name
                        ));
                        if fd.via_edge.is_some() || fd.derive.is_some() {
                            panic!(
                                "scheme!: `{}.{}`'s derive hop `{hop_desc}` goes through a `via` or derived field; \
                                 only plain fields may be walked",
                                e.name, f.name
                            );
                        }
                        current = FieldTarget::resolve(&fd.core, entity_names, type_names, scalar_names);
                    }
                }

                if current != declared {
                    panic!(
                        "scheme!: `{}.{}` is declared as `{}`, but its derive path ends at `{}`",
                        e.name, f.name, f.core,
                        match &current { FieldTarget::Graph { name, .. } | FieldTarget::Scalar { name } => name }
                    );
                }
            }
        }
    }

    // =========================================================================
    // `within` restriction validation
    // =========================================================================

    /// Walks every `within Owner.list` restriction and hard-panics, at
    /// generation time, unless it type-checks. `Owner` resolves first
    /// against a field of the owning entity itself (a lowercase sibling
    /// field, whose own declared target then supplies the actual owner
    /// entity), and failing that against a declared entity name
    /// outright; a scope matching neither is a hard panic. Either way,
    /// `list` must name a plain (non-`via`, non-derived), list-shaped
    /// (`[Type]`) field of the resolved owner entity, whose own element
    /// type is exactly this field's declared target — anything else,
    /// including a `list` that does not exist at all on the owner, is a
    /// hard panic.
    fn validate_within_fields(
        entities: &[EntityDecl],
        entity_names: &std::collections::HashSet<String>,
        type_names: &std::collections::HashSet<String>,
        scalar_names: &std::collections::HashSet<String>,
    ) {
        let entities_by_name: std::collections::HashMap<&str, &EntityDecl> =
            entities.iter().map(|e| (e.name.as_str(), e)).collect();

        for e in entities {
            for f in &e.fields {
                let Some(w) = &f.within else { continue };

                // `ref` (without which `within` is already rejected in
                // `parse_fields`) is only ever legal on a field whose
                // target is a declared entity/edge or type, never a
                // scalar; `within` inherits that same requirement.
                let declared = FieldTarget::resolve(&f.core, entity_names, type_names, scalar_names);
                if declared.is_scalar() {
                    panic!(
                        "scheme!: `{}.{}` marks `ref within {}.{}`, but `{}` is a scalar; \
                         `ref`/`within` only make sense on a field targeting a declared entity",
                        e.name, f.name, w.scope, w.list, f.core
                    );
                }

                // Resolve `Owner`: a sibling field of `e` first, since a
                // lowercase name is meant to read as "the entity that
                // field points to", and only after that a bare declared
                // entity name.
                let owner_name: String = if let Some(sibling) = e.fields.iter().find(|sf| norm(&sf.name) == norm(&w.scope)) {
                    if sibling.via_edge.is_some() || sibling.derive.is_some() {
                        panic!(
                            "scheme!: `{}.{}`'s `within {}.{}` names the sibling field `{}`, but it is a `via` \
                             or derived field; `within`'s scope must be a plain field",
                            e.name, f.name, w.scope, w.list, sibling.name
                        );
                    }
                    let sibling_target = FieldTarget::resolve(&sibling.core, entity_names, type_names, scalar_names);
                    match sibling_target {
                        FieldTarget::Graph { kind: "SchemeEntity", name } => name,
                        _ => panic!(
                            "scheme!: `{}.{}`'s `within {}.{}` names the sibling field `{}`, but it targets `{}`, \
                             which is not a declared entity; `within`'s scope must resolve to one",
                            e.name, f.name, w.scope, w.list, sibling.name, sibling.core
                        ),
                    }
                } else if entity_names.contains(&w.scope) {
                    w.scope.clone()
                } else {
                    panic!(
                        "scheme!: `{}.{}`'s `within {}.{}` names `{}`, which is neither a field of `{}` \
                         nor a declared entity",
                        e.name, f.name, w.scope, w.list, w.scope, e.name
                    );
                };

                let owner = entities_by_name.get(owner_name.as_str()).unwrap_or_else(|| panic!(
                    "scheme!: `{}.{}`'s `within {}.{}` resolved to `{owner_name}`, which has no declaration on record",
                    e.name, f.name, w.scope, w.list
                ));
                let list_field = owner.fields.iter().find(|lf| norm(&lf.name) == norm(&w.list)).unwrap_or_else(|| panic!(
                    "scheme!: `{}.{}`'s `within {}.{}` names `{owner_name}.{}`, which is not a declared field",
                    e.name, f.name, w.scope, w.list, w.list
                ));
                if list_field.via_edge.is_some() || list_field.derive.is_some() {
                    panic!(
                        "scheme!: `{}.{}`'s `within {}.{}` names `{owner_name}.{}`, but it is a `via` or derived \
                         field; `within` must restrict membership in a plain, stored list",
                        e.name, f.name, w.scope, w.list, list_field.name
                    );
                }
                if !list_field.is_vec {
                    panic!(
                        "scheme!: `{}.{}`'s `within {}.{}` names `{owner_name}.{}`, which is not a list (`[{}]`); \
                         `within` restricts membership in a list field",
                        e.name, f.name, w.scope, w.list, list_field.name, list_field.core
                    );
                }
                let list_target = FieldTarget::resolve(&list_field.core, entity_names, type_names, scalar_names);
                if list_target != declared {
                    panic!(
                        "scheme!: `{}.{}` is declared as `{}`, but `within {}.{}` names `{owner_name}.{}`, \
                         whose own element type is `{}`; the two must match",
                        e.name, f.name, f.core, w.scope, w.list, list_field.name, list_field.core
                    );
                }
            }
        }
    }

    // =========================================================================
    // Cypher generation for entity / edge declarations
    // =========================================================================

    /// Generates the Cypher for a single `entity` or `edge` declaration's
    /// fields. The node itself is not made here; every entity/edge
    /// skeleton is made once, in bulk, under the "Entity skeletons"
    /// heading of the main orchestration below.
    fn generate_entity_cypher(
        entity: &EntityDecl,
        entity_names: &std::collections::HashSet<String>,
        type_names: &std::collections::HashSet<String>,
        scalar_names: &std::collections::HashSet<String>,
    ) -> String {
        let mut output = String::new();
        output.push_str(&format!("// {}\n\n", entity.name));

        if entity.fields.is_empty() {
            return output;
        }

        let mut targets: Vec<(String, FieldTarget)> = Vec::new();
        let mut scalar_counter = 0usize;
        let mut graph_counter = 0usize;

        struct Resolved<'a> {
            field: &'a FieldDecl,
            var_name: String,
            edge_var: Option<String>,
        }

        let mut resolved: Vec<Resolved> = Vec::new();

        for f in &entity.fields {
            let target = FieldTarget::resolve(&f.core, entity_names, type_names, scalar_names);

            if f.is_kind && !matches!(target, FieldTarget::Graph { kind: "SchemeType", .. }) {
                panic!(
                    "scheme!: `{}`'s `kind` field `{}` must name a declared `type`, not `{}`",
                    entity.name, f.name, f.core
                );
            }
            if let Some(r#gen) = &f.generate {
                if !target.is_scalar() {
                    panic!(
                        "scheme!: `{}`'s field `{}` marks `generate(\"{gen}\")`, but `{}` is not a declared scalar",
                        entity.name, f.name, f.core
                    );
                }
            }
            if f.is_ref && target.is_scalar() {
                panic!(
                    "scheme!: `{}`'s field `{}` marks `ref`, but `{}` is a scalar; `ref` only makes sense on a \
                     field targeting a declared entity, since a scalar has no identity to look up by",
                    entity.name, f.name, f.core
                );
            }

            let var_name = get_or_add_target(&mut targets, target.clone(), &mut scalar_counter, &mut graph_counter);

            let edge_var = if let Some(edge_name) = &f.via_edge {
                if target.is_scalar() {
                    panic!(
                        "scheme!: `{}`'s field `{}` uses `via`, but `{}` does not resolve to a declared entity or type",
                        entity.name, f.name, f.core
                    );
                }
                let edge_target = FieldTarget::Graph { kind: "SchemeEntity", name: edge_name.clone() };
                Some(get_or_add_target(&mut targets, edge_target, &mut scalar_counter, &mut graph_counter))
            } else {
                None
            };

            resolved.push(Resolved { field: f, var_name, edge_var });
        }

        for (var, target) in targets.iter().filter(|(_, t)| t.is_scalar()) {
            output.push_str(&target.merge_line(var));
        }
        if targets.iter().any(|(_, t)| t.is_scalar()) {
            output.push_str("WITH *\n");
        }

        let mut match_parts = vec![
            format!("(owner:SchemeEntity {{name:\"{}\", {SK}}})", escape_cypher_str(&entity.name))
        ];
        for (var, target) in targets.iter().filter(|(_, t)| !t.is_scalar()) {
            match_parts.push(target.pattern(var));
        }
        output.push_str("MATCH ");
        output.push_str(&match_parts.join(",\n      "));
        output.push('\n');

        let mut create_clauses: Vec<String> = Vec::new();
        for r in &resolved {
            let f = r.field;
            let (cardinality, optional) = (if f.is_vec { "many" } else { "one" }, f.is_opt);

            let mut props = vec![
                format!("name:\"{}\"", escape_cypher_str(&to_camel_case(&f.name))),
                format!("cardinality:\"{cardinality}\""),
                format!("optional:{}", optional),
            ];
            if r.edge_var.is_some() {
                props.push("via:true".to_string());
            }
            if f.is_identify {
                props.push("identify:true".to_string());
            }
            if f.is_auto {
                props.push("auto:true".to_string());
            }
            if f.is_kind {
                props.push("kind:true".to_string());
            }
            if f.is_ref {
                props.push("ref:true".to_string());
            }
            if let Some(w) = &f.within {
                props.push("within:true".to_string());
                props.push(format!("withinScope:\"{}\"", escape_cypher_str(&w.scope)));
                props.push(format!("withinList:\"{}\"", escape_cypher_str(&to_camel_case(&w.list))));
            }
            if let Some(r#gen) = &f.generate {
                props.push(format!("generate:\"{}\"", escape_cypher_str(r#gen)));
            }
            if let Some(hops) = &f.derive {
                let path: Vec<String> = hops.iter().map(|h| {
                    let field = to_camel_case(&h.field);
                    let step = match (&h.entity, h.inverse) {
                        (Some(ent), true) => format!("^{ent}.{field}"),
                        _ => field,
                    };
                    format!("\"{}\"", escape_cypher_str(&step))
                }).collect();
                props.push("derived:true".to_string());
                props.push(format!("path:[{}]", path.join(", ")));
            }
            if let Some(desc) = &f.description {
                props.push(format!("description:\"{}\"", escape_cypher_str(desc)));
            }

            let field_target_var: &str = r.edge_var.as_deref().unwrap_or(&r.var_name);
            create_clauses.push(format!(
                "MERGE (owner)-[:HAS_FIELD {{{}}}]->({field_target_var})",
                props.join(", ")
            ));
            if let Some(edge_var) = &r.edge_var {
                create_clauses.push(format!("MERGE ({edge_var})-[:HAS_TARGET]->({})", r.var_name));
            }
        }

        output.push_str(&create_clauses.join("\n"));
        output.push_str(";\n\n");

        output
    }

    // =========================================================================
    // Cypher generation for derived-field hop chains
    // =========================================================================

    /// One resolved step of a derived field's `derive(...)` path, ready
    /// to be emitted as its own `:SchemeHop` node: which way it walks,
    /// the camelCase name of the field it walks through, how many
    /// results that step may fan out to, whether it may come up empty,
    /// and the two schema nodes (owner-side and target-side, in the
    /// order the path is written) it connects.
    struct HopInfo {
        direction: &'static str,
        property: String,
        cardinality: &'static str,
        optional: bool,
        from: FieldTarget,
        to: FieldTarget,
    }

    /// Re-walks `hops`, exactly as `validate_derived_fields` already
    /// has, collecting each step's direction, field, cardinality,
    /// optionality, and endpoints — everything `generate_derived_paths_cypher`
    /// needs to build that field's own hop chain. This is only ever
    /// called after `validate_derived_fields` has passed over the whole
    /// schema, so every hop here is already known to connect and
    /// type-check; the panics below exist only as a backstop should that
    /// invariant ever be broken by a future change, not as this
    /// function's real line of defense.
    fn resolve_derive_hops(
        owner_entity: &str,
        hops: &[Hop],
        entities_by_name: &std::collections::HashMap<&str, &EntityDecl>,
        entity_names: &std::collections::HashSet<String>,
        type_names: &std::collections::HashSet<String>,
        scalar_names: &std::collections::HashSet<String>,
    ) -> Vec<HopInfo> {
        let mut result = Vec::with_capacity(hops.len());
        let mut current = FieldTarget::Graph { kind: "SchemeEntity", name: owner_entity.to_string() };

        for hop in hops {
            if hop.inverse {
                let owner_name = hop.entity.as_deref()
                    .expect("scheme!: parse_hops always qualifies an inverse hop with its owning entity");
                let owner = entities_by_name.get(owner_name).unwrap_or_else(|| panic!(
                    "scheme!: derive hop names `{owner_name}`, which is not a declared entity or edge"
                ));
                // Confirms the field still exists; its own target isn't
                // needed here since an inverse hop's landing point is
                // `owner_name` itself, not that field's forward target.
                owner.fields.iter().find(|x| norm(&x.name) == norm(&hop.field)).unwrap_or_else(|| panic!(
                    "scheme!: derive hop names `{owner_name}.{}`, which is not a declared field", hop.field
                ));

                let from = current.clone();
                let to = FieldTarget::Graph { kind: "SchemeEntity", name: owner_name.to_string() };
                result.push(HopInfo {
                    direction: "inverse",
                    property: to_camel_case(&hop.field),
                    // Nothing bounds how many owners may reference the
                    // very same target through a single-valued field, so
                    // a reverse walk is always potentially many —
                    // regardless of the forward field's own declared
                    // cardinality.
                    cardinality: "many",
                    // Likewise, a reverse lookup may simply find no
                    // referrer at all; there is no forward `opt` to read
                    // this off of, so it is always potentially empty.
                    optional: true,
                    from,
                    to: to.clone(),
                });
                current = to;
            } else {
                let here = match &current {
                    FieldTarget::Graph { kind, name } if *kind == "SchemeEntity" => name.clone(),
                    _ => panic!(
                        "scheme!: derive hop `{}` tries to walk a field of something that is not an entity",
                        hop.field
                    ),
                };
                let owner = entities_by_name.get(here.as_str()).unwrap_or_else(|| panic!(
                    "scheme!: derive path reached `{here}`, which has no declaration on record"
                ));
                let fd = owner.fields.iter().find(|x| norm(&x.name) == norm(&hop.field)).unwrap_or_else(|| panic!(
                    "scheme!: derive hop `{}` is not a field of `{here}`", hop.field
                ));
                let target = FieldTarget::resolve(&fd.core, entity_names, type_names, scalar_names);

                let from = current.clone();
                result.push(HopInfo {
                    direction: "forward",
                    property: to_camel_case(&hop.field),
                    cardinality: if fd.is_vec { "many" } else { "one" },
                    optional: fd.is_opt,
                    from,
                    to: target.clone(),
                });
                current = target;
            }
        }

        result
    }

    /// Generates the Cypher for every derived field's own hop chain: a
    /// dedicated, per-field run of `:SchemeHop` nodes, linked from the
    /// owning entity by `HAS_DERIVED_PATH` and chained to one another by
    /// `NEXT`, each one carrying its own `direction`/`property`/
    /// `cardinality`/`optional` and pointing `FROM`/`TO` the shared
    /// schema node it walks between.
    ///
    /// A hop node is never shared between two derived fields, even when
    /// their paths pass through the very same schema node at the very
    /// same position (one entity's path routing through `Media` on its
    /// way to `Artifact`, another's through `Media` on its way somewhere
    /// else): each hop's `MERGE` key is `{scheme, owner, field, order}`
    /// — the declaring field and this hop's place within *that* field's
    /// own path, never the hop's structural content — so two paths that
    /// converge on, or diverge from, the same shared node can never be
    /// mistaken for one another when a consumer walks `NEXT` to find out
    /// what comes after. This is additional to, and does not replace,
    /// the flat `path` string and `derived:true` already recorded on the
    /// derived field's own `HAS_FIELD` relationship by
    /// `generate_entity_cypher`: that remains the cheap, human-legible
    /// summary of "what does this field resolve to, and how", while the
    /// chain built here is what a consumer actually executing the walk
    /// should follow instead of re-deriving each hop's cardinality,
    /// optionality, and endpoints by hand.
    fn generate_derived_paths_cypher(
        entities: &[EntityDecl],
        entity_names: &std::collections::HashSet<String>,
        type_names: &std::collections::HashSet<String>,
        scalar_names: &std::collections::HashSet<String>,
    ) -> String {
        let mut output = String::new();
        let entities_by_name: std::collections::HashMap<&str, &EntityDecl> =
            entities.iter().map(|e| (e.name.as_str(), e)).collect();

        for e in entities {
            for f in &e.fields {
                let Some(hops) = &f.derive else { continue };

                let field_name = to_camel_case(&f.name);
                let steps = resolve_derive_hops(&e.name, hops, &entities_by_name, entity_names, type_names, scalar_names);

                output.push_str(&format!("// {}.{} (derived path)\n\n", e.name, f.name));
                output.push_str(&format!(
                    "MATCH (owner:SchemeEntity {{name:\"{}\", {SK}}})\n",
                    escape_cypher_str(&e.name)
                ));
                output.push_str(&format!(
                    "MERGE (owner)-[:HAS_DERIVED_PATH {{name:\"{}\"}}]->(p0:SchemeHop {{{SK}, owner:\"{}\", field:\"{}\", order:0}})\n",
                    escape_cypher_str(&field_name),
                    escape_cypher_str(&e.name),
                    escape_cypher_str(&field_name),
                ));

                for (idx, step) in steps.iter().enumerate() {
                    let pvar = format!("p{idx}");
                    output.push_str(&format!(
                        "SET {pvar}.direction = \"{}\", {pvar}.property = \"{}\", {pvar}.cardinality = \"{}\", {pvar}.optional = {}\n",
                        step.direction,
                        escape_cypher_str(&step.property),
                        step.cardinality,
                        step.optional,
                    ));
                    output.push_str("WITH *\n");

                    let from_var = format!("{pvar}from");
                    let to_var = format!("{pvar}to");
                    output.push_str(&format!(
                        "MATCH {}, {}\n",
                        hop_node_pattern(&from_var, &step.from),
                        hop_node_pattern(&to_var, &step.to),
                    ));
                    output.push_str(&format!("MERGE ({pvar})-[:FROM]->({from_var})\n"));
                    output.push_str(&format!("MERGE ({pvar})-[:TO]->({to_var})\n"));

                    if idx + 1 < steps.len() {
                        output.push_str(&format!(
                            "MERGE ({pvar})-[:NEXT]->(p{}:SchemeHop {{{SK}, owner:\"{}\", field:\"{}\", order:{}}})\n",
                            idx + 1,
                            escape_cypher_str(&e.name),
                            escape_cypher_str(&field_name),
                            idx + 1,
                        ));
                    }
                }

                output.push_str(";\n\n");
            }
        }

        output
    }

    // =========================================================================
    // Cypher generation for `type` declarations
    // =========================================================================

    fn generate_type_cypher(
        name: &str,
        meta: &[(String, String)],
        body: &[String],
        entity_names: &std::collections::HashSet<String>,
        type_names: &std::collections::HashSet<String>,
        scalar_names: &std::collections::HashSet<String>,
    ) -> String {
        let m = meta_map(meta);
        let description = m.get("description").copied().unwrap_or("");
        let display = m.get("display").copied().unwrap_or("");
        let exhaustive = m.get("exhaustive").map(|&v| v == "true").unwrap_or(false);
        let type_name = format!("{}Type", name);

        let variants = parse_variant_list(body);
        generate_variant_cypher(&type_name, &variants, description, display, exhaustive, true, entity_names, type_names, scalar_names)
    }

    fn generate_variant_cypher(
        type_name: &str,
        variants: &[VariantInfo],
        description: &str,
        display: &str,
        exhaustive: bool,
        is_top_level: bool,
        entity_names: &std::collections::HashSet<String>,
        type_names: &std::collections::HashSet<String>,
        scalar_names: &std::collections::HashSet<String>,
    ) -> String {
        let mut output = String::new();

        for v in variants {
            if let VariantInfo::Group { name, meta, children } = v {
                let m = meta_map(meta);
                let child_type_name = format!("{}Type", name);
                let child_desc = m.get("description").unwrap_or(&"");
                let child_display = m.get("display").unwrap_or(&"");
                let child_exhaustive = m.get("exhaustive").map(|&v| v == "true").unwrap_or(false);

                output.push_str(&generate_variant_cypher(
                    &child_type_name, children, child_desc, child_display, child_exhaustive, false,
                    entity_names, type_names, scalar_names,
                ));
            }
        }

        if is_top_level {
            output.push_str(&format!("// {}\n\n", type_name));
        } else {
            output.push_str(&format!(
                "// {}\nMERGE (n:SchemeType {{{SK}, name:\"{}\"}})\nSET n.exhaustive = {}, n.description = {}, n.display = {};\n\n",
                type_name,
                escape_cypher_str(type_name),
                exhaustive,
                cypher_string_literal(description),
                cypher_string_literal(display)
            ));
        }

        for v in variants {
            match v {
                VariantInfo::Variant { name: vname, meta, fields } => {
                    let m = meta_map(meta);
                    let vdesc = m.get("description").unwrap_or(&"");
                    let vdisplay = m.get("display").unwrap_or(&"");
                    let is_default = m.get("default").map(|&v| v == "true").unwrap_or(false);

                    // `description` and `display` stay on the variant's own
                    // node, since they describe the variant itself
                    // regardless of which parent points at it. `default`,
                    // by contrast, is a property of this particular
                    // parent/child edge (a variant could in principle be
                    // the default under one parent and not another, were
                    // it ever reachable from more than one), and so is
                    // carried on the `HAS_TYPE` relationship instead.
                    let mut node_props = String::new();
                    if !vdesc.is_empty() {
                        node_props.push_str(&format!(", description:\"{}\"", escape_cypher_str(vdesc)));
                    }
                    if !vdisplay.is_empty() {
                        node_props.push_str(&format!(", display:\"{}\"", escape_cypher_str(vdisplay)));
                    }
                    let rel_props = if is_default { " {default:true}" } else { "" };

                    match fields {
                        VariantFields::Unit => {
                            output.push_str(&format!(
                                "MATCH (parent:SchemeType {{name:\"{}\", {SK}}})\n\
                                 MERGE (:SchemeType {{{SK}, name:\"{}\"{}}})<-[:HAS_TYPE{}]-(parent);\n\n",
                                escape_cypher_str(type_name),
                                escape_cypher_str(vname),
                                node_props,
                                rel_props
                            ));
                        }
                        VariantFields::Struct(fs) => {
                            let mut targets: Vec<(String, FieldTarget)> = Vec::new();
                            let mut scalar_counter = 0usize;
                            let mut graph_counter = 0usize;

                            for (fname, ftype, is_ref) in fs {
                                let target = FieldTarget::resolve(ftype, entity_names, type_names, scalar_names);
                                if *is_ref && target.is_scalar() {
                                    panic!(
                                        "scheme!: variant `{vname}`'s field `{fname}` marks `ref`, but `{ftype}` is a \
                                         scalar; `ref` only makes sense on a field targeting a declared entity, since \
                                         a scalar has no identity to look up by"
                                    );
                                }
                                get_or_add_target(&mut targets, target, &mut scalar_counter, &mut graph_counter);
                            }

                            output.push_str(&format!(
                                "MATCH (parent:SchemeType {{name:\"{}\", {SK}}})\n",
                                escape_cypher_str(type_name)
                            ));
                            let has_scalar_targets = targets.iter().any(|(_, t)| t.is_scalar());
                            for (var, target) in targets.iter().filter(|(_, t)| t.is_scalar()) {
                                output.push_str(&target.merge_line(var));
                            }
                            if has_scalar_targets {
                                output.push_str("WITH *\n");
                            }
                            for (var, target) in targets.iter().filter(|(_, t)| !t.is_scalar()) {
                                output.push_str(&target.match_line(var));
                            }

                            output.push_str(&format!(
                                "MERGE (v:SchemeType {{{SK}, name:\"{}\"{}}})<-[:HAS_TYPE{}]-(parent)\n",
                                escape_cypher_str(vname),
                                node_props,
                                rel_props
                            ));

                            for (fname, ftype, is_ref) in fs {
                                let target = FieldTarget::resolve(ftype, entity_names, type_names, scalar_names);
                                let var_name = targets.iter()
                                    .find(|(_, t)| t == &target)
                                    .map(|(v, _)| v.clone())
                                    .unwrap_or_else(|| "tgt".to_string());
                                let ref_prop = if *is_ref { ", ref:true" } else { "" };

                                output.push_str(&format!(
                                    "MERGE (v)-[:HAS_FIELD {{name:\"{}\", cardinality:\"one\", optional:false{}}}]->({var_name})\n",
                                    escape_cypher_str(&to_camel_case(fname)), ref_prop
                                ));
                            }
                            output.push_str(";\n\n");
                        }
                        VariantFields::Tuple(ts) => {
                            let mut targets: Vec<(String, FieldTarget)> = Vec::new();
                            let mut scalar_counter = 0usize;
                            let mut graph_counter = 0usize;

                            for (ftype, is_ref) in ts {
                                let target = FieldTarget::resolve(ftype, entity_names, type_names, scalar_names);
                                if *is_ref && target.is_scalar() {
                                    panic!(
                                        "scheme!: variant `{vname}`'s field `{ftype}` marks `ref`, but it is a \
                                         scalar; `ref` only makes sense on a field targeting a declared entity, \
                                         since a scalar has no identity to look up by"
                                    );
                                }
                                get_or_add_target(&mut targets, target, &mut scalar_counter, &mut graph_counter);
                            }

                            output.push_str(&format!(
                                "MATCH (parent:SchemeType {{name:\"{}\", {SK}}})\n",
                                escape_cypher_str(type_name)
                            ));
                            let has_scalar_targets = targets.iter().any(|(_, t)| t.is_scalar());
                            for (var, target) in targets.iter().filter(|(_, t)| t.is_scalar()) {
                                output.push_str(&target.merge_line(var));
                            }
                            if has_scalar_targets {
                                output.push_str("WITH *\n");
                            }
                            for (var, target) in targets.iter().filter(|(_, t)| !t.is_scalar()) {
                                output.push_str(&target.match_line(var));
                            }

                            output.push_str(&format!(
                                "MERGE (v:SchemeType {{{SK}, name:\"{}\"{}}})<-[:HAS_TYPE{}]-(parent)\n",
                                escape_cypher_str(vname),
                                node_props,
                                rel_props
                            ));

                            for (idx, (ftype, is_ref)) in ts.iter().enumerate() {
                                let target = FieldTarget::resolve(ftype, entity_names, type_names, scalar_names);
                                let var_name = targets.iter()
                                    .find(|(_, t)| t == &target)
                                    .map(|(v, _)| v.clone())
                                    .unwrap_or_else(|| "tgt".to_string());
                                let ref_prop = if *is_ref { ", ref:true" } else { "" };

                                output.push_str(&format!(
                                    "MERGE (v)-[:HAS_FIELD {{name:\"{}\", cardinality:\"one\", optional:false{}}}]->({var_name})\n",
                                    idx, ref_prop
                                ));
                            }
                            output.push_str(";\n\n");
                        }
                    }
                }
                VariantInfo::Group { name: gname, meta, .. } => {
                    let m = meta_map(meta);
                    let is_default = m.get("default").map(|&v| v == "true").unwrap_or(false);
                    let child_type_name = format!("{}Type", gname);

                    output.push_str(&format!(
                        "MATCH (parent:SchemeType {{name:\"{}\", {SK}}}), (child:SchemeType {{name:\"{}\", {SK}}})\n",
                        escape_cypher_str(type_name),
                        escape_cypher_str(&child_type_name)
                    ));

                    // Only `default` belongs on the `HAS_TYPE` edge here,
                    // exactly as for a plain variant above: `description`
                    // and `display` describe the group itself, not this
                    // particular parent/child relationship, and are
                    // already set on the group's own node by the recursive
                    // `generate_variant_cypher` call above.
                    if is_default {
                        output.push_str("MERGE (child)<-[:HAS_TYPE {default:true}]-(parent);\n\n");
                    } else {
                        output.push_str("MERGE (child)<-[:HAS_TYPE]-(parent);\n\n");
                    }
                }
            }
        }

        output
    }

    // =========================================================================
    // Cypher generation for `trigger` declarations
    // =========================================================================

    fn graph_endpoint(target: &FieldTarget, context: &str) -> (&'static str, String) {
        match target {
            FieldTarget::Graph { kind, name } => (*kind, name.clone()),
            FieldTarget::Scalar { name } => panic!(
                "scheme!: {context} resolves to the scalar `{name}`, but a trigger's endpoints must be declared entities or types"
            ),
        }
    }

    fn generate_trigger_cypher(
        triggers: &[TriggerDecl],
        entities: &[EntityDecl],
        entity_names: &std::collections::HashSet<String>,
        type_names: &std::collections::HashSet<String>,
        scalar_names: &std::collections::HashSet<String>,
    ) -> String {
        let mut output = String::new();

        let entities_by_name: std::collections::HashMap<&str, &EntityDecl> =
            entities.iter().map(|e| (e.name.as_str(), e)).collect();

        // An edge may be reached by `via` from one field only, so the
        // owning entity and field can be recovered unambiguously.
        let mut via_usage: std::collections::HashMap<String, (String, String)> = std::collections::HashMap::new();
        for e in entities {
            for f in &e.fields {
                if let Some(edge) = &f.via_edge {
                    if let Some((prev_owner, prev_field)) = via_usage.get(edge) {
                        panic!(
                            "scheme!: edge `{edge}` is used as a `via` target by both `{prev_owner}.{prev_field}` \
                             and `{}.{}`; an edge may only ever be reached through one field",
                            e.name, f.name
                        );
                    }
                    via_usage.insert(edge.clone(), (e.name.clone(), f.name.clone()));
                }
            }
        }

        let mut kind_field_of_edge: std::collections::HashMap<String, FieldDecl> = std::collections::HashMap::new();
        for e in entities {
            if e.is_edge {
                if let Some(f) = e.fields.iter().find(|f| f.is_kind) {
                    kind_field_of_edge.insert(e.name.clone(), f.clone());
                }
            }
        }

        let mut triggers_by_edge: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        let mut triggers_by_on: std::collections::HashMap<(String, String, String), String> = std::collections::HashMap::new();

        for t in triggers {
            match t {
                TriggerDecl::Via { label, edge } => {
                    if let Some(prev) = triggers_by_edge.get(edge) {
                        panic!("scheme!: both `{prev}` and `{label}` are defined as triggers for the edge `{edge}`; an edge may only carry one trigger");
                    }
                    triggers_by_edge.insert(edge.clone(), label.clone());

                    let (from_entity, from_field) = via_usage.get(edge).unwrap_or_else(|| panic!(
                        "scheme!: trigger `{label}` names the edge `{edge}`, but no field anywhere uses `via {edge}`"
                    ));
                    let owning_field = entities_by_name[from_entity.as_str()]
                        .fields.iter().find(|f| &f.name == from_field)
                        .expect("via_usage only ever records a field that actually exists");

                    let to_target = FieldTarget::resolve(&owning_field.core, entity_names, type_names, scalar_names);
                    let (to_kind, to_name) = graph_endpoint(&to_target, &format!("trigger `{label}`'s edge `{edge}`"));

                    let kind_field = kind_field_of_edge.get(edge);
                    let kind_type_name = kind_field.map(|kf| {
                        let kind_target = FieldTarget::resolve(&kf.core, entity_names, type_names, scalar_names);
                        graph_endpoint(&kind_target, &format!("trigger `{label}`'s kind field `{}`", kf.name)).1
                    });

                    let mut match_parts = vec![
                        format!("(edge:SchemeEntity {{name:\"{}\", {SK}}})", escape_cypher_str(edge)),
                        format!("(from:SchemeEntity {{name:\"{}\", {SK}}})", escape_cypher_str(from_entity)),
                        format!("(to:{to_kind} {{name:\"{}\", {SK}}})", escape_cypher_str(&to_name)),
                    ];
                    if let Some(kt) = &kind_type_name {
                        match_parts.push(format!("(kind:SchemeType {{name:\"{}\", {SK}}})", escape_cypher_str(kt)));
                    }

                    output.push_str(&format!("// {label}\n\n"));
                    output.push_str("MATCH ");
                    output.push_str(&match_parts.join(",\n      "));
                    output.push('\n');
                    // Both trigger shapes record their label under the
                    // same property, `name` (previously this branch used
                    // `label` while the `on`-form below used `name` -- an
                    // inconsistency that made a single, shape-agnostic
                    // server-side lookup impossible; now fixed). The
                    // `FROM`/`TO` relationships each carry the connection's
                    // owning field, as `field`, in exactly the manner a
                    // `HAS_FIELD` relationship carries its own field's
                    // camelCase `name` -- here there is only one such field
                    // (an edge is reachable through one field only), so
                    // both ends record it for a consumer that wants to
                    // recover "which field made this connection" without
                    // having to know it's a `via`-form trigger to do so.
                    output.push_str(&format!(
                        "MERGE (t:SchemeTrigger {{{SK}, name:\"{}\"}})\n\
                         SET t.via = true\n\
                         MERGE (t)-[:ON_EDGE]->(edge)\n\
                         MERGE (t)-[:FROM {{field:\"{}\"}}]->(from)\n\
                         MERGE (t)-[:TO {{field:\"{}\"}}]->(to)\n",
                        escape_cypher_str(label),
                        escape_cypher_str(&to_camel_case(from_field)),
                        escape_cypher_str(&to_camel_case(from_field))
                    ));
                    if let Some(kf) = kind_field {
                        output.push_str(&format!(
                            "MERGE (t)-[:HAS_KIND {{property:\"{}\"}}]->(kind)",
                            escape_cypher_str(&to_camel_case(&kf.name))
                        ));
                    } else {
                        output.pop(); // drop the trailing newline before the semicolon
                    }
                    output.push_str(";\n\n");
                }
                TriggerDecl::On { label, entity, from_field, to_field, kind } => {
                    let key = (entity.clone(), from_field.clone(), to_field.clone());
                    if let Some(prev) = triggers_by_on.get(&key) {
                        panic!(
                            "scheme!: both `{prev}` and `{label}` are defined as triggers for `{entity}.{from_field}`/`{to_field}`; \
                             that pair may only carry one trigger"
                        );
                    }
                    triggers_by_on.insert(key, label.clone());

                    let owner = entities_by_name.get(entity.as_str()).unwrap_or_else(|| panic!(
                        "scheme!: trigger `{label}` names `{entity}`, which is not a declared entity or edge"
                    ));
                    let from_decl = owner.fields.iter().find(|f| &f.name == from_field).unwrap_or_else(|| panic!(
                        "scheme!: trigger `{label}` names `{entity}.{from_field}`, which is not a declared field"
                    ));
                    let to_decl = owner.fields.iter().find(|f| &f.name == to_field).unwrap_or_else(|| panic!(
                        "scheme!: trigger `{label}` names `{entity}.{to_field}`, which is not a declared field"
                    ));
                    if from_decl.via_edge.is_some() || to_decl.via_edge.is_some() {
                        panic!(
                            "scheme!: trigger `{label}` names a `via` field; an `on` trigger connects two direct \
                             references, not one mediated by an edge (use `trigger ... via ...` for that instead)"
                        );
                    }

                    let from_target = FieldTarget::resolve(&from_decl.core, entity_names, type_names, scalar_names);
                    let to_target = FieldTarget::resolve(&to_decl.core, entity_names, type_names, scalar_names);
                    let (from_kind, from_name) = graph_endpoint(&from_target, &format!("trigger `{label}`'s `from` field"));
                    let (to_kind, to_name) = graph_endpoint(&to_target, &format!("trigger `{label}`'s `to` field"));

                    // An `on` trigger has no edge entity to carry a
                    // `kind`-marked field, so its discriminant, if any,
                    // comes from an explicit `(kind = TypeName)` on the
                    // trigger itself. Where some field of the owning
                    // entity happens to hold that very type, that field's
                    // camelCase name is recorded as the `HAS_KIND` edge's
                    // `property`, exactly as the `via` form does; where
                    // none does, the `HAS_KIND` edge is still recorded,
                    // simply without a `property`.
                    let kind_info: Option<(String, Option<String>)> = kind.as_ref().map(|kind_name| {
                        let kind_target = FieldTarget::resolve(kind_name, entity_names, type_names, scalar_names);
                        let (resolved_kind, resolved_name) = graph_endpoint(
                            &kind_target,
                            &format!("trigger `{label}`'s `kind`"),
                        );
                        if resolved_kind != "SchemeType" {
                            panic!(
                                "scheme!: trigger `{label}`'s `kind` names `{kind_name}`, which is not a declared `type`"
                            );
                        }
                        let property = owner.fields.iter()
                            .find(|f| FieldTarget::resolve(&f.core, entity_names, type_names, scalar_names) == kind_target)
                            .map(|f| to_camel_case(&f.name));
                        (resolved_name, property)
                    });

                    let mut match_parts = vec![
                        format!("(owner:SchemeEntity {{name:\"{}\", {SK}}})", escape_cypher_str(entity)),
                        format!("(from:{from_kind} {{name:\"{}\", {SK}}})", escape_cypher_str(&from_name)),
                        format!("(to:{to_kind} {{name:\"{}\", {SK}}})", escape_cypher_str(&to_name)),
                    ];
                    if let Some((kind_name, _)) = &kind_info {
                        match_parts.push(format!("(kind:SchemeType {{name:\"{}\", {SK}}})", escape_cypher_str(kind_name)));
                    }

                    output.push_str(&format!("// {label}\n\n"));
                    output.push_str("MATCH ");
                    output.push_str(&match_parts.join(",\n      "));
                    output.push('\n');
                    // `FROM`/`TO` each carry the specific field on `entity`
                    // that owns that endpoint, as `field` -- previously
                    // absent, so that two fields targeting the same type
                    // (`Relationship.person1`/`person2`, both `Person`,
                    // being the case in point) were indistinguishable from
                    // the graph alone. This is also, not incidentally, the
                    // fix for a latent bug in this exact call: `entity`,
                    // `from_field`, and `to_field` were already being
                    // formatted in below every time, but the format string
                    // itself had nowhere for the last two to land.
                    output.push_str(&format!(
                        "MERGE (t:SchemeTrigger {{{SK}, name:\"{}\", entity:\"{}\"}})\n\
                         SET t.via = false \n\
                         MERGE (t)-[:ON_ENTITY]->(owner)\n\
                         MERGE (t)-[:FROM {{field:\"{}\"}}]->(from)\n\
                         MERGE (t)-[:TO {{field:\"{}\"}}]->(to)",
                        escape_cypher_str(label),
                        escape_cypher_str(entity),
                        escape_cypher_str(&to_camel_case(from_field)),
                        escape_cypher_str(&to_camel_case(to_field)),
                    ));
                    if let Some((_, property)) = &kind_info {
                        match property {
                            Some(p) => output.push_str(&format!(
                                "\nMERGE (t)-[:HAS_KIND {{property:\"{}\"}}]->(kind)",
                                escape_cypher_str(p)
                            )),
                            None => output.push_str("\nMERGE (t)-[:HAS_KIND]->(kind)"),
                        }
                    }
                    output.push_str(";\n\n");
                }
            }
        }

        output
    }

    // =========================================================================
    // Scalar definitions
    // =========================================================================

    fn emit_scalar_definitions(scalars: &[ScalarDecl]) -> String {
        let mut output = String::new();
        output.push_str("// -----------------------------------------------------------------------------\n");
        output.push_str("// 1. Scalar definitions\n");
        output.push_str("// -----------------------------------------------------------------------------\n");

        if scalars.is_empty() {
            return output;
        }

        let rows: Vec<String> = scalars.iter().map(|s| {
            let m = meta_map(&s.meta);
            let description = m.get("description").copied().unwrap_or("");
            let display = m.get("display").copied().unwrap_or("");
            format!(
                "  {{name:\"{}\", format:\"{}\", description:{}, display:{}}}",
                escape_cypher_str(&s.name),
                escape_cypher_str(&s.format),
                cypher_string_literal(description),
                cypher_string_literal(display),
            )
        }).collect();

        output.push_str("UNWIND [\n");
        output.push_str(&rows.join(",\n"));
        output.push_str("\n] AS s\n");
        output.push_str(&format!("MERGE (n:SchemeScalar {{{SK}, name:s.name}})\n"));
        output.push_str("SET n.format = s.format, n.description = s.description, n.display = s.display;\n\n");
        output
    }

    // =========================================================================
    // Main orchestration
    // =========================================================================

    let raw = stringify!($($body)*);
    let tokens = tokenize(&raw);
    let decls = parse_declarations(&tokens);

    let scalar_names: std::collections::HashSet<String> =
        decls.scalars.iter().map(|s| s.name.clone()).collect();
    let entity_names: std::collections::HashSet<String> =
        decls.entities.iter().map(|e| e.name.clone()).collect();
    let edge_names: std::collections::HashSet<String> =
        decls.entities.iter().filter(|e| e.is_edge).map(|e| e.name.clone()).collect();

    let mut type_names: std::collections::HashSet<String> =
        decls.types.iter().map(|t| format!("{}Type", t.name)).collect();

    for t in &decls.types {
        let variants = parse_variant_list(&t.body);
        fn collect_group_names(variants: &[VariantInfo], names: &mut std::collections::HashSet<String>) {
            for v in variants {
                if let VariantInfo::Group { name, children, .. } = v {
                    names.insert(format!("{}Type", name));
                    collect_group_names(children, names);
                }
            }
        }
        collect_group_names(&variants, &mut type_names);
    }

    for e in &decls.entities {
        for f in &e.fields {
            if let Some(edge) = &f.via_edge {
                if !edge_names.contains(edge) {
                    panic!(
                        "scheme!: `{}.{}` uses `via {edge}`, but `{edge}` was not declared with `edge`",
                        e.name, f.name
                    );
                }
            }
        }
    }

    // Every field marked `auto` is validated, eagerly, up front: a field
    // whose target cannot actually be constructed with no data from the
    // caller is a hard panic here, before any Cypher is emitted, rather
    // than a malformed `auto:true` field left for something downstream to
    // trip over.
    let type_variants = collect_type_variants(&decls.types);
    validate_auto_fields(&decls.entities, &entity_names, &type_names, &scalar_names, &type_variants);

    // Likewise every `derive(...)` path is type-checked up front...
    validate_derived_fields(&decls.entities, &entity_names, &type_names, &scalar_names);

    // ...and every `within` restriction, similarly, before any Cypher is
    // emitted.
    validate_within_fields(&decls.entities, &entity_names, &type_names, &scalar_names);

    let mut cypher = String::new();

    cypher.push_str("// =============================================================================\n");
    cypher.push_str("// Auto-generated Cypher schema seed\n");
    cypher.push_str("// =============================================================================\n\n");

    // 1. Scalar definitions
    cypher.push_str(&emit_scalar_definitions(&decls.scalars));

    // 2. Entity skeletons
    cypher.push_str("// -----------------------------------------------------------------------------\n");
    cypher.push_str("// 2. Entity skeletons\n");
    cypher.push_str("// -----------------------------------------------------------------------------\n");
    let entity_skeletons: Vec<String> = decls.entities.iter()
        .map(|e| {
            let m = meta_map(&e.meta);
            let desc = m.get("description").copied().unwrap_or("");
            let display = m.get("display").copied().unwrap_or("");
            format!(
                "  {{name:\"{}\", description:{}, display:{}}}",
                escape_cypher_str(&e.name),
                cypher_string_literal(desc),
                cypher_string_literal(display)
            )
        })
        .collect();

    if !entity_skeletons.is_empty() {
        cypher.push_str("UNWIND [\n");
        cypher.push_str(&entity_skeletons.join(",\n"));
        cypher.push_str("\n] AS t\n");
        cypher.push_str(&format!("MERGE (n:SchemeEntity {{{SK}, name:t.name}})\n"));
        cypher.push_str("SET n.description = t.description, n.display = t.display;\n\n");
    }

    // 3. Type skeletons (top-level types and nested groups, not leaf variants)
    cypher.push_str("// -----------------------------------------------------------------------------\n");
    cypher.push_str("// 3. Type skeletons\n");
    cypher.push_str("// -----------------------------------------------------------------------------\n");
    // Nested `Group` types are skeletons too: an entity field may target
    // one (`qualifiers: [RegionQualifierType]`), and entity fields are
    // emitted before the type hierarchies, so a group node must already
    // exist by then or the field's `MATCH` finds nothing and the whole
    // statement silently does nothing.
    fn collect_group_skeletons(variants: &[VariantInfo], rows: &mut Vec<String>) {
        for v in variants {
            if let VariantInfo::Group { name, meta, children } = v {
                let m = meta_map(meta);
                let exhaustive = m.get("exhaustive").map(|&x| x == "true").unwrap_or(false);
                let desc = m.get("description").copied().unwrap_or("");
                let display = m.get("display").copied().unwrap_or("");
                rows.push(format!(
                    "  {{name:\"{}Type\", exhaustive:{}, description:{}, display:{}}}",
                    escape_cypher_str(name),
                    exhaustive,
                    cypher_string_literal(desc),
                    cypher_string_literal(display)
                ));
                collect_group_skeletons(children, rows);
            }
        }
    }

    let mut type_skeletons: Vec<String> = decls.types.iter()
        .map(|t| {
            let m = meta_map(&t.meta);
            let exhaustive = m.get("exhaustive").map(|&v| v == "true").unwrap_or(false);
            let desc = m.get("description").copied().unwrap_or("");
            let display = m.get("display").copied().unwrap_or("");
            format!(
                "  {{name:\"{}Type\", exhaustive:{}, description:{}, display:{}}}",
                escape_cypher_str(&t.name),
                exhaustive,
                cypher_string_literal(desc),
                cypher_string_literal(display)
            )
        })
        .collect();
    for t in &decls.types {
        collect_group_skeletons(&parse_variant_list(&t.body), &mut type_skeletons);
    }

    if !type_skeletons.is_empty() {
        cypher.push_str("UNWIND [\n");
        cypher.push_str(&type_skeletons.join(",\n"));
        cypher.push_str("\n] AS s\n");
        cypher.push_str(&format!("MERGE (n:SchemeType {{{SK}, name:s.name}})\n"));
        cypher.push_str("SET n.exhaustive = s.exhaustive, n.description = s.description, n.display = s.display;\n\n");
    }

    // 4. Entity fields
    cypher.push_str("// -----------------------------------------------------------------------------\n");
    cypher.push_str("// 4. Entity fields\n");
    cypher.push_str("// -----------------------------------------------------------------------------\n");
    for e in &decls.entities {
        cypher.push_str(&generate_entity_cypher(e, &entity_names, &type_names, &scalar_names));
    }
    // Every derived field's own `:SchemeHop` chain, built as a second
    // pass (rather than folded into `generate_entity_cypher` above)
    // since it needs the full entity list to resolve each hop, not just
    // the one entity currently being emitted.
    cypher.push_str(&generate_derived_paths_cypher(&decls.entities, &entity_names, &type_names, &scalar_names));

    // 5. Type hierarchies and payload fields
    cypher.push_str("// -----------------------------------------------------------------------------\n");
    cypher.push_str("// 5. Type hierarchies and payload fields\n");
    cypher.push_str("// -----------------------------------------------------------------------------\n");
    for t in &decls.types {
        cypher.push_str(&generate_type_cypher(&t.name, &t.meta, &t.body, &entity_names, &type_names, &scalar_names));
    }

    // 6. Triggers
    cypher.push_str("// -----------------------------------------------------------------------------\n");
    cypher.push_str("// 6. Triggers\n");
    cypher.push_str("// -----------------------------------------------------------------------------\n");
    cypher.push_str(&generate_trigger_cypher(&decls.triggers, &decls.entities, &entity_names, &type_names, &scalar_names));

    format!(
        "const SCHEME_CYPHER: &str = \"{}\";\n",
        escape_str(&cypher)
    )
}