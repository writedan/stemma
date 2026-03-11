/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

use std::marker::PhantomData;
use serde::{Serialize, Deserialize};
use vec1::Vec1;
use crate::types::*;
use crate::*;

//////// IDENTIFIABLE ////////

/// A resource which can be uniquely identified by one or more [`Identifier`]s,
/// held as [`Ref<Identifier>`] links.
///
/// `primary()` inspects the `r#type` field on each ref's own [`Identifier`]
/// to find the first [`IdentifierType::Primary`] entry, falling back to the
/// first ref in the collection.
pub trait Identifiable {
    /// Returns all identifier refs for this resource.
    fn identifiers(&self) -> &Vec1<Ref<Identifier>>;

    /// Returns the primary identifier ref for this resource.
    ///
    /// Prefers the first ref whose own [`Identifier`] has
    /// `r#type == Some(IdentifierType::Primary)`, falling back to the first.
    fn primary(&self) -> &Ref<Identifier> {
        self.identifiers()
            .iter()
            .find(|r| matches!(r.identifier.r#type, Some(IdentifierType::Primary)))
            .unwrap_or_else(|| self.identifiers().first())
    }
}

//////// REF ////////

/// A typed, first-class link between two resources.
///
/// `Ref<T>` carries:
/// - `identifier`: its own [`Identifier`], making the ref itself a first-class
///   resource that can be referenced, versioned, and attributed.
/// - `ref_type`: the semantic type of this link, drawn from the globally
///   shared [`RefType`] enum generated via `types!`.
/// - `_phantom`: [`PhantomData<T>`] encoding the target resource type at
///   compile time without storing it.
///
/// No trait bound is placed on `T` at the struct level, keeping `Debug`,
/// `Clone`, and `serde` derives free of spurious propagated bounds.
///
/// # Resolution
/// Source and target resolution is handled through [`RefLink`], implemented
/// on the containing entity by the `entity!` macro.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Ref<T> {
    /// The identifier of this reference resource itself.
    pub identifier: Identifier,
    /// The semantic type of this link.
    pub ref_type: RefType,
    #[serde(skip)]
    pub _phantom: PhantomData<T>,
}

impl<T> Ref<T> {
    pub fn new(identifier: Identifier, ref_type: RefType) -> Self {
        Self {
            identifier,
            ref_type,
            _phantom: PhantomData,
        }
    }
}

//////// REFLINK ////////

/// Describes the source→target relationship of a [`Ref<T>`] link.
///
/// - `source()` returns the [`Identifier`] of the entity which contains this
///   reference — the outgoing side of the link.
/// - `target()` returns the [`Identifier`] stored on the [`Ref`] itself —
///   the identity of the resource being pointed at.
///
/// Both methods return [`Identifier`] values only. Resolution of the full
/// target resource against a store is intentionally out of scope.
///
/// Implemented automatically by the `entity!` macro on any struct declaring
/// a `ref` field, using the containing entity's `primary()` identifier as
/// the source.
pub trait RefLink<T> {
    /// The identifier of the entity that holds this reference (the source).
    fn source(&self) -> &Identifier;

    /// The identifier of the resource being referenced (the target).
    fn target(&self) -> &Identifier;
}