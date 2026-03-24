/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

use crate::{AppState};
use axum::{
	extract::{State, Path},
	response::Json
};
use serde_json::{Value, json};
use std::sync::Arc;
use crate::api::{IntoApiResult, ApiResult};
use crate::conversions::Convertable;
use fluent_uri::Uri;
use query_builder::{
	query,
	pattern::PropertyValue
};
use anyhow::Context;

pub(crate) async fn get_agents(State(state): State<Arc<AppState>>) -> ApiResult<Json<Value>> {
	let mut agents: Vec<Value> = Vec::new();

	let result = query!("MATCH (a:Agent) RETURN a");
	println!("{:#?}", result);

	Ok(Json(json!({ "agents": agents })))
}

pub(crate) async fn get_agent(Path(id): Path<Uri<String>>, State(state): State<Arc<AppState>>) -> ApiResult<Json<Value>> {
	let ctx = || format!("Failed to get agent with id '{}'", id);
	let id = id.convert(state).await.with_context(ctx).internal()?;
	Ok(Json(json!(id)))
}