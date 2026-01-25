use anyhow::{Context, Result, anyhow, bail};
use crate::data::*;
use crate::date::DateRepr;
use vec1::Vec1;
use fluent_uri::Uri;
use neo4rs::{query, Node};
use crate::AppState;

async fn get_date(node: Node, state: &AppState) -> Result<Option<Date>> {
	let id = node.id();
	let cypher = r#"
        MATCH (obj)-[:HAS_DATE]->(date:Date)
        WHERE id(obj) = $id
        RETURN date, COUNT(date) AS count
    "#;
    let mut result = state.db.execute(query(cypher).param("id", id)).await.context("Failed to execute Neo4j query")?;
    if let Some(row) = result.next().await.context("Failed to read row from Neo4j result")? {
    	let count: i64 = row.get("count")?;
    	if count > 1 {
    		bail!("Expected 1 date for object '{}', got {}", id, count);
    	} else if count == 0 {
    		return Ok(None);
    	}

    	let node: Node = row.get("obj")?;
    	let original: Option<String> = node.get("original")?;
    	let date: Option<String> = node.get("date")?;
    	Ok(Some(
    		Date {
    			original,
    			formal: if date.is_some() { Some(crate::date::decode_date(date.unwrap().as_str())?) } else { None }
    		}
    	))
    } else {
    	Ok(None)
    }
}

// Helpers

pub fn parse_uri(uri: String) -> Result<Uri<String>> {
	Uri::parse(uri.clone()).map_err(|(err, input)| anyhow!("Failed to parse URI '{}': {}", input, err))
}

pub trait Resolvable<R> {
	async fn resolve(&self, state: &AppState) -> Result<R>;
}

impl Resolvable<Node> for Uri<String> {
	async fn resolve(&self, state: &AppState) -> Result<Node> {
		let cypher = "MATCH (obj)<-[:IDENTIFIES]-(id:Identifier {value: $uri}) RETURN COUNT(obj) AS count, obj";
	    let mut result = state.db
	        .execute(query(cypher).param("uri", self.to_string()))
	        .await
	        .context("Failed to execute Neo4j query")?;

	    if let Some(row) = result.next().await.context("Failed to read row from Neo4j result")? {
	        let count: i64 = row.get("count")?;
	        if count > 1 {
	        	bail!("Expected 1 object for identifier '{}', got {}", self, count);
	        }

	        let node: Node = row.get("obj")?;
	        if node.labels().iter().any(|l| *l == "Subject") {
	        	Ok(node.resolve(&state).await?)
	        } else {
	        	Ok(node)
	        }
	    } else {
	        bail!("No object found for URI '{}'", self)
	    }
	}
}

impl Resolvable<Node> for Node {
    async fn resolve(&self, state: &AppState) -> Result<Node> {
        if !self.labels().iter().any(|l| *l == "Subject") {
            bail!(
                "Tried to resolve object of type '{:?}'",
                self.labels()
            );
        }

        let subject_id = self.id();

        let cypher = r#"
            MATCH (obj)-[:IS_SUBJECT]->(subject)
            WHERE id(subject) = $subject_id
            RETURN COUNT(obj) AS count, obj
        "#;

        let mut result = state.db
            .execute(query(cypher).param("subject_id", subject_id))
            .await
            .context("Failed to execute Neo4j query for Subject resolution")?;

        if let Some(row) = result.next().await.context("Failed to read row from Neo4j result")? {
            let count: i64 = row.get("count")?;

            if count == 0 {
                bail!("Subject node {} has no resolved object", subject_id);
            } else if count > 1 {
                bail!(
                    "Subject node {} resolves to {} objects, expected 1",
                    subject_id,
                    count
                );
            }

            let obj: Node = row.get("obj")?;
            Ok(obj)
        } else {
            bail!(
                "No result returned while resolving Subject node {}",
                subject_id
            );
        }
    }
}