/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

pub mod types;
pub mod r#ref;
pub mod entities;

use serde::{Serialize, Deserialize, Serializer, Deserializer};
use fluent_uri::Uri;
use language_tags::LanguageTag;
use vec1::Vec1;
use stemma_date::DateRepr;
use crate::types::*;
use crate::entities::*;
use crate::r#ref::*;

type timestamp = isize;

types!(
    Ref (display = "Reference Types") {
        Test,
        HasIdentifier
    }
);

//////// SECOND-ORDER COMPONENTS ////////

/// A URI which uniquely identifies a particular genealogical resource.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Identifier {
    pub r#type: Option<IdentifierType>,
    pub value: Uri<String>
}

types!(
    Identifier (display = "Identifiers") {
        Primary (description = "A primary [`Identifier`] which is valid and currently in use."),
        Deprecated (description = "A deprecated [`Identifier`] which has been superceded but which remains valid."),
        Authority (description = "An identifier which is derived from a resource on an external system.")
    }
);