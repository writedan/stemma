/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/
use crate::AppState;
use crate::data::*;
use crate::date::DateRepr;
use anyhow::{Context, Result, anyhow, bail};
use fluent_uri::Uri;
use language_tags::LanguageTag;
use neo4rs::{Node, Row, query};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use vec1::Vec1;

/// Tests whether a given node is of type `label`.
/// The only purpose of this function is to propagate errors if this assertion fails.
fn node_is(node: &Node, label: &str) -> Result<()> {
    if !node.labels().contains(&label) {
        bail!(
            "Expected node of type '{}', found '{}'",
            label,
            node.labels()[0]
        );
    }

    Ok(())
}

/// Given an anchor `Node`, find all other `Nodes` of a certain type adjacent to this anchor by relationships of a given type.
async fn map_node(
    node: &Node,
    relation: &str,
    r#type: &str,
    state: &Arc<AppState>,
) -> Result<Vec<Node>> {
    let ctx = || {
        format!(
            "Failed to map anchor node to relationship of '{}' for nodes of type '{}'",
            relation, r#type
        )
    };

    let id = node.id();
    let cypher = format!(
        r#"
        MATCH (anchor)-[r:{rel}]-(obj:{type})
        WHERE id(anchor) = $anchor_id
        RETURN obj ORDER BY r.order ASC
        "#,
        type = r#type,
        rel = relation,
    );

    let mut result = state
        .db
        .execute(query(&cypher).param("anchor_id", id))
        .await
        .with_context(ctx)?;

    let mut nodes = Vec::new();

    while let Some(row) = result.next().await.with_context(ctx)? {
        let obj: Node = row.need("obj").with_context(ctx)?;
        nodes.push(obj);
    }

    Ok(nodes)
}

/// Convert a vector of `Node`s to a generic type `T`, provided that a conversion exists from `Node` to `T`.
fn convert_nodes<'a, T>(
    nodes: Vec<Node>,
    state: &'a Arc<AppState>,
) -> Pin<Box<dyn Future<Output = Result<Vec<T>>> + Send + 'a>>
where
    Node: Convertable<T> + 'a,
    T: Send + 'a,
{
    Box::pin(async move {
        let mut out = Vec::with_capacity(nodes.len());
        for node in nodes {
            let val = Node::convert(&node, state).await?;
            out.push(val);
        }
        Ok(out)
    })
}

