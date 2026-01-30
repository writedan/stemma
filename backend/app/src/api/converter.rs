/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/
use crate::AppState;
use gedcomx_date::DateRepr;
use gedcomx_data::*;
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
            "[map_node] Failed to map anchor node to relationship of '{}' for nodes of type '{}'",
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

/// Cardinality constraint for relationship mapping
enum Cardinality {
    Many,
    Optional,
    Required,
}

/// Helper function for chaining `map_nodes` and `convert_nodes` with cardinality checking
async fn map_and_convert<T>(
    node: &Node,
    relation: &str,
    r#type: &str,
    state: &Arc<AppState>,
    cardinality: Cardinality,
) -> Result<Vec<T>>
where
    Node: Convertable<T>,
    T: Send,
{
    let nodes = map_node(node, relation, r#type, state)
        .await
        .context("[map_and_convert] Failed to get node vector for conversion")?;
    let vec = convert_nodes(nodes, state)
        .await
        .context(format!("[map_and_convert] Failed to convert node vector to '{}' vector", r#type))?;
    
    match cardinality {
        Cardinality::Many => Ok(vec),
        Cardinality::Optional => {
            if vec.len() > 1 {
                bail!("[map_and_convert] Expected 0 or 1 '{}', found {} for node '{}' via '{}'", r#type, vec.len(), node.id(), relation);
            }
            Ok(vec)
        }
        Cardinality::Required => {
            if vec.len() != 1 {
                bail!("[map_and_convert] Expected 1 '{}', found {} for node '{}' via '{}'", r#type, vec.len(), node.id(), relation);
            }
            Ok(vec)
        }
    }
}

/// Helper function for many relationships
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
    map_and_convert(node, relation, r#type, state, Cardinality::Many).await
}

/// Helper function for optional (0 or 1) relationships
async fn map_one_conversion<T>(
    node: &Node,
    relation: &str,
    r#type: &str,
    state: &Arc<AppState>,
) -> Result<Option<T>>
where
    Node: Convertable<T>,
    T: Send,
{
    let v = map_and_convert(node, relation, r#type, state, Cardinality::Optional).await?;
    Ok(v.into_iter().next())
}

/// Helper function for required (exactly 1) relationships
async fn map_require_one<T>(
    node: &Node,
    relation: &str,
    r#type: &str,
    state: &Arc<AppState>,
) -> Result<T>
where
    Node: Convertable<T>,
    T: Send,
{
    let v = map_and_convert(node, relation, r#type, state, Cardinality::Required).await?;
    Ok(v.into_iter().next().unwrap())
}

/// A helper method to get a friendlier error interface.
pub fn parse_uri(uri: String) -> Result<Uri<String>> {
    Uri::parse(uri.clone())
        .map_err(|(err, input)| anyhow!("[parse_uri] Failed to parse URI '{}': {}", input, err))
}

/// See `Convertable`.
pub trait Resolvable<R> {
    async fn resolve(&self, state: &Arc<AppState>) -> Result<R>;
}

/// A type which implements `Convertable` or `Resolvable` means variables of that type can be transformed into a particular type `T`. The only difference is that types implementing `Convertable` are guaranteed to be returnable from an axum thread.
/// It is important to note that conversions are expensive as they require multiple queries to the database. They should only be used when it is really desirable to get a fully worked out GEDCOM object. In other cases a specifically designed query should be preferred.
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
        Vec1::try_from_vec(self).context("[into_vec1] Unexpected empty vector")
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
        Box::new(move || format!("[Convertable::convert] Failed to convert node '{}' to '{}'", id, label))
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
                    .context(format!("[SafeNodeGetter::safe_get] Failed to get node key '{}'", key))?,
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
            None => bail!("[SafeNodeGetter::need] Missing required node key '{}'", key),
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
        Ok(self.get::<T>(key).context(format!("[SafeNodeGetter::need] Failed to get row key '{}'", key))?)
    }
}

/// Macro to reduce boilerplate in Convertable implementations
macro_rules! impl_convertable {
    ($type:ty, $label:expr, |$self:ident, $state:ident, $ctx:ident| $body:block) => {
        impl Convertable<$type> for Node {
            async fn convert(&$self, $state: &Arc<AppState>) -> Result<$type> {
                let $ctx = $self.gen_ctx();
                node_is($self, $label).with_context(&$ctx)?;
                $body
            }
        }
    };
}

impl_convertable!(TextValue, "TextValue", |self, _state, ctx| {
    Ok(TextValue {
        lang: self.safe_get("lang").with_context(&ctx)?,
        value: self.need("value").with_context(&ctx)?,
    })
});

impl_convertable!(Qualifier, "Qualifier", |self, _state, ctx| {
    Ok(Qualifier {
        name: self.need("name").with_context(&ctx)?,
        value: self.safe_get("value").with_context(&ctx)?,
    })
});

impl_convertable!(OnlineAccount, "OnlineAccount", |self, _state, ctx| {
    Ok(OnlineAccount {
        service_homepage: self.need("serviceHomepage").with_context(&ctx)?,
        account_name: self.need("accountName").with_context(&ctx)?,
    })
});

impl_convertable!(Address, "Address", |self, _state, ctx| {
    Ok(Address {
        value: self.safe_get("value").with_context(&ctx)?,
        city: self.safe_get("city").with_context(&ctx)?,
        country: self.safe_get("country").with_context(&ctx)?,
        postal_code: self.safe_get("postalCode").with_context(&ctx)?,
        state_or_province: self.safe_get("stateOrProvince").with_context(&ctx)?,
        street: self.safe_get("street").with_context(&ctx)?,
        street2: self.safe_get("street2").with_context(&ctx)?,
        street3: self.safe_get("street3").with_context(&ctx)?,
        street4: self.safe_get("street4").with_context(&ctx)?,
        street5: self.safe_get("street5").with_context(&ctx)?,
        street6: self.safe_get("street6").with_context(&ctx)?,
    })
});

impl_convertable!(SourceCitation, "SourceCitation", |self, _state, ctx| {
    Ok(SourceCitation {
        lang: self.safe_get("lang").with_context(&ctx)?,
        value: self.need("value").with_context(&ctx)?,
    })
});

impl_convertable!(Date, "Date", |self, _state, ctx| {
    Ok(Date {
        original: self.safe_get("original").with_context(&ctx)?,
        formal: self.safe_get("formal").with_context(&ctx)?,
    })
});

impl_convertable!(Identifier, "Identifier", |self, _state, ctx| {
    Ok(Identifier {
        r#type: self.safe_get("type").with_context(&ctx)?,
        value: self.need("value").with_context(&ctx)?,
    })
});

impl_convertable!(NamePart, "NamePart", |self, state, ctx| {
    Ok(NamePart {
        r#type: self.safe_get("type").with_context(&ctx)?,
        value: self.need("value").with_context(&ctx)?,
        qualifiers: map_conversion(self, "HAS_QUALIFIER", "Qualifier", state)
            .await
            .with_context(&ctx)?,
    })
});

impl_convertable!(NameForm, "NameForm", |self, state, ctx| {
    Ok(NameForm {
        lang: self.safe_get("lang").with_context(&ctx)?,
        full_text: self.safe_get("fullText").with_context(&ctx)?,
        parts: map_conversion(self, "HAS_NAME_PART", "NamePart", state)
            .await
            .with_context(&ctx)?,
    })
});

impl_convertable!(Attribution, "Attribution", |self, state, ctx| {
    Ok(Attribution {
        contributor: map_one_conversion(self, "HAS_CONTRIBUTOR", "Agent", state)
            .await
            .with_context(&ctx)?,
        modified: self.safe_get("modified").with_context(&ctx)?,
        change_message: self.safe_get("changeMessage").with_context(&ctx)?,
        creator: map_one_conversion(self, "HAS_CREATOR", "Agent", state)
            .await
            .with_context(&ctx)?,
        created: self.safe_get("created").with_context(&ctx)?,
    })
});

impl_convertable!(Note, "Note", |self, state, ctx| {
    Ok(Note {
        lang: self.safe_get("lang").with_context(&ctx)?,
        subject: self.safe_get("subject").with_context(&ctx)?,
        text: self.need("text").with_context(&ctx)?,
        attribution: map_one_conversion(self, "HAS_ATTRIBUTION", "Attribution", state)
            .await
            .with_context(&ctx)?,
    })
});

impl_convertable!(Coverage, "Coverage", |self, state, ctx| {
    Ok(Coverage {
        spatial: self.safe_get("spatial").with_context(&ctx)?,
        temporal: map_one_conversion(self, "HAS_DATE", "Date", state)
            .await
            .with_context(&ctx)?,
    })
});

impl_convertable!(Conclusion, "Conclusion", |self, state, ctx| {
    Ok(Conclusion {
        id: self.safe_get("id").with_context(&ctx)?,
        lang: self.safe_get("lang").with_context(&ctx)?,
        sources: map_conversion(self, "HAS_SOURCE", "SourceReference", state)
            .await
            .with_context(&ctx)?,
        analysis: map_one_conversion(self, "HAS_DOCUMENT", "Document", state)
            .await
            .with_context(&ctx)?,
        notes: map_conversion(self, "HAS_NOTE", "Note", state)
            .await
            .with_context(&ctx)?,
        confidence: self.safe_get("confidence").with_context(&ctx)?,
        attribution: map_one_conversion(self, "HAS_ATTRIBUTION", "Attribution", state)
            .await
            .with_context(&ctx)?,
    })
});

impl<T> Convertable<Box<T>> for Node where Node: Convertable<T> {
	async fn convert(&self, state: &Arc<AppState>) -> Result<Box<T>> {
		Ok(Box::new(<Node as Convertable<T>>::convert(self, state).await?))
	}
}

impl_convertable!(SourceReference, "SourceReference", |self, state, ctx| {
    Ok(SourceReference {
        description: map_require_one(self, "HAS_DESCRIPTION", "SourceDescription", state)
            .await
            .with_context(&ctx)?,
        attribution: map_one_conversion(self, "HAS_ATTRIBUTION", "Attribution", state)
            .await
            .with_context(&ctx)?,
        qualifiers: map_conversion(self, "HAS_QUALIFIER", "Qualifier", state)
            .await
            .with_context(&ctx)?,
    })
});

impl_convertable!(SourceDescription, "SourceDescription", |self, state, ctx| {
    Ok(SourceDescription {
        id: self.safe_get("id").with_context(&ctx)?,
        resource_type: self.safe_get("resourceType").with_context(&ctx)?,
        citations: map_conversion(self, "HAS_CITATION", "SourceCitation", state)
            .await
            .with_context(&ctx)?
            .into_vec1()
            .with_context(&ctx)?,
        media_type: self.safe_get("mediaType").with_context(&ctx)?,
        about: self.safe_get("about").with_context(&ctx)?,
        mediator: map_one_conversion(self, "HAS_MEDIATOR", "Agent", state)
            .await
            .with_context(&ctx)?,
        publisher: map_one_conversion(self, "HAS_PUBLISHER", "Agent", state)
            .await
            .with_context(&ctx)?,
        authors: map_conversion(self, "HAS_AUTHOR", "Agent", state)
            .await
            .with_context(&ctx)?,
        sources: map_conversion(self, "HAS_SOURCE", "SourceReference", state)
            .await
            .with_context(&ctx)?,
        analysis: map_one_conversion(self, "HAS_ANALYSIS", "Document", state)
            .await
            .with_context(&ctx)?,
        component_of: map_one_conversion(self, "PART_OF", "SourceReference", state)
            .await
            .with_context(&ctx)?,
        titles: map_conversion(self, "HAS_TITLE", "TextValue", state)
            .await
            .with_context(&ctx)?,
        notes: map_conversion(self, "HAS_NOTE", "Note", state)
            .await
            .with_context(&ctx)?,
        attribution: map_one_conversion(self, "HAS_ATTRIBUTION", "Attribution", state)
            .await
            .with_context(&ctx)?,
        rights: self.safe_get("rights").with_context(&ctx)?.unwrap_or_default(),
        coverage: map_one_conversion(self, "HAS_COVERAGE", "Coverage", state)
            .await
            .with_context(&ctx)?,
        descriptions: map_conversion(self, "HAS_DESCRIPTION", "TextValue", state)
            .await
            .with_context(&ctx)?,
        identifiers: map_conversion(self, "IDENTIFIES", "Identifier", state)
            .await
            .with_context(&ctx)?
            .into_vec1()
            .with_context(&ctx)?,
        created: self.safe_get("created").with_context(&ctx)?,
        modified: self.safe_get("modified").with_context(&ctx)?,
        published: self.safe_get("published").with_context(&ctx)?,
        repository: map_one_conversion(self, "HAS_REPOSITORY", "Agent", state)
            .await
            .with_context(&ctx)?,
    })
});

impl_convertable!(Subject, "Subject", |self, state, ctx| {
    Ok(Subject {
        conclusion: map_require_one(self, "IS_CONCLUSION", "Conclusion", state)
            .await
            .with_context(&ctx)?,
        extracted: self.safe_get("extracted").with_context(&ctx)?,
        evidence: map_conversion(self, "HAS_EVIDENCE", "EvidenceReference", state)
            .await
            .with_context(&ctx)?,
        media: map_conversion(self, "HAS_MEDIA", "SourceReference", state)
            .await
            .with_context(&ctx)?,
        identifiers: map_conversion(self, "IDENTIFIES", "Identifier", state)
            .await
            .with_context(&ctx)?
            .into_vec1()
            .with_context(&ctx)?,
    })
});

impl_convertable!(EvidenceReference, "EvidenceReference", |self, state, ctx| {
    Ok(EvidenceReference {
        resource: map_require_one(self, "HAS_RESOURCE", "Subject", state)
            .await
            .with_context(&ctx)?,
        attribution: map_one_conversion(self, "HAS_ATTRIBUTION", "Attribution", state)
            .await
            .with_context(&ctx)?,
    })
});

impl_convertable!(Document, "Document", |self, state, ctx| {
    Ok(Document {
        conclusion: map_require_one(self, "IS_CONCLUSION", "Conclusion", state)
            .await
            .with_context(&ctx)?,
        r#type: self.safe_get("type").with_context(&ctx)?,
        extracted: self.safe_get("extracted").with_context(&ctx)?,
        text_type: self.safe_get("textType").with_context(&ctx)?,
        text: self.need("text").with_context(&ctx)?,
        attribution: map_one_conversion(self, "HAS_ATTRIBUTION", "Attribution", state)
            .await
            .with_context(&ctx)?,
    })
});

impl_convertable!(PlaceDescription, "PlaceDescription", |self, state, ctx| {
    Ok(PlaceDescription {
        names: map_conversion(self, "HAS_NAME", "TextValue", state)
            .await
            .with_context(&ctx)?
            .into_vec1()
            .with_context(&ctx)?,
        r#type: self.safe_get("type").with_context(&ctx)?,
        place: self.safe_get("place").with_context(&ctx)?,
        jurisdiction: map_one_conversion(self, "HAS_JURISDICTION", "PlaceDescription", state)
            .await
            .with_context(&ctx)?,
        latitude: self.safe_get("latitude").with_context(&ctx)?,
        longitude: self.safe_get("longitude").with_context(&ctx)?,
        temporal_description: map_one_conversion(self, "HAS_DATE", "Date", state)
            .await
            .with_context(&ctx)?,
        spatial_description: self.safe_get("spatialDescription").with_context(&ctx)?,
        subject: map_require_one(self, "IS_SUBJECT", "Subject", state)
            .await
            .with_context(&ctx)?,
    })
});

impl_convertable!(PlaceReference, "PlaceReference", |self, state, ctx| {
    Ok(PlaceReference {
        original: self.safe_get("original").with_context(&ctx)?,
        description: map_one_conversion(self, "HAS_PLACE", "PlaceDescription", state)
            .await
            .with_context(&ctx)?,
    })
});

impl_convertable!(Gender, "Gender", |self, state, ctx| {
    Ok(Gender {
        r#type: self.need("type").with_context(&ctx)?,
        conclusion: map_require_one(self, "IS_CONCLUSION", "Conclusion", state)
            .await
            .with_context(&ctx)?,
    })
});

impl_convertable!(Name, "Name", |self, state, ctx| {
    Ok(Name {
        r#type: self.safe_get("type").with_context(&ctx)?,
        name_forms: map_conversion(self, "HAS_NAME_FORM", "NameForm", state)
            .await
            .with_context(&ctx)?
            .into_vec1()
            .with_context(&ctx)?,
        date: map_one_conversion(self, "HAS_DATE", "Date", state)
            .await
            .with_context(&ctx)?,
        conclusion: map_require_one(self, "IS_CONCLUSION", "Conclusion", state)
            .await
            .with_context(&ctx)?,
    })
});

impl_convertable!(Fact, "Fact", |self, state, ctx| {
    Ok(Fact {
        r#type: self.need("type").with_context(&ctx)?,
        date: map_one_conversion(self, "HAS_DATE", "Date", state)
            .await
            .with_context(&ctx)?,
        place: map_one_conversion(self, "HAS_PLACE", "PlaceReference", state)
            .await
            .with_context(&ctx)?,
        value: self.safe_get("value").with_context(&ctx)?,
        qualifiers: map_conversion(self, "HAS_QUALIFIER", "Qualifier", state)
            .await
            .with_context(&ctx)?,
        conclusion: map_require_one(self, "IS_CONCLUSION", "Conclusion", state)
            .await
            .with_context(&ctx)?,
    })
});

impl_convertable!(Person, "Person", |self, state, ctx| {
    Ok(Person {
        private: self.safe_get("private").with_context(&ctx)?,
        sex: map_one_conversion(self, "HAS_GENDER", "Gender", state)
            .await
            .with_context(&ctx)?,
        names: map_conversion(self, "HAS_NAME", "Name", state)
            .await
            .with_context(&ctx)?,
        facts: map_conversion(self, "HAS_FACT", "Fact", state)
            .await
            .with_context(&ctx)?,
        subject: map_require_one(self, "IS_SUBJECT", "Subject", state)
            .await
            .with_context(&ctx)?,
    })
});

impl_convertable!(Agent, "Agent", |self, state, ctx| {
    Ok(Agent {
        id: self.safe_get("id").with_context(&ctx)?,
        identifiers: map_conversion(self, "IDENTIFIES", "Identifier", state)
            .await
            .with_context(&ctx)?
            .into_vec1()
            .with_context(&ctx)?,
        names: map_conversion(self, "HAS_NAME", "TextValue", state)
            .await
            .with_context(&ctx)?,
        homepage: self.safe_get("homepage").with_context(&ctx)?,
        openid: self.safe_get("openid").with_context(&ctx)?,
        accounts: map_conversion(self, "HAS_ACCOUNT", "OnlineAccount", state)
            .await
            .with_context(&ctx)?,
        emails: self.safe_get("emails").with_context(&ctx)?.unwrap_or_default(),
        phones: self.safe_get("phones").with_context(&ctx)?.unwrap_or_default(),
        addresses: map_conversion(self, "HAS_ADDRESS", "Address", state)
            .await
            .with_context(&ctx)?,
        person: map_one_conversion(self, "HAS_PERSON", "Person", state)
            .await
            .with_context(&ctx)?,
    })
});

impl_convertable!(Event, "Event", |self, state, ctx| {
    Ok(Event {
        subject: map_require_one(self, "IS_SUBJECT", "Subject", state)
            .await
            .with_context(&ctx)?,
        r#type: self.safe_get("type").with_context(&ctx)?,
        date: map_one_conversion(self, "HAS_DATE", "Date", state)
            .await
            .with_context(&ctx)?,
        place: map_one_conversion(self, "HAS_PLACE", "PlaceReference", state)
            .await
            .with_context(&ctx)?,
        roles: map_conversion(self, "HAS_EVENT_ROLE", "EventRole", state)
            .await
            .with_context(&ctx)?,
    })
});

impl_convertable!(EventRole, "EventRole", |self, state, ctx| {
    Ok(EventRole {
        conclusion: map_require_one(self, "IS_CONCLUSION", "Conclusion", state)
            .await
            .with_context(&ctx)?,
        person: map_require_one(self, "HAS_PERSON", "Person", state)
            .await
            .with_context(&ctx)?,
        r#type: self.safe_get("type").with_context(&ctx)?,
        details: self.safe_get("details").with_context(&ctx)?,
    })
});

impl_convertable!(Group, "Group", |self, state, ctx| {
    Ok(Group {
        subject: map_require_one(self, "IS_SUBJECT", "Subject", state)
            .await
            .with_context(&ctx)?,
        names: map_conversion(self, "HAS_NAME", "TextValue", state)
            .await
            .with_context(&ctx)?
            .into_vec1()
            .with_context(&ctx)?,
        date: map_one_conversion(self, "HAS_DATE", "Date", state)
            .await
            .with_context(&ctx)?,
        place: map_one_conversion(self, "HAS_PLACE", "PlaceReference", state)
            .await
            .with_context(&ctx)?,
        roles: map_conversion(self, "HAS_ROLE", "GroupRole", state)
            .await
            .with_context(&ctx)?,
    })
});

impl_convertable!(GroupRole, "GroupRole", |self, state, ctx| {
    Ok(GroupRole {
        conclusion: map_require_one(self, "IS_CONCLUSION", "Conclusion", state)
            .await
            .with_context(&ctx)?,
        person: map_require_one(self, "HAS_PERSON", "Person", state)
            .await
            .with_context(&ctx)?,
        r#type: self.safe_get("type").with_context(&ctx)?,
        date: map_one_conversion(self, "HAS_DATE", "Date", state)
            .await
            .with_context(&ctx)?,
        details: self.safe_get("details").with_context(&ctx)?,
    })
});

async fn convert_relationships_for_person(
    node: &Node,
    state: &Arc<AppState>,
) -> Result<Vec<Relationship>> {
    let ctx = || format!("[convert_relationships_for_person] Could not convert relationships for person node '{}'", node.id());
    
    let cypher = r#"
        MATCH (p1:Person)-[r]->(p2:Person)
        WHERE id(p1) = $id OR id(p2) = $id
        RETURN type(r) AS relType, properties(r) AS relProps, p1, p2
    "#;

    let mut result = state
        .db
        .execute(query(cypher).param("id", node.id()))
        .await
        .with_context(ctx)?;

    let mut rels = Vec::new();

    while let Some(row) = result.next().await.with_context(ctx)? {
        let rel_type_str: String = row.need("relType").with_context(ctx)?;
        let rel_props: std::collections::HashMap<String, serde_json::Value> =
            row.need("relProps").with_context(ctx)?;
        let p1_node: Node = row.need("p1").with_context(ctx)?;
        let p2_node: Node = row.need("p2").with_context(ctx)?;

        // skip internal relations
        let rel_label = match rel_type_str.strip_prefix("R_") {
            Some(s) => s,
            None => continue,
        };

        let rel_type: RelationshipType = serde_plain::from_str(rel_label)
            .unwrap_or_else(|_| RelationshipType::Other(rel_label.to_string()));

        let inferred: Option<bool> = rel_props.get("inferred").and_then(|v| v.as_bool());

        let person1: Person = <Node as Convertable<Person>>::convert(&p1_node, state)
            .await
            .with_context(ctx)?;
        let person2: Person = <Node as Convertable<Person>>::convert(&p2_node, state)
            .await
            .with_context(ctx)?;

        let facts: Vec<Fact> = {
            let uris: Vec<Uri<String>> = rel_props
                .get("facts")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            let mut out: Vec<Fact> = Vec::with_capacity(uris.len());
            for uri in uris {
                let node: Node = uri.resolve(state).await.with_context(ctx)?;
                out.push(
                    <Node as Convertable<Fact>>::convert(&node, state)
                        .await
                        .with_context(ctx)?,
                );
            }
            out
        };

        // get the subject URI and resolve it directly to a Subject node
        let subject: Subject = {
            let subject_uri: Uri<String> = rel_props
                .get("subject")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .ok_or_else(|| anyhow!("[convert_relationships_for_person] Relationship missing 'subject' URI property"))
                .with_context(ctx)?;

            let cypher = "MATCH (obj:Subject)<-[:IDENTIFIES]-(id:Identifier {value: $uri}) RETURN COUNT(obj) AS count, obj";
            let mut result = state
                .db
                .execute(query(cypher).param("uri", subject_uri.to_string()))
                .await
                .context("[convert_relationships_for_person] Failed to execute Neo4j query for Subject")
                .with_context(ctx)?;

            let subject_node = if let Some(row) = result.next().await.with_context(ctx)? {
                let count: i64 = row.need("count").with_context(ctx)?;
                if count != 1 {
                    bail!(
                        "[convert_relationships_for_person] Expected 1 Subject for URI '{}', got {}",
                        subject_uri,
                        count
                    );
                }
                row.need::<Node>("obj").with_context(ctx)?
            } else {
                bail!("[convert_relationships_for_person] No Subject found for URI '{}'", subject_uri);
            };

            <Node as Convertable<Subject>>::convert(&subject_node, state)
                .await
                .with_context(ctx)?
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

impl Convertable<Vec<Relationship>> for Node {
    async fn convert(&self, state: &Arc<AppState>) -> Result<Vec<Relationship>> {
        let ctx = self.gen_ctx();
        node_is(self, "Person").with_context(&ctx)?;
        convert_relationships_for_person(self, state).await
    }
}

impl Resolvable<Node> for Uri<String> {
    async fn resolve(&self, state: &Arc<AppState>) -> Result<Node> {
        let ctx = || format!("[Resolvable::resolve] Could not convert URI '{}' to node", self);
        let cypher = "MATCH (obj)<-[:IDENTIFIES]-(id:Identifier {value: $uri}) RETURN COUNT(obj) AS count, obj";
        let mut result = state
            .db
            .execute(query(cypher).param("uri", self.to_string()))
            .await
            .context("[Resolvable::resolve] Failed to execute Neo4j query")
            .with_context(ctx)?;

        if let Some(row) = result
            .next()
            .await
            .context("[Resolvable::resolve] Failed to read row from Neo4j result")
            .with_context(ctx)?
        {
            let count: i64 = row.need("count").with_context(ctx)?;
            if count > 1 {
                return Err(anyhow!(
                    "[Resolvable::resolve] Expected 1 object for identifier '{}', got '{}'",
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
        let ctx = || format!("[Resolvable::resolve] Could not convert subject '{}' to parent node", self.id());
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
            .context("[Resolvable::resolve] Failed to execute Neo4j query for Subject resolution")
            .with_context(ctx)?;

        if let Some(row) = result
            .next()
            .await
            .context("[Resolvable::resolve] Failed to read row from Neo4j result")
            .with_context(ctx)?
        {
            let count: i64 = row.need("count").with_context(ctx)?;

            if count == 0 {
                return Err(anyhow!(
                    "[Resolvable::resolve] Subject node '{}' has no resolved object",
                    subject_id
                ))
                .with_context(ctx);
            } else if count > 1 {
                return Err(anyhow!(
                    "[Resolvable::resolve] Subject node '{}' resolves to {} objects, expected 1",
                    subject_id,
                    count
                ))
                .with_context(ctx);
            }

            let obj: Node = row.need("obj").with_context(ctx)?;
            Ok(obj)
        } else {
            Err(anyhow!(
                "[Resolvable::resolve] No result returned while resolving Subject node '{}'",
                subject_id
            ))
            .with_context(ctx)
        }
    }
}