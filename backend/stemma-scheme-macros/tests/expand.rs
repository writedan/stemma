/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

use stemma_scheme_macros::{scheme, scheme_file};

#[test]
fn inline_schemas_expand_to_their_text() {
    let src: &'static str = scheme!("entity A { id: host::uri identify }");
    assert_eq!(src, "entity A { id: host::uri identify }");
}

#[test]
fn schema_files_expand_to_their_contents() {
    let src: &'static str = scheme_file!("../../plugins/stemma-default/schema.scheme");
    assert!(src.contains("entity Person"));
}