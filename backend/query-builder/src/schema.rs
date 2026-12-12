//! Constraints and indexes, kept apart from the query dialect: they are
//! database administration, not queries, and every backend spells them
//! differently.

/// One piece of database schema. Labels name a node label on Neo4j and a
/// table (or `objects.type` value) on SQL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaOp {
    /// `prop` is unique among nodes with `label`.
    Unique { label: String, prop: String },
    /// An index on `props` of nodes with `label`.
    Index { label: String, props: Vec<String> },
}

impl SchemaOp {
    /// A stable name, so creating the same thing twice is a no-op.
    pub fn name(&self) -> String {
        let clean = |s: &str| {
            s.chars()
                .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
                .collect::<String>()
        };
        match self {
            SchemaOp::Unique { label, prop } => format!("stemma_unique_{}_{}", clean(label), clean(prop)),
            SchemaOp::Index { label, props } => format!(
                "stemma_index_{}_{}",
                clean(label),
                props.iter().map(|p| clean(p)).collect::<Vec<_>>().join("_")
            ),
        }
    }

    /// The Neo4j 5 statement for this op.
    #[cfg(feature = "cypher")]
    pub fn to_cypher(&self) -> String {
        use crate::parser::lexer::quote_name;
        match self {
            SchemaOp::Unique { label, prop } => format!(
                "CREATE CONSTRAINT {} IF NOT EXISTS FOR (n:{}) REQUIRE n.{} IS UNIQUE",
                self.name(),
                quote_name(label),
                quote_name(prop)
            ),
            SchemaOp::Index { label, props } => format!(
                "CREATE INDEX {} IF NOT EXISTS FOR (n:{}) ON ({})",
                self.name(),
                quote_name(label),
                props
                    .iter()
                    .map(|p| format!("n.{}", quote_name(p)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
}

#[cfg(all(test, feature = "cypher"))]
mod tests {
    use super::*;

    #[test]
    fn statements_are_idempotent_and_quoted() {
        let u = SchemaOp::Unique { label: "Obj".into(), prop: "_id".into() };
        assert_eq!(
            u.to_cypher(),
            "CREATE CONSTRAINT stemma_unique_obj__id IF NOT EXISTS FOR (n:Obj) REQUIRE n._id IS UNIQUE"
        );
        let i = SchemaOp::Index {
            label: "SearchKey".into(),
            props: vec!["_plugin".into(), "key".into(), "v".into()],
        };
        assert_eq!(
            i.to_cypher(),
            "CREATE INDEX stemma_index_searchkey__plugin_key_v IF NOT EXISTS FOR (n:SearchKey) ON (n._plugin, n.key, n.v)"
        );
        let odd = SchemaOp::Unique { label: "a b".into(), prop: "c d".into() };
        assert!(odd.to_cypher().contains("(n:`a b`) REQUIRE n.`c d`"));
    }
}