/// Helper function for chaining `map_nodes` and `convert_nodes`
async fn map_conversion<T>(
    node: &Node,
    relation: &str,
    r#type: &str,
    state: &Arc<AppState>,
) -> Result<Vec<T>>
where
    Node: Convertable<T>,
    T: Send,
{
    let nodes = map_node(node, relation, r#type, state)
        .await
        .context("Failed to get node map for conversion")?;
    let vec = convert_nodes(nodes, state)
        .await
        .context("Failed to convert node vector")?;
    Ok(vec)
}

/// Equivalent to `map_conversion` but asserts there can only be up to one such relationship.
async fn map_one_conversion<T>(
    node: &Node,
    relation: &str,
    r#type: &str,
    state: &Arc<AppState>,
) -> Result<Option<T>>
where
    Node: Convertable<T>,
    T: Clone + Send,
{
    let v: Vec<T> = map_conversion(node, relation, r#type, state).await?;
    if v.len() > 1 {
        bail!("Expected 1 '{}', found {}", r#type, v.len());
    } else if v.is_empty() {
        Ok(None)
    } else {
        Ok(Some(v[0].clone()))
    }
}

/// Equivalent to `map_one_conversion` but requires exactly one relationship.
async fn map_require_one<T>(
    node: &Node,
    relation: &str,
    r#type: &str,
    state: &Arc<AppState>,
) -> Result<T>
where
    Node: Convertable<T>,
    T: Clone + Send,
{
    let one = map_one_conversion(node, relation, r#type, state).await?;
    match one {
        Some(one) => Ok(one),
        None => bail!("Expected 1 '{}', found none", r#type),
    }
}

/// A helper method to get a friendlier error interface.
pub fn parse_uri(uri: String) -> Result<Uri<String>> {
    Uri::parse(uri.clone())
        .map_err(|(err, input)| anyhow!("Failed to parse URI '{}': {}", input, err))
}

/// See `Convertable`.
pub trait Resolvable<R> {
    async fn resolve(&self, state: &Arc<AppState>) -> Result<R>;
}

/// A type which implements `Convertable` or `Resolvable` means variables of that type can be transformed into a particular type `T`. The only difference is that types implementing `Convertable` are guaranteed to be returnable from an axum thread.
pub trait Convertable<T>: Send + Sync {
    fn convert(&self, state: &Arc<AppState>) -> impl Future<Output = Result<T>> + Send;
}

pub trait Contextual {
	/// A helper method to generate boilerplate error messages about resolutions/conversions failing.
    fn gen_ctx(&self) -> Box<dyn Fn() -> String + Send + '_>;
}

trait IntoVec1<T> {
	/// A helper method to generate boilerplate error messages about requiring at least one instance of something.
    fn into_vec1(self) -> Result<Vec1<T>>;
}

impl<T> IntoVec1<T> for Vec<T> {
    fn into_vec1(self) -> Result<Vec1<T>> {
        Vec1::try_from_vec(self).context("Unexpected empty vector")
    }
}

impl Contextual for Node {
    fn gen_ctx(&self) -> Box<dyn Fn() -> String + Send + '_> {
        let id = self.id();
        let label = self
            .labels()
            .first()
            .map(|s| s.to_string())
            .unwrap_or_default();
        Box::new(move || format!("Could not convert node '{}' to '{}'", id, label))
    }
}

pub trait SafeNodeGetter {
	/// To be used for any optional `Node` properties.
    fn safe_get<T>(&self, key: &str) -> Result<Option<T>>
    where
        T: serde::de::DeserializeOwned;

    /// To be used for any required `Node` properties and all `Row` properties.
    fn need<T>(&self, key: &str) -> Result<T>
    where
        T: serde::de::DeserializeOwned;
}

impl SafeNodeGetter for Node {
    fn safe_get<T>(&self, key: &str) -> Result<Option<T>>
    where
        T: serde::de::DeserializeOwned,
    {
        if self.keys().contains(&key) {
            Ok(Some(
                self.get::<T>(key)
                    .context(format!("Failed to get node key '{}'", key))?,
            ))
        } else {
            Ok(None)
        }
    }

    fn need<T>(&self, key: &str) -> Result<T>
    where
        T: serde::de::DeserializeOwned,
    {
        match self.safe_get::<T>(key)? {
            Some(val) => Ok(val),
            None => bail!("Missing required node key '{}'", key),
        }
    }
}

impl SafeNodeGetter for Row {
    /// `safe_get` cannot be implemented for `Row` since any missing key will produce an error.
    /// This is not true of `Node`s which allow for missing values.
    fn safe_get<T>(&self, key: &str) -> Result<Option<T>>
    where
        T: serde::de::DeserializeOwned,
    {
        unreachable!()
    }

    fn need<T>(&self, key: &str) -> Result<T>
    where
        T: serde::de::DeserializeOwned,
    {
        Ok(self.get::<T>(key).context(format!("Failed to get row key '{}'", key))?)
    }
}

impl Convertable<TextValue> for Node {
    async fn convert(&self, _: &Arc<AppState>) -> Result<TextValue> {
        let ctx = self.gen_ctx();
        node_is(self, "TextValue").with_context(&ctx)?;
        let lang: Option<LanguageTag> = self.safe_get("lang").with_context(&ctx)?;
        let value: String = self.need("value").with_context(&ctx)?;
        Ok(TextValue { lang, value })
    }
}

impl Convertable<Qualifier> for Node {
    async fn convert(&self, _: &Arc<AppState>) -> Result<Qualifier> {
        let ctx = self.gen_ctx();
        node_is(self, "Qualifier").with_context(&ctx)?;
        let name: String = self.need("name").with_context(&ctx)?;
        let value: Option<String> = self.safe_get("value").with_context(&ctx)?;
        Ok(Qualifier { name, value })
    }
}

impl Convertable<OnlineAccount> for Node {
    async fn convert(&self, _: &Arc<AppState>) -> Result<OnlineAccount> {
        let ctx = self.gen_ctx();
        node_is(self, "OnlineAccount").with_context(&ctx)?;
        let service_homepage: Uri<String> = self.need("serviceHomepage").with_context(&ctx)?;
        let account_name: String = self.need("accountName").with_context(&ctx)?;
        Ok(OnlineAccount {
            service_homepage,
            account_name,
        })
    }
}

impl Convertable<Address> for Node {
    async fn convert(&self, _: &Arc<AppState>) -> Result<Address> {
        let ctx = self.gen_ctx();
        node_is(self, "Address").with_context(&ctx)?;
        let value: Option<String> = self.safe_get("value").with_context(&ctx)?;
        let city: Option<String> = self.safe_get("city").with_context(&ctx)?;
        let country: Option<String> = self.safe_get("country").with_context(&ctx)?;
        let postal_code: Option<String> = self.safe_get("postalCode").with_context(&ctx)?;
        let state_or_province: Option<String> =
            self.safe_get("stateOrProvince").with_context(&ctx)?;
        let street: Option<String> = self.safe_get("street").with_context(&ctx)?;
        let street2: Option<String> = self.safe_get("street2").with_context(&ctx)?;
        let street3: Option<String> = self.safe_get("street3").with_context(&ctx)?;
        let street4: Option<String> = self.safe_get("street4").with_context(&ctx)?;
        let street5: Option<String> = self.safe_get("street5").with_context(&ctx)?;
        let street6: Option<String> = self.safe_get("street6").with_context(&ctx)?;
        Ok(Address {
            value,
            city,
            country,
            postal_code,
            state_or_province,
            street,
            street2,
            street3,
            street4,
            street5,
            street6,
        })
    }
}

impl Convertable<SourceCitation> for Node {
    async fn convert(&self, _: &Arc<AppState>) -> Result<SourceCitation> {
        let ctx = self.gen_ctx();
        node_is(self, "SourceCitation").with_context(&ctx)?;
        let lang: Option<LanguageTag> = self.safe_get("lang").with_context(&ctx)?;
        let value: String = self.need("value").with_context(&ctx)?;
        Ok(SourceCitation { lang, value })
    }
}

impl Convertable<Date> for Node {
    async fn convert(&self, _: &Arc<AppState>) -> Result<Date> {
        let ctx = self.gen_ctx();
        node_is(self, "Date").with_context(&ctx)?;
        let original: Option<String> = self.safe_get("original").with_context(&ctx)?;
        let formal: Option<DateRepr> = self.safe_get("formal").with_context(&ctx)?;
        Ok(Date { original, formal })
    }
}

impl Convertable<Identifier> for Node {
    async fn convert(&self, _: &Arc<AppState>) -> Result<Identifier> {
        let ctx = self.gen_ctx();
        node_is(self, "Identifier").with_context(&ctx)?;
        let r#type: Option<IdentifierType> = self.safe_get("type").with_context(&ctx)?;
        let value: Uri<String> = self.need("value").with_context(&ctx)?;
        Ok(Identifier { r#type, value })
    }
}

impl Convertable<NamePart> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<NamePart> {
        let ctx = self.gen_ctx();
        node_is(self, "NamePart").with_context(&ctx)?;
        let r#type: Option<NamePartType> = self.safe_get("type").with_context(&ctx)?;
        let value: String = self.need("value").with_context(&ctx)?;
        let qualifiers: Vec<Qualifier> = map_conversion(self, "HAS_QUALIFIER", "Qualifier", state)
            .await
            .with_context(&ctx)?;
        Ok(NamePart {
            r#type,
            value,
            qualifiers,
        })
    }
}

impl Convertable<NameForm> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<NameForm> {
        let ctx = self.gen_ctx();
        node_is(self, "NameForm").with_context(&ctx)?;
        let lang: Option<LanguageTag> = self.safe_get("lang").with_context(&ctx)?;
        let full_text: Option<String> = self.safe_get("fullText").with_context(&ctx)?;
        let parts: Vec<NamePart> = map_conversion(self, "HAS_NAME_PART", "NamePart", state)
            .await
            .with_context(&ctx)?;
        Ok(NameForm {
            lang,
            full_text,
            parts,
        })
    }
}

impl Convertable<Attribution> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<Attribution> {
        let ctx = self.gen_ctx();
        node_is(self, "Attribution").with_context(&ctx)?;
        let contributor: Option<Agent> =
            map_one_conversion(self, "HAS_CONTRIBUTOR", "Agent", state)
                .await
                .with_context(&ctx)?;
        let modified: Option<isize> = self.safe_get("modified").with_context(&ctx)?;
        let change_message: Option<String> = self.safe_get("changeMessage").with_context(&ctx)?;
        let creator: Option<Agent> = map_one_conversion(self, "HAS_CREATOR", "Agent", state)
            .await
            .with_context(&ctx)?;
        let created: Option<isize> = self.safe_get("created").with_context(&ctx)?;
        Ok(Attribution {
            contributor,
            modified,
            change_message,
            creator,
            created,
        })
    }
}

impl Convertable<Note> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<Note> {
        let ctx = self.gen_ctx();
        node_is(self, "Note").with_context(&ctx)?;
        let lang: Option<LanguageTag> = self.safe_get("lang").with_context(&ctx)?;
        let subject: Option<String> = self.safe_get("subject").with_context(&ctx)?;
        let text: String = self.need("text").with_context(&ctx)?;
        let attribution: Option<Attribution> =
            map_one_conversion(self, "HAS_ATTRIBUTION", "Attribution", state)
                .await
                .with_context(&ctx)?;
        Ok(Note {
            lang,
            subject,
            text,
            attribution,
        })
    }
}

impl Convertable<Coverage> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<Coverage> {
        let ctx = self.gen_ctx();
        node_is(self, "Coverage").with_context(&ctx)?;
        let spatial: Option<PlaceReference> = self.safe_get("spatial").with_context(&ctx)?;
        let temporal: Option<Date> = map_one_conversion(self, "HAS_DATE", "Date", state)
            .await
            .with_context(&ctx)?;
        Ok(Coverage { spatial, temporal })
    }
}

impl Convertable<Conclusion> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<Conclusion> {
        let ctx = self.gen_ctx();
        node_is(self, "Conclusion")?;
        let id: Option<String> = self.safe_get("id").with_context(&ctx)?;
        let lang: Option<LanguageTag> = self.safe_get("lang").with_context(&ctx)?;
        let sources: Vec<SourceReference> =
            map_conversion(self, "HAS_SOURCE", "SourceReference", state)
                .await
                .with_context(&ctx)?;
        let analysis: Option<Box<Document>> =
            map_one_conversion(self, "HAS_DOCUMENT", "Document", state)
                .await
                .with_context(&ctx)?;
        let notes: Vec<Note> = map_conversion(self, "HAS_NOTE", "Note", state)
            .await
            .with_context(&ctx)?;
        let confidence: Option<Confidence> = self.safe_get("confidence").with_context(&ctx)?;
        let attribution: Option<Attribution> =
            map_one_conversion(self, "HAS_ATTRIBUTION", "Attribution", state)
                .await
                .with_context(&ctx)?;
        Ok(Conclusion {
            id,
            lang,
            sources,
            analysis,
            notes,
            confidence,
            attribution,
        })
    }
}

