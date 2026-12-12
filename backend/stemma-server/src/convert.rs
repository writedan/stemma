/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Stored property values as JSON.

use query_builder::values::PropertyValue;
use serde_json::{json, Value as Json};

pub fn property_to_json(v: PropertyValue) -> Json {
    match v {
        PropertyValue::String(s) => Json::String(s),
        PropertyValue::Integer(i) => json!(i),
        PropertyValue::Float(f) => json!(f),
        PropertyValue::Boolean(b) => Json::Bool(b),
        PropertyValue::StringArray(a) => json!(a),
        PropertyValue::IntegerArray(a) => json!(a),
        PropertyValue::FloatArray(a) => json!(a),
        PropertyValue::BooleanArray(a) => json!(a),
        PropertyValue::Null => Json::Null,
        PropertyValue::Map(m) => Json::Object(m.into_iter().map(|(k, v)| (k, property_to_json(v))).collect()),
        PropertyValue::MapArray(ms) => Json::Array(
            ms.into_iter()
                .map(|m| Json::Object(m.into_iter().map(|(k, v)| (k, property_to_json(v))).collect()))
                .collect(),
        ),
    }
}