/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

use std::marker::PhantomData;
use serde::{Serialize, Deserialize};
use fluent_uri::Uri;
use vec1::Vec1;
use crate::types::*;
use crate::*;

//////// REF ////////

/// A typed, directed edge in the genealogical graph pointing at a resource of
/// type `T`.
///
/// `Ref<T>` models a single outgoing edge from the containing entity to a
/// target resource identified by `target`. The `ref_type` carries the semantic
/// meaning of the relationship and may itself carry metadata fields (e.g.
/// `RefType::Author { role: String }`).
///
/// # Type parameter
/// `T` is phantom — it is never stored and carries no trait bound on the
/// struct, keeping derives free of spurious propagated bounds. It exists
/// solely for compile-time type safety at field declaration sites.
///
/// # Graph traversal
/// Reverse traversal (finding which entities point *at* a given target) is
/// handled by the database layer, not by these types. Each entity exposes
/// only its outgoing edges.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Ref<T> {
    /// URI of the target resource.
    pub target: Uri<String>,
    /// The semantic type of this edge, optionally carrying metadata.
    pub ref_type: RefType,
    #[serde(skip)]
    pub _phantom: PhantomData<T>,
}

impl<T> Ref<T> {
    pub fn new(target: Uri<String>, ref_type: RefType) -> Self {
        Self { target, ref_type, _phantom: PhantomData }
    }
}

//////// IDENTIFIABLE ////////

/// A resource which can be uniquely identified by one or more URIs.
///
/// Identifiers are outgoing `Ref<Identifier>` edges in the graph. The
/// `primary()` method returns the first identifier whose `ref_type` is
/// `RefType::HasIdentifier` — since all identifier refs will be of this type,
/// it effectively returns the first URI in the collection.
///
/// Reverse lookup (finding which entity a given URI identifies) is handled
/// by the database layer.
pub trait Identifiable {
    fn identifiers(&self) -> &Vec1<Ref<Identifier>>;

    fn primary(&self) -> &Uri<String> {
        &self.identifiers().first().target
    }
}