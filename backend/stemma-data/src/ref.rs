/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

use serde::{Serialize, Deserialize};
use fluent_uri::Uri;
use crate::*;

//////// REF ////////

/// A typed, directed edge in the genealogical graph pointing at a resource of
/// type `T`.
///
/// There are two kinds of edge:
///
/// - [`Ref::Link`]: the target is an identifiable resource that lives
///   elsewhere in the database. The ref stores only its URI.
/// - [`Ref::Inline`]: the target is a non-identifiable value that has no
///   independent existence in the database. The ref owns the value directly.
///
/// # Serialization
/// Both variants serialize as a flat object with a `refType` field:
/// - `Link`   → `{ "refType": "HasFact",  "target": "https://..." }`
/// - `Inline` → `{ "refType": "HasPlace", "value": { ...T fields... } }`
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Ref<T> {
    /// Points to an identifiable resource by URI.
    #[serde(rename_all = "camelCase")]
    Link {
        /// The semantic type of this edge.
        ref_type: RefType,
        /// URI of the target resource.
        target: Uri<String>,
    },
    /// Owns a non-identifiable value inline.
    #[serde(rename_all = "camelCase")]
    Inline {
        /// The semantic type of this edge.
        ref_type: RefType,
        /// The owned value, boxed to break recursive size cycles.
        value: Box<T>,
    },
}

impl<T> Ref<T> {
    /// Construct a [`Ref::Link`] from a raw URI.
    pub fn link(ref_type: RefType, target: Uri<String>) -> Self {
        Self::Link { ref_type, target }
    }

    /// Construct a [`Ref::Link`] from any [`Identifiable`] entity,
    /// using its primary URI as the target.
    pub fn to<U: Identifiable>(entity: &U, ref_type: RefType) -> Ref<U> {
        Ref::Link { ref_type, target: entity.primary().clone() }
    }

    /// Construct a [`Ref::Inline`] owning a value directly.
    pub fn inline(ref_type: RefType, value: T) -> Self {
        Self::Inline { ref_type, value: Box::new(value) }
    }

    /// Returns the [`RefType`] of this edge regardless of variant.
    pub fn ref_type(&self) -> &RefType {
        match self {
            Self::Link   { ref_type, .. } => ref_type,
            Self::Inline { ref_type, .. } => ref_type,
        }
    }

    /// Returns the target URI if this is a [`Ref::Link`], or `None` if inline.
    pub fn target(&self) -> Option<&Uri<String>> {
        match self {
            Self::Link { target, .. } => Some(target),
            Self::Inline { .. }       => None,
        }
    }

    /// Returns the inline value if this is a [`Ref::Inline`], or `None` if a link.
    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Inline { value, .. } => Some(value.as_ref()),
            Self::Link { .. }          => None,
        }
    }
}

//////// IDENTIFIABLE ////////

/// A resource which can be uniquely identified by one or more URIs.
///
/// Identifiers are outgoing [`Ref::Link<Identifier>`] edges in the graph.
/// `primary()` returns the URI of the first identifier ref in the collection.
///
/// Reverse lookup (finding which entity a given URI identifies) is handled
/// by the database layer.
pub trait Identifiable {
    fn identifiers(&self) -> &[Ref<Identifier>];

    fn primary(&self) -> &Uri<String> {
        match self.identifiers().first().expect("entity has no identifiers") {
            Ref::Link { target, .. } => target,
            Ref::Inline { .. } => panic!("identifier ref must be a Link, not Inline"),
        }
    }
}