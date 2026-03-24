/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

use crate::{
	AppState,
	api::{ApiResult, IntoApiResult}
};
use stemma_data::{Agent, Identifier, IdentifierType, TextValue, OnlineAccount, Address, Person};
use fluent_uri::Uri;
use query_builder::{
	query,
	pattern::PropertyValue,
	neo4j::execute,
	runtime::Node
};
use std::sync::Arc;
use anyhow::{anyhow, Result, Context};

struct PV<'a>(&'a PropertyValue);

impl<'a> TryFrom<PV<'a>> for IdentifierType {
    type Error = anyhow::Error;

    fn try_from(PV(v): PV<'a>) -> Result<Self> {
        let PropertyValue::String(s) = v else {
            return Err(anyhow!("Expected string, got {:?}", v));
        };
        serde_plain::from_str(s).map_err(|e| anyhow!("{}", e))
    }
}

impl<'a> TryFrom<PV<'a>> for Uri<String> {
    type Error = anyhow::Error;

    fn try_from(PV(v): PV<'a>) -> Result<Self> {
        let PropertyValue::String(s) = v else {
            return Err(anyhow!("Expected string, got {:?}", v));
        };
        
        Uri::parse(s.clone()).map_err(|(e, _)| anyhow!("{}", e))
    }
}

pub(crate) trait Convertable<T> {
	async fn convert(&self, state: Arc<AppState>) -> Result<T>;
}

trait SafeGetter {
    fn get_raw(&self, key: &str) -> Option<&PropertyValue>;

    fn get<'a, T>(&'a self, key: &str) -> Result<Option<T>>
    where
        T: TryFrom<PV<'a>, Error = anyhow::Error>,
    {
        match self.get_raw(key) {
            None => Ok(None),
            Some(raw) => T::try_from(PV(raw))
                .map(Some)
                .map_err(|e: anyhow::Error| e.context(format!("Getting property '{}'", key))),
        }
    }

    fn need<'a, T>(&'a self, key: &str) -> Result<T>
    where
        T: TryFrom<PV<'a>, Error = anyhow::Error>,
    {
        self.get(key)?.ok_or_else(|| anyhow!("No such property '{}'", key))
    }
}

impl SafeGetter for Node {
    fn get_raw(&self, key: &str) -> Option<&PropertyValue> {
        self.properties.get(key)
    }
}

impl Convertable<Identifier> for Uri<String> {
	async fn convert(&self, state: Arc<AppState>) -> Result<Identifier> {
		let ctx = || format!("Failed to convert URI '{}' to identifier", self.normalize());

		let query = query!("MATCH (a:Identifier {value: $value}) RETURN a").param("value", PropertyValue::String(self.normalize().to_string()));
		let result = execute(&state.db, &query).await.with_context(ctx)?;
		if result.nodes.len() != 1 {
			return Err(
				anyhow!("Expected 1 node, received {}", result.nodes.len())
				.context(ctx())
			);
		}

		let value = result.nodes[0].need("value").with_context(ctx)?;
		let r#type = result.nodes[0].get("type").with_context(ctx)?;

		Ok(Identifier {
			r#type, value
		})
	}
}