impl<T> Convertable<Box<T>> for Node where Node: Convertable<T> {
	async fn convert(&self, state: &Arc<AppState>) -> Result<Box<T>> {
		Ok(Box::new(<Node as Convertable<T>>::convert(self, state).await?))
	}
}

impl Convertable<SourceReference> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<SourceReference> {
        let ctx = self.gen_ctx();
        node_is(self, "SourceReference")?;
        let description: Box<SourceDescription> =
            map_require_one(self, "HAS_DESCRIPTION", "SourceDescription", state)
                .await
                .with_context(&ctx)?;
        let attribution: Option<Attribution> =
            map_one_conversion(self, "HAS_ATTRIBUTION", "Attribution", state)
                .await
                .with_context(&ctx)?;
        let qualifiers: Vec<Qualifier> = map_conversion(self, "HAS_QUALIFIER", "Qualifier", state)
            .await
            .with_context(&ctx)?;
        Ok(SourceReference {
            description,
            attribution,
            qualifiers,
        })
    }
}

impl Convertable<SourceDescription> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<SourceDescription> {
        let ctx = self.gen_ctx();
        node_is(self, "SourceDescription")?;
        let id: Option<String> = self.safe_get("id").with_context(&ctx)?;
        let resource_type: Option<ResourceType> =
            self.safe_get("resourceType").with_context(&ctx)?;
        let citations: Vec1<SourceCitation> =
            map_conversion(self, "HAS_CITATION", "SourceCitation", state)
                .await
                .with_context(&ctx)?
                .into_vec1()
                .with_context(&ctx)?;
        let media_type: Option<String> = self.safe_get("mediaType").with_context(&ctx)?;
        let about: Option<Uri<String>> = self.safe_get("about").with_context(&ctx)?;
        let mediator: Option<Agent> = map_one_conversion(self, "HAS_MEDIATOR", "Agent", state)
            .await
            .with_context(&ctx)?;
        let publisher: Option<Agent> = map_one_conversion(self, "HAS_PUBLISHER", "Agent", state)
            .await
            .with_context(&ctx)?;
        let authors: Vec<Agent> = map_conversion(self, "HAS_AUTHOR", "Agent", state)
            .await
            .with_context(&ctx)?;
        let sources: Vec<SourceReference> =
            map_conversion(self, "HAS_SOURCE", "SourceReference", state)
                .await
                .with_context(&ctx)?;
        let analysis: Option<Document> =
            map_one_conversion(self, "HAS_ANALYSIS", "Document", state)
                .await
                .with_context(&ctx)?;
        let component_of: Option<SourceReference> =
            map_one_conversion(self, "PART_OF", "SourceReference", state)
                .await
                .with_context(&ctx)?;
        let titles: Vec<TextValue> = map_conversion(self, "HAS_TITLE", "TextValue", state)
            .await
            .with_context(&ctx)?;
        let notes: Vec<Note> = map_conversion(self, "HAS_NOTE", "Note", state)
            .await
            .with_context(&ctx)?;
        let attribution: Option<Attribution> =
            map_one_conversion(self, "HAS_ATTRIBUTION", "Attribution", state)
                .await
                .with_context(&ctx)?;
        let rights: Vec<Uri<String>> = match self.safe_get("rights").with_context(&ctx)? {
            Some(rights) => rights,
            None => Vec::new(),
        };
        let coverage: Option<Coverage> =
            map_one_conversion(self, "HAS_COVERAGE", "Coverage", state)
                .await
                .with_context(&ctx)?;
        let descriptions: Vec<TextValue> =
            map_conversion(self, "HAS_DESCRIPTION", "TextValue", state)
                .await
                .with_context(&ctx)?;
        let identifiers: Vec1<Identifier> = map_conversion(self, "IDENTIFIES", "Identifier", state)
            .await
            .with_context(&ctx)?
            .into_vec1()
            .with_context(&ctx)?;
        let created: Option<isize> = self.safe_get("created").with_context(&ctx)?;
        let modified: Option<isize> = self.safe_get("modified").with_context(&ctx)?;
        let published: Option<isize> = self.safe_get("published").with_context(&ctx)?;
        let repository: Option<Agent> = map_one_conversion(self, "HAS_REPOSITORY", "Agent", state)
            .await
            .with_context(&ctx)?;
        Ok(SourceDescription {
            id,
            resource_type,
            citations,
            media_type,
            about,
            mediator,
            publisher,
            authors,
            sources,
            analysis,
            component_of,
            titles,
            notes,
            attribution,
            rights,
            coverage,
            descriptions,
            identifiers,
            created,
            modified,
            published,
            repository,
        })
    }
}

