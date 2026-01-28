/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/
use crate::api::converter::{Convertable, Resolvable, SafeNodeGetter};
use crate::{AppState, Claims, JWT_SECRET};
use anyhow::{Context, Result};
use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::Json,
};
use chrono::{Duration, Utc};
use fluent_uri::Uri;
use jsonwebtoken::{EncodingKey, Header, encode};
use neo4rs::{Node, query};
use serde_json::{Value, json};
use std::sync::Arc;

pub async fn get_agents(State(state): State<Arc<AppState>>) -> Result<Json<Value>> {
    let ctx = || format!(""); // closure required to avoid 'static lifetime errors
    let mut agents: Vec<Value> = Vec::new();

    let cypher = r#"
        MATCH (a:Agent)-[hn:HAS_NAME]->(n:TextValue)
        MATCH (a)<-[hi:IDENTIFIES]-(id:Identifier)
        ORDER BY hi.order ASC
        RETURN id.value AS id
    "#;

    let mut result = state
        .db
        .execute(query(cypher))
        .await
        .context("Failed to execute query")
        .with_context(&ctx)?;

    while let Some(row) = result
        .next()
        .await
        .context("Failed to read row")
        .with_context(&ctx)?
    {
        let identifier: Uri<String> = row.need("id").with_context(&ctx)?;
        let agent: Node = identifier.resolve(&state).await.with_context(&ctx)?;
        let agent: crate::data::Agent =
            <Node as Convertable<crate::data::Agent>>::convert(&agent, &state)
                .await
                .with_context(&ctx)?;
        agents.push(json!({
            "name": agent.names[0].value,
            "identifier": agent.identifiers[0].value
        }));
    }

    Ok(Json(json!({ "agents": agents })))
}

pub async fn login(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    let uuid = headers
        .get("x-identifier")
        .and_then(|h| h.to_str().ok())
        .map(|s| s.to_string())
        .ok_or(StatusCode::BAD_REQUEST)?;

    let mut result = state
        .db
        .execute(
            query(
                r#"
            MATCH (a:Agent)-[:HAS_IDENTIFIER]->(id:Identifier { value: $uuid })
            RETURN a
            LIMIT 1
            "#,
            )
            .param("uuid", uuid.clone()),
        )
        .await
        .map_err(|_| StatusCode::BAD_REQUEST)?;

    let exists = matches!(result.next().await, Ok(Some(_)));

    if !exists {
        return Err(StatusCode::UNAUTHORIZED);
    }

    let exp = (Utc::now() + Duration::hours(24)).timestamp() as usize;

    let claims = Claims {
        sub: uuid.clone(),
        exp,
    };

    let token = encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(JWT_SECRET),
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(Json(json!({
        "token": token,
    })))
}
