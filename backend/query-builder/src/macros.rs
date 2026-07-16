/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

/// Parse a Cypher string (literal or any runtime expression) into a [`Query`].
///
/// ```ignore
/// let q = query!("MATCH (n) RETURN n");
/// let q = query!(format!("MATCH (n)-[:{}]->(m) RETURN m", edge));
/// ```
#[macro_export]
macro_rules! query {
    ($src:expr) => {
        $crate::parser::parse(&$src).expect("invalid Cypher query")
    };
}