impl Convertable<Subject> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<Subject> {
        let ctx = self.gen_ctx();
        node_is(self, "Subject")?;
        let conclusion: Box<Conclusion> =
            map_require_one(self, "IS_CONCLUSION", "Conclusion", state)
                .await
                .with_context(&ctx)?;
        let extracted: Option<bool> = self.safe_get("extracted").with_context(&ctx)?;
        let evidence: Vec<EvidenceReference> =
            map_conversion(self, "HAS_EVIDENCE", "EvidenceReference", state)
                .await
                .with_context(&ctx)?;
        let media: Vec<SourceReference> =
            map_conversion(self, "HAS_MEDIA", "SourceReference", state)
                .await
                .with_context(&ctx)?;
        let identifiers: Vec1<Identifier> = map_conversion(self, "IDENTIFIES", "Identifier", state)
            .await
            .with_context(&ctx)?
            .into_vec1()
            .with_context(&ctx)?;
        Ok(Subject {
            conclusion,
            extracted,
            evidence,
            media,
            identifiers,
        })
    }
}

impl Convertable<EvidenceReference> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<EvidenceReference> {
        let ctx = self.gen_ctx();
        node_is(self, "EvidenceReference")?;
        let resource: Subject = map_require_one(self, "HAS_RESOURCE", "Subject", state)
            .await
            .with_context(&ctx)?;
        let attribution: Option<Attribution> =
            map_one_conversion(self, "HAS_ATTRIBUTION", "Attribution", state)
                .await
                .with_context(&ctx)?;
        Ok(EvidenceReference {
            resource,
            attribution,
        })
    }
}

impl Convertable<Document> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<Document> {
        let ctx = self.gen_ctx();
        node_is(self, "Document")?;
        let conclusion: Conclusion = map_require_one(self, "IS_CONCLUSION", "Conclusion", state)
            .await
            .with_context(&ctx)?;
        let r#type: Option<DocumentType> = self.safe_get("type").with_context(&ctx)?;
        let extracted: Option<bool> = self.safe_get("extracted").with_context(&ctx)?;
        let text_type: Option<String> = self.safe_get("textType").with_context(&ctx)?;
        let text: String = self.need("text").with_context(&ctx)?;
        let attribution: Option<Attribution> =
            map_one_conversion(self, "HAS_ATTRIBUTION", "Attribution", state)
                .await
                .with_context(&ctx)?;
        Ok(Document {
            conclusion,
            r#type,
            extracted,
            text_type,
            text,
            attribution,
        })
    }
}

impl Convertable<PlaceDescription> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<PlaceDescription> {
        let ctx = self.gen_ctx();
        node_is(self, "PlaceDescription")?;
        let names: Vec1<TextValue> = map_conversion(self, "HAS_NAME", "TextValue", state)
            .await
            .with_context(&ctx)?
            .into_vec1()
            .with_context(&ctx)?;
        let r#type: Option<String> = self.safe_get("type").with_context(&ctx)?;
        let place: Option<Uri<String>> = self.safe_get("place").with_context(&ctx)?;
        let jurisdiction: Option<Box<PlaceDescription>> =
            map_one_conversion(self, "HAS_JURISDICTION", "PlaceDescription", state)
                .await
                .with_context(&ctx)?;
        let latitude: Option<f64> = self.safe_get("latitude").with_context(&ctx)?;
        let longitude: Option<f64> = self.safe_get("longitude").with_context(&ctx)?;
        let temporal_description: Option<Date> =
            map_one_conversion(self, "HAS_DATE", "Date", state)
                .await
                .with_context(&ctx)?;
        let spatial_description: Option<Uri<String>> =
            self.safe_get("spatialDescription").with_context(&ctx)?;
        let subject: Subject = map_require_one(self, "IS_SUBJECT", "Subject", state)
            .await
            .with_context(&ctx)?;
        Ok(PlaceDescription {
            names,
            r#type,
            place,
            jurisdiction,
            latitude,
            longitude,
            temporal_description,
            spatial_description,
            subject,
        })
    }
}

impl Convertable<PlaceReference> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<PlaceReference> {
        let ctx = self.gen_ctx();
        node_is(self, "PlaceReference")?;
        let original: Option<String> = self.safe_get("original").with_context(&ctx)?;
        let description: Option<PlaceDescription> =
            map_one_conversion(self, "HAS_PLACE", "PlaceDescription", state)
                .await
                .with_context(&ctx)?;
        Ok(PlaceReference {
            original,
            description,
        })
    }
}

impl Convertable<Gender> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<Gender> {
        let ctx = self.gen_ctx();
        node_is(self, "Gender")?;
        let r#type: GenderType = self.need("type").with_context(&ctx)?;
        let conclusion: Box<Conclusion> =
            map_require_one(self, "IS_CONCLUSION", "Conclusion", state)
                .await
                .with_context(&ctx)?;
        Ok(Gender { r#type, conclusion })
    }
}

impl Convertable<Name> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<Name> {
        let ctx = self.gen_ctx();
        node_is(self, "Name")?;
        let r#type: Option<NameType> = self.safe_get("type").with_context(&ctx)?;
        let name_forms: Vec1<NameForm> = map_conversion(self, "HAS_NAME_FORM", "NameForm", state)
            .await
            .with_context(&ctx)?
            .into_vec1()
            .with_context(&ctx)?;
        let date: Option<Date> = map_one_conversion(self, "HAS_DATE", "Date", state)
            .await
            .with_context(&ctx)?;
        let conclusion: Conclusion = map_require_one(self, "IS_CONCLUSION", "Conclusion", state)
            .await
            .with_context(&ctx)?;
        Ok(Name {
            r#type,
            name_forms,
            date,
            conclusion,
        })
    }
}

impl Convertable<Fact> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<Fact> {
        let ctx = self.gen_ctx();
        node_is(self, "Fact")?;
        let r#type: FactType = self.need("type").with_context(&ctx)?;
        let date: Option<Date> = map_one_conversion(self, "HAS_DATE", "Date", state)
            .await
            .with_context(&ctx)?;
        let place: Option<PlaceReference> =
            map_one_conversion(self, "HAS_PLACE", "PlaceReference", state)
                .await
                .with_context(&ctx)?;
        let value: Option<String> = self.safe_get("value").with_context(&ctx)?;
        let qualifiers: Vec<Qualifier> = map_conversion(self, "HAS_QUALIFIER", "Qualifier", state)
            .await
            .with_context(&ctx)?;
        let conclusion: Conclusion = map_require_one(self, "IS_CONCLUSION", "Conclusion", state)
            .await
            .with_context(&ctx)?;
        Ok(Fact {
            r#type,
            date,
            place,
            value,
            qualifiers,
            conclusion,
        })
    }
}

impl Convertable<Person> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<Person> {
        let ctx = self.gen_ctx();
        node_is(self, "Person")?;
        let private: Option<bool> = self.safe_get("private").with_context(&ctx)?;
        let sex: Option<Gender> = map_one_conversion(self, "HAS_GENDER", "Gender", state)
            .await
            .with_context(&ctx)?;
        let names: Vec<Name> = map_conversion(self, "HAS_NAME", "Name", state)
            .await
            .with_context(&ctx)?;
        let facts: Vec<Fact> = map_conversion(self, "HAS_FACT", "Fact", state)
            .await
            .with_context(&ctx)?;
        let subject: Box<Subject> = map_require_one(self, "IS_SUBJECT", "Subject", state)
            .await
            .with_context(&ctx)?;
        Ok(Person {
            private,
            sex,
            names,
            facts,
            subject,
        })
    }
}

impl Convertable<Agent> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<Agent> {
        let ctx = self.gen_ctx();
        node_is(self, "Agent")?;
        let id: Option<String> = self.safe_get("id").with_context(&ctx)?;
        let identifiers: Vec1<Identifier> = map_conversion(self, "IDENTIFIES", "Identifier", state)
            .await
            .with_context(&ctx)?
            .into_vec1()
            .with_context(&ctx)?;
        let names: Vec<TextValue> = map_conversion(self, "HAS_NAME", "TextValue", state)
            .await
            .with_context(&ctx)?;
        let homepage: Option<Uri<String>> = self.safe_get("homepage").with_context(&ctx)?;
        let openid: Option<Uri<String>> = self.safe_get("openid").with_context(&ctx)?;
        let accounts: Vec<OnlineAccount> =
            map_conversion(self, "HAS_ACCOUNT", "OnlineAccount", state)
                .await
                .with_context(&ctx)?;
        let emails: Vec<Uri<String>> = match self.safe_get("emails").with_context(&ctx)? {
            Some(v) => v,
            None => Vec::new(),
        };
        let phones: Vec<Uri<String>> = match self.safe_get("phones").with_context(&ctx)? {
            Some(v) => v,
            None => Vec::new(),
        };
        let addresses: Vec<Address> = map_conversion(self, "HAS_ADDRESS", "Address", state)
            .await
            .with_context(&ctx)?;
        let person: Option<Box<Person>> = map_one_conversion(self, "HAS_PERSON", "Person", state)
            .await
            .with_context(&ctx)?;
        Ok(Agent {
            id,
            identifiers,
            names,
            homepage,
            openid,
            accounts,
            emails,
            phones,
            addresses,
            person,
        })
    }
}

impl Convertable<Event> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<Event> {
        let ctx = self.gen_ctx();
        node_is(self, "Event")?;
        let subject: Subject = map_require_one(self, "IS_SUBJECT", "Subject", state)
            .await
            .with_context(&ctx)?;
        let r#type: Option<EventType> = self.safe_get("type").with_context(&ctx)?;
        let date: Option<Date> = map_one_conversion(self, "HAS_DATE", "Date", state)
            .await
            .with_context(&ctx)?;
        let place: Option<PlaceReference> =
            map_one_conversion(self, "HAS_PLACE", "PlaceReference", state)
                .await
                .with_context(&ctx)?;
        let roles: Vec<EventRole> = map_conversion(self, "HAS_EVENT_ROLE", "EventRole", state)
            .await
            .with_context(&ctx)?;
        Ok(Event {
            subject,
            r#type,
            date,
            place,
            roles,
        })
    }
}

impl Convertable<EventRole> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<EventRole> {
        let ctx = self.gen_ctx();
        node_is(self, "EventRole")?;
        let conclusion: Conclusion = map_require_one(self, "IS_CONCLUSION", "Conclusion", state)
            .await
            .with_context(&ctx)?;
        let person: Person = map_require_one(self, "HAS_PERSON", "Person", state)
            .await
            .with_context(&ctx)?;
        let r#type: Option<RoleType> = self.safe_get("type").with_context(&ctx)?;
        let details: Option<String> = self.safe_get("details").with_context(&ctx)?;
        Ok(EventRole {
            conclusion,
            person,
            r#type,
            details,
        })
    }
}

impl Convertable<Group> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<Group> {
        let ctx = self.gen_ctx();
        node_is(self, "Group")?;
        let subject: Subject = map_require_one(self, "IS_SUBJECT", "Subject", state)
            .await
            .with_context(&ctx)?;
        let names: Vec1<TextValue> = map_conversion(self, "HAS_NAME", "TextValue", state)
            .await
            .with_context(&ctx)?
            .into_vec1()
            .with_context(&ctx)?;
        let date: Option<Date> = map_one_conversion(self, "HAS_DATE", "Date", state)
            .await
            .with_context(&ctx)?;
        let place: Option<PlaceReference> =
            map_one_conversion(self, "HAS_PLACE", "PlaceReference", state)
                .await
                .with_context(&ctx)?;
        let roles: Vec<GroupRole> = map_conversion(self, "HAS_ROLE", "GroupRole", state)
            .await
            .with_context(&ctx)?;
        Ok(Group {
            subject,
            names,
            date,
            place,
            roles,
        })
    }
}

impl Convertable<GroupRole> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<GroupRole> {
        let ctx = self.gen_ctx();
        node_is(self, "GroupRole")?;
        let conclusion: Conclusion = map_require_one(self, "IS_CONCLUSION", "Conclusion", state)
            .await
            .with_context(&ctx)?;
        let person: Person = map_require_one(self, "HAS_PERSON", "Person", state)
            .await
            .with_context(&ctx)?;
        let r#type: Option<GroupRoleType> = self.safe_get("type").with_context(&ctx)?;
        let date: Option<Date> = map_one_conversion(self, "HAS_DATE", "Date", state)
            .await
            .with_context(&ctx)?;
        let details: Option<String> = self.safe_get("details").with_context(&ctx)?;
        Ok(GroupRole {
            conclusion,
            person,
            r#type,
            date,
            details,
        })
    }
}

impl Convertable<Vec<Relationship>> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<Vec<Relationship>> {
        let ctx = self.gen_ctx();
        node_is(self, "Person").with_context(&ctx)?;
        let mut rels = Vec::new();

        let cypher = r#"
	        MATCH (p1:Person)-[r]->(p2:Person)
	        WHERE id(p1) = $id OR id(p2) = $id
	        RETURN type(r) AS relType, properties(r) AS relProps, p1, p2
    	"#;

        let mut result = state
            .db
            .execute(query(cypher).param("id", self.id()))
            .await
            .with_context(&ctx)?;

        while let Some(row) = result.next().await.with_context(&ctx)? {
            let rel_type_str: String = row.need("relType").with_context(&ctx)?;
            let rel_props: std::collections::HashMap<String, serde_json::Value> =
                row.need("relProps").with_context(&ctx)?;
            let p1_node: Node = row.need("p1").with_context(&ctx)?;
            let p2_node: Node = row.need("p2").with_context(&ctx)?;

            let rel_label = match rel_type_str.strip_prefix("X_") {
                Some(s) => s,
                None => continue, // we've found an internal relation between nodes, not a relationship
            };

            let rel_type: RelationshipType = serde_plain::from_str(rel_label)
                .unwrap_or_else(|_| RelationshipType::Other(rel_label.to_string()));

            let inferred: Option<bool> = rel_props.get("inferred").and_then(|v| v.as_bool());

            let person1: Person = <Node as Convertable<Person>>::convert(&p1_node, state)
                .await
                .with_context(&ctx)?;
            let person2: Person = <Node as Convertable<Person>>::convert(&p2_node, state)
                .await
                .with_context(&ctx)?;

            let facts: Vec<Fact> = {
                let uris: Vec<Uri<String>> = rel_props
                    .get("facts")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let mut out: Vec<Fact> = Vec::with_capacity(uris.len());
                for uri in uris {
                    let node: Node = uri.resolve(state).await.with_context(&ctx)?;
                    out.push(
                        <Node as Convertable<Fact>>::convert(&node, state)
                            .await
                            .with_context(&ctx)?,
                    );
                }
                out
            };

            // get the subject URI and resolve it directly to a Subject node
            // we can't use `Resolvable<Node> for Uri<String>` here since that will automatically convert `Subject` nodes to their parents
            // that behavior cannot be changed since this is the one exception to that rule
            let subject: Subject = {
                let subject_uri: Uri<String> = rel_props
                    .get("subject")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .ok_or_else(|| anyhow!("Relationship missing 'subject' URI property"))
                    .with_context(&ctx)?;

                let cypher = "MATCH (obj:Subject)<-[:IDENTIFIES]-(id:Identifier {value: $uri}) RETURN COUNT(obj) AS count, obj";
                let mut result = state
                    .db
                    .execute(query(cypher).param("uri", subject_uri.to_string()))
                    .await
                    .context("Failed to execute Neo4j query for Subject")
                    .with_context(&ctx)?;

                let subject_node = if let Some(row) = result.next().await.with_context(&ctx)? {
                    let count: i64 = row.need("count").with_context(&ctx)?;
                    if count != 1 {
                        bail!(
                            "Expected 1 Subject for URI '{}', got {}",
                            subject_uri,
                            count
                        );
                    }
                    row.need::<Node>("obj").with_context(&ctx)?
                } else {
                    bail!("No Subject found for URI '{}'", subject_uri);
                };

                <Node as Convertable<Subject>>::convert(&subject_node, state)
                    .await
                    .with_context(&ctx)?
            };

            rels.push(Relationship {
                r#type: rel_type,
                inferred,
                person1,
                person2,
                facts,
                subject,
            });
        }

        Ok(rels)
    }
}

impl Resolvable<Node> for Uri<String> {
    async fn resolve(&self, state: &Arc<AppState>) -> Result<Node> {
        let ctx = || format!("Could not convert URI '{}' to node", self);
        let cypher = "MATCH (obj)<-[:IDENTIFIES]-(id:Identifier {value: $uri}) RETURN COUNT(obj) AS count, obj";
        let mut result = state
            .db
            .execute(query(cypher).param("uri", self.to_string()))
            .await
            .context("Failed to execute Neo4j query")
            .with_context(ctx)?;

        if let Some(row) = result
            .next()
            .await
            .context("Failed to read row from Neo4j result")
            .with_context(ctx)?
        {
            let count: i64 = row.need("count").with_context(ctx)?;
            if count > 1 {
                return Err(anyhow!(
                    "Expected 1 object for identifier '{}', got '{}'",
                    self,
                    count
                ))
                .with_context(ctx);
            }

            let node: Node = row.need("obj").with_context(ctx)?;
            if node.labels().contains(&"Subject") {
                Ok(node.resolve(state).await.with_context(ctx)?) // get the parent node if a subject was returned
            } else {
                Ok(node)
            }
        } else {
            Err(anyhow!("No object found for URI '{}'", self)).with_context(ctx)
        }
    }
}

impl Resolvable<Node> for Node {
    async fn resolve(&self, state: &Arc<AppState>) -> Result<Node> {
        let ctx = || format!("Could not convert subject '{}' to parent node", self.id());
        node_is(self, "Subject").with_context(ctx)?;

        let subject_id = self.id();

        let cypher = r#"
        MATCH (obj)<-[:IS_SUBJECT]-(subject)
        WHERE id(subject) = $subject_id
        RETURN COUNT(obj) AS count, obj
    	"#;

        let mut result = state
            .db
            .execute(query(cypher).param("subject_id", subject_id))
            .await
            .context("Failed to execute Neo4j query for Subject resolution")
            .with_context(ctx)?;

        if let Some(row) = result
            .next()
            .await
            .context("Failed to read row from Neo4j result")
            .with_context(ctx)?
        {
            let count: i64 = row.need("count").with_context(ctx)?;

            if count == 0 {
                return Err(anyhow!(
                    "Subject node '{}' has no resolved object",
                    subject_id
                ))
                .with_context(ctx);
            } else if count > 1 {
                return Err(anyhow!(
                    "Subject node '{}' resolves to {} objects, expected 1",
                    subject_id,
                    count
                ))
                .with_context(ctx);
            }

            let obj: Node = row.need("obj").with_context(ctx)?;
            Ok(obj)
        } else {
            Err(anyhow!(
                "No result returned while resolving Subject node '{}'",
                subject_id
            ))
            .with_context(ctx)
        }
    }
}
