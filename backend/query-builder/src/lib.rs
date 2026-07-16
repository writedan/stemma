/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/
extern crate self as query_builder;

pub mod pattern;
pub mod runtime;
pub mod parser;
#[macro_use]
pub mod macros;
#[cfg(feature = "cypher")]
pub mod cypher;
#[cfg(feature = "neo4j")]
pub mod neo4j;