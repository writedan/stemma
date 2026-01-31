#[cfg(test)]
mod tests {
    use crate::*;

    #[test]
    fn test_node_macro() {
        let n1 = node!("u");
        assert_eq!(n1.variable, "u");
        assert_eq!(n1.label, None);

        let n2 = node!("u", "User");
        assert_eq!(n2.variable, "u");
        assert_eq!(n2.label, Some("User".to_string()));

        let n3 = node!("u", "User", {
            "age" => prop!(25),
            "name" => prop!("Alice")
        });

        assert_eq!(n3.properties.len(), 2);
    }

    #[test]
    fn test_relation_macro() {
        let r1 = relation!(r: a => b);
        assert_eq!(r1.direction, Direction::Outgoing);
        assert_eq!(r1.variable, "r");
        assert_eq!(r1.from, "a");
        assert_eq!(r1.to, "b");

        let r2 = relation!(r: a <= b);
        assert_eq!(r2.direction, Direction::Incoming);

        let r3 = relation!(r: a <=> b);
        assert_eq!(r3.direction, Direction::Either);

        let r4 = relation!(follows: u1 => u2, "FOLLOWS");
        assert_eq!(r4.label, Some("FOLLOWS".to_string()));
        assert_eq!(r4.variable, "follows");
    }

    #[test]
    fn test_where_clause_macro() {
        let w1 = where_clause!(u.age > 18);
        match w1 {
            WhereClause::PropertyGreaterThan { variable, property, .. } => {
                assert_eq!(variable, "u");
                assert_eq!(property, "age");
            }
            _ => panic!("Wrong variant"),
        }

        let w2 = where_clause!(u.name == "Alice");
        match w2 {
            WhereClause::PropertyEquals { variable, property, .. } => {
                assert_eq!(variable, "u");
                assert_eq!(property, "name");
            }
            _ => panic!("Wrong variant"),
        }

        let w3 = where_clause!(exists u.email);
        match w3 {
            WhereClause::PropertyExists { variable, property } => {
                assert_eq!(variable, "u");
                assert_eq!(property, "email");
            }
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_query_builder() {
        let query = Query::new()
            .match_node(node!("u1", "User"))
            .match_relation(relation!(follows: u1 => u2, "FOLLOWS"))
            .match_node(node!("u2", "User"))
            .where_clause(where_clause!(u1.age > 18))
            .where_clause(where_clause!(u2.active == true))
            .return_vars(&["u1", "u2"])
            .limit(10);

        assert_eq!(query.matches.len(), 3);
        assert_eq!(query.where_clauses.len(), 2);
        assert_eq!(query.limit, Some(10));
    }

    #[test]
    fn test_complex_where_clauses() {
        let w1 = where_clause!(u.age > 18);
        let w2 = where_clause!(u.active == true);
        let combined = where_clause!((w1) && (w2));

        match combined {
            WhereClause::And(_, _) => {}
            _ => panic!("Should be And variant"),
        }
    }

    #[test]
    fn test_where_in() {
        let w = where_clause!(u.country in ["USA", "Canada", "Mexico"]);
        match w {
            WhereClause::PropertyIn { variable, property, values } => {
                assert_eq!(variable, "u");
                assert_eq!(property, "country");
                assert_eq!(values.len(), 3);
            }
            _ => panic!("Wrong variant"),
        }
    }

    // --- PropertyValue Tests ---

    #[test]
    fn test_property_value_from_string() {
        let pv = PropertyValue::from(String::from("test"));
        match pv {
            PropertyValue::String(s) => assert_eq!(s, "test"),
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_property_value_from_str() {
        let pv = PropertyValue::from("test");
        match pv {
            PropertyValue::String(s) => assert_eq!(s, "test"),
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_property_value_from_i64() {
        let pv = PropertyValue::from(42i64);
        match pv {
            PropertyValue::Integer(i) => assert_eq!(i, 42),
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_property_value_from_i32() {
        let pv = PropertyValue::from(42i32);
        match pv {
            PropertyValue::Integer(i) => assert_eq!(i, 42),
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_property_value_from_f64() {
        let pv = PropertyValue::from(3.14f64);
        match pv {
            PropertyValue::Float(f) => assert_eq!(f, 3.14),
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_property_value_from_bool() {
        let pv = PropertyValue::from(true);
        match pv {
            PropertyValue::Boolean(b) => assert_eq!(b, true),
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_property_value_from_vec_string() {
        let pv = PropertyValue::from(vec!["a".to_string(), "b".to_string()]);
        match pv {
            PropertyValue::StringArray(v) => assert_eq!(v.len(), 2),
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_property_value_from_vec_i64() {
        let pv = PropertyValue::from(vec![1i64, 2i64, 3i64]);
        match pv {
            PropertyValue::IntegerArray(v) => assert_eq!(v.len(), 3),
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_property_value_from_vec_f64() {
        let pv = PropertyValue::from(vec![1.0f64, 2.0f64]);
        match pv {
            PropertyValue::FloatArray(v) => assert_eq!(v.len(), 2),
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_property_value_from_vec_bool() {
        let pv = PropertyValue::from(vec![true, false, true]);
        match pv {
            PropertyValue::BooleanArray(v) => assert_eq!(v.len(), 3),
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_property_value_equality() {
        let pv1 = PropertyValue::String("test".to_string());
        let pv2 = PropertyValue::String("test".to_string());
        assert_eq!(pv1, pv2);

        let pv3 = PropertyValue::Integer(42);
        let pv4 = PropertyValue::Integer(42);
        assert_eq!(pv3, pv4);

        let pv5 = PropertyValue::Float(3.14);
        let pv6 = PropertyValue::Float(3.14);
        assert_eq!(pv5, pv6);

        let pv7 = PropertyValue::Boolean(true);
        let pv8 = PropertyValue::Boolean(true);
        assert_eq!(pv7, pv8);
    }

    // --- NodeMatch Tests ---

    #[test]
    fn test_node_match_new() {
        let nm = NodeMatch::new("user");
        assert_eq!(nm.variable, "user");
        assert_eq!(nm.label, None);
        assert!(nm.properties.is_empty());
    }

    #[test]
    fn test_node_match_with_label() {
        let nm = NodeMatch::new("user").with_label("Person");
        assert_eq!(nm.label, Some("Person".to_string()));
    }

    #[test]
    fn test_node_match_with_property() {
        let nm = NodeMatch::new("user").with_property("age", PropertyValue::Integer(25));
        assert_eq!(nm.properties.get("age"), Some(&PropertyValue::Integer(25)));
    }

    #[test]
    fn test_node_match_chaining() {
        let nm = NodeMatch::new("user")
            .with_label("Person")
            .with_property("age", PropertyValue::Integer(25))
            .with_property("name", PropertyValue::String("Alice".to_string()));
        
        assert_eq!(nm.variable, "user");
        assert_eq!(nm.label, Some("Person".to_string()));
        assert_eq!(nm.properties.len(), 2);
    }

    // --- RelationMatch Tests ---

    #[test]
    fn test_relation_match_new() {
        let rm = RelationMatch::new("rel", "from", "to");
        assert_eq!(rm.variable, "rel");
        assert_eq!(rm.from, "from");
        assert_eq!(rm.to, "to");
        assert_eq!(rm.direction, Direction::Either);
        assert!(rm.properties.is_empty());
    }

    #[test]
    fn test_relation_match_with_label() {
        let rm = RelationMatch::new("rel", "from", "to").with_label("KNOWS");
        assert_eq!(rm.label, Some("KNOWS".to_string()));
    }

    #[test]
    fn test_relation_match_with_direction() {
        let rm = RelationMatch::new("rel", "from", "to").with_direction(Direction::Outgoing);
        assert_eq!(rm.direction, Direction::Outgoing);
    }

    #[test]
    fn test_relation_match_outgoing() {
        let rm = RelationMatch::new("rel", "from", "to").outgoing();
        assert_eq!(rm.direction, Direction::Outgoing);
    }

    #[test]
    fn test_relation_match_incoming() {
        let rm = RelationMatch::new("rel", "from", "to").incoming();
        assert_eq!(rm.direction, Direction::Incoming);
    }

    #[test]
    fn test_relation_match_with_property() {
        let rm = RelationMatch::new("rel", "from", "to")
            .with_property("weight", PropertyValue::Float(0.5));
        assert_eq!(rm.properties.get("weight"), Some(&PropertyValue::Float(0.5)));
    }

    #[test]
    fn test_relation_match_chaining() {
        let rm = RelationMatch::new("rel", "from", "to")
            .with_label("KNOWS")
            .outgoing()
            .with_property("since", PropertyValue::Integer(2020));
        
        assert_eq!(rm.label, Some("KNOWS".to_string()));
        assert_eq!(rm.direction, Direction::Outgoing);
        assert_eq!(rm.properties.len(), 1);
    }

    // --- Query Builder Tests ---

    #[test]
    fn test_query_new() {
        let query = Query::new();
        assert!(query.matches.is_empty());
        assert!(query.where_clauses.is_empty());
        assert_eq!(query.return_clause, None);
        assert!(query.order_by.is_empty());
        assert_eq!(query.limit, None);
        assert_eq!(query.skip, None);
    }

    #[test]
    fn test_query_default() {
        let query = Query::default();
        assert!(query.matches.is_empty());
    }

    #[test]
    fn test_query_match_node() {
        let query = Query::new().match_node(NodeMatch::new("u"));
        assert_eq!(query.matches.len(), 1);
        match &query.matches[0] {
            MatchClause::Node { variable, .. } => assert_eq!(variable, "u"),
            _ => panic!("Wrong match clause type"),
        }
    }

    #[test]
    fn test_query_match_relation() {
        let query = Query::new().match_relation(RelationMatch::new("r", "a", "b"));
        assert_eq!(query.matches.len(), 1);
        match &query.matches[0] {
            MatchClause::Relation { variable, .. } => assert_eq!(variable, "r"),
            _ => panic!("Wrong match clause type"),
        }
    }

    #[test]
    fn test_query_where_clause() {
        let query = Query::new().where_clause(Where::property_equals("u", "age", PropertyValue::Integer(25)));
        assert_eq!(query.where_clauses.len(), 1);
    }

    #[test]
    fn test_query_return_vars() {
        let query = Query::new().return_vars(&["u", "v"]);
        assert!(query.return_clause.is_some());
        let return_clause = query.return_clause.unwrap();
        assert_eq!(return_clause.items.len(), 2);
        assert_eq!(return_clause.distinct, false);
    }

    #[test]
    fn test_query_return_items() {
        let items = vec![
            ReturnItem::Variable("u".to_string()),
            ReturnItem::Property { variable: "u".to_string(), property: "name".to_string() },
        ];
        let query = Query::new().return_items(items);
        assert!(query.return_clause.is_some());
        let return_clause = query.return_clause.unwrap();
        assert_eq!(return_clause.items.len(), 2);
        assert_eq!(return_clause.distinct, false);
    }

    #[test]
    fn test_query_return_distinct() {
        let items = vec![ReturnItem::Variable("u".to_string())];
        let query = Query::new().return_distinct(items);
        assert!(query.return_clause.is_some());
        let return_clause = query.return_clause.unwrap();
        assert_eq!(return_clause.distinct, true);
    }

    #[test]
    fn test_query_order_by_with_property() {
        let query = Query::new().order_by("u", Some("age"), OrderDirection::Ascending);
        assert_eq!(query.order_by.len(), 1);
        assert_eq!(query.order_by[0].variable, "u");
        assert_eq!(query.order_by[0].property, Some("age".to_string()));
    }

    #[test]
    fn test_query_order_by_without_property() {
        let query = Query::new().order_by("u", None::<String>, OrderDirection::Descending);
        assert_eq!(query.order_by.len(), 1);
        assert_eq!(query.order_by[0].property, None);
    }

    #[test]
    fn test_query_limit() {
        let query = Query::new().limit(10);
        assert_eq!(query.limit, Some(10));
    }

    #[test]
    fn test_query_skip() {
        let query = Query::new().skip(5);
        assert_eq!(query.skip, Some(5));
    }

    #[test]
    fn test_query_full_chain() {
        let query = Query::new()
            .match_node(node!("u", "User"))
            .match_relation(relation!(r: u => v, "FOLLOWS"))
            .match_node(node!("v", "User"))
            .where_clause(where_clause!(u.age > 18))
            .return_vars(&["u", "v"])
            .order_by("u", Some("name"), OrderDirection::Ascending)
            .limit(10)
            .skip(5);

        assert_eq!(query.matches.len(), 3);
        assert_eq!(query.where_clauses.len(), 1);
        assert!(query.return_clause.is_some());
        assert_eq!(query.order_by.len(), 1);
        assert_eq!(query.limit, Some(10));
        assert_eq!(query.skip, Some(5));
    }

    // --- Where Clause Helper Tests ---

    #[test]
    fn test_where_property_equals() {
        let w = Where::property_equals("u", "age", PropertyValue::Integer(25));
        match w {
            WhereClause::PropertyEquals { variable, property, value } => {
                assert_eq!(variable, "u");
                assert_eq!(property, "age");
                assert_eq!(value, PropertyValue::Integer(25));
            }
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_where_property_not_equals() {
        let w = Where::property_not_equals("u", "status", PropertyValue::String("inactive".to_string()));
        match w {
            WhereClause::PropertyNotEquals { variable, property, value } => {
                assert_eq!(variable, "u");
                assert_eq!(property, "status");
            }
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_where_property_gt() {
        let w = Where::property_gt("u", "score", PropertyValue::Float(90.0));
        match w {
            WhereClause::PropertyGreaterThan { variable, property, value } => {
                assert_eq!(variable, "u");
                assert_eq!(property, "score");
            }
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_where_property_lt() {
        let w = Where::property_lt("u", "age", PropertyValue::Integer(65));
        match w {
            WhereClause::PropertyLessThan { variable, property, value } => {
                assert_eq!(variable, "u");
                assert_eq!(property, "age");
            }
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_where_property_gte() {
        let w = Where::property_gte("u", "rating", PropertyValue::Float(4.5));
        match w {
            WhereClause::PropertyGreaterThanOrEqual { variable, property, value } => {
                assert_eq!(variable, "u");
                assert_eq!(property, "rating");
            }
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_where_property_lte() {
        let w = Where::property_lte("u", "attempts", PropertyValue::Integer(3));
        match w {
            WhereClause::PropertyLessThanOrEqual { variable, property, value } => {
                assert_eq!(variable, "u");
                assert_eq!(property, "attempts");
            }
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_where_property_in() {
        let values = vec![
            PropertyValue::String("active".to_string()),
            PropertyValue::String("pending".to_string()),
        ];
        let w = Where::property_in("u", "status", values);
        match w {
            WhereClause::PropertyIn { variable, property, values } => {
                assert_eq!(variable, "u");
                assert_eq!(property, "status");
                assert_eq!(values.len(), 2);
            }
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_where_property_exists() {
        let w = Where::property_exists("u", "email");
        match w {
            WhereClause::PropertyExists { variable, property } => {
                assert_eq!(variable, "u");
                assert_eq!(property, "email");
            }
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_where_and() {
        let w1 = Where::property_equals("u", "age", PropertyValue::Integer(25));
        let w2 = Where::property_equals("u", "active", PropertyValue::Boolean(true));
        let combined = Where::and(w1, w2);
        
        match combined {
            WhereClause::And(left, right) => {
                match *left {
                    WhereClause::PropertyEquals { .. } => {},
                    _ => panic!("Left should be PropertyEquals"),
                }
                match *right {
                    WhereClause::PropertyEquals { .. } => {},
                    _ => panic!("Right should be PropertyEquals"),
                }
            }
            _ => panic!("Should be And variant"),
        }
    }

    #[test]
    fn test_where_or() {
        let w1 = Where::property_equals("u", "role", PropertyValue::String("admin".to_string()));
        let w2 = Where::property_equals("u", "role", PropertyValue::String("moderator".to_string()));
        let combined = Where::or(w1, w2);
        
        match combined {
            WhereClause::Or(left, right) => {
                match *left {
                    WhereClause::PropertyEquals { .. } => {},
                    _ => panic!("Left should be PropertyEquals"),
                }
                match *right {
                    WhereClause::PropertyEquals { .. } => {},
                    _ => panic!("Right should be PropertyEquals"),
                }
            }
            _ => panic!("Should be Or variant"),
        }
    }

    #[test]
    fn test_where_not() {
        let w = Where::property_equals("u", "deleted", PropertyValue::Boolean(true));
        let negated = Where::not(w);
        
        match negated {
            WhereClause::Not(inner) => {
                match *inner {
                    WhereClause::PropertyEquals { .. } => {},
                    _ => panic!("Inner should be PropertyEquals"),
                }
            }
            _ => panic!("Should be Not variant"),
        }
    }

    // --- Additional Macro Tests ---

    #[test]
    fn test_node_macro_with_properties_no_label() {
        let n = node!("u", {
            "age" => prop!(30),
            "active" => prop!(true)
        });
        
        assert_eq!(n.variable, "u");
        assert_eq!(n.label, None);
        assert_eq!(n.properties.len(), 2);
    }

    #[test]
    fn test_relation_macro_with_properties() {
        let r = relation!(r: a => b, "KNOWS", {
            "since" => prop!(2020),
            "weight" => prop!(0.8)
        });
        
        assert_eq!(r.label, Some("KNOWS".to_string()));
        assert_eq!(r.properties.len(), 2);
        assert_eq!(r.direction, Direction::Outgoing);
    }

    #[test]
    fn test_relation_macro_incoming_with_properties() {
        let r = relation!(r: a <= b, "FOLLOWS", {
            "active" => prop!(true)
        });
        
        assert_eq!(r.direction, Direction::Incoming);
        assert_eq!(r.properties.len(), 1);
    }

    #[test]
    fn test_relation_macro_either_with_properties() {
        let r = relation!(r: a <=> b, "RELATED", {
            "strength" => prop!(5)
        });
        
        assert_eq!(r.direction, Direction::Either);
        assert_eq!(r.properties.len(), 1);
    }

    #[test]
    fn test_where_clause_macro_not_equals() {
        let w = where_clause!(u.status != "deleted");
        match w {
            WhereClause::PropertyNotEquals { variable, property, .. } => {
                assert_eq!(variable, "u");
                assert_eq!(property, "status");
            }
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_where_clause_macro_gte() {
        let w = where_clause!(u.score >= 90);
        match w {
            WhereClause::PropertyGreaterThanOrEqual { variable, property, .. } => {
                assert_eq!(variable, "u");
                assert_eq!(property, "score");
            }
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_where_clause_macro_lte() {
        let w = where_clause!(u.age <= 65);
        match w {
            WhereClause::PropertyLessThanOrEqual { variable, property, .. } => {
                assert_eq!(variable, "u");
                assert_eq!(property, "age");
            }
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_where_clause_macro_less_than() {
        let w = where_clause!(u.count < 100);
        match w {
            WhereClause::PropertyLessThan { variable, property, .. } => {
                assert_eq!(variable, "u");
                assert_eq!(property, "count");
            }
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_where_clause_macro_or() {
        let w1 = where_clause!(u.role == "admin");
        let w2 = where_clause!(u.role == "moderator");
        let combined = where_clause!((w1) || (w2));
        
        match combined {
            WhereClause::Or(_, _) => {},
            _ => panic!("Should be Or variant"),
        }
    }

    #[test]
    fn test_where_clause_macro_not() {
        let w1 = where_clause!(u.deleted == true);
        let negated = where_clause!(!(w1));
        
        match negated {
            WhereClause::Not(_) => {},
            _ => panic!("Should be Not variant"),
        }
    }

    #[test]
    fn test_prop_macro_with_different_types() {
        let s = prop!("string");
        match s {
            PropertyValue::String(_) => {},
            _ => panic!("Should be String"),
        }

        let i = prop!(42);
        match i {
            PropertyValue::Integer(_) => {},
            _ => panic!("Should be Integer"),
        }

        let f = prop!(3.14);
        match f {
            PropertyValue::Float(_) => {},
            _ => panic!("Should be Float"),
        }

        let b = prop!(false);
        match b {
            PropertyValue::Boolean(_) => {},
            _ => panic!("Should be Boolean"),
        }
    }

    // --- Domain Type Tests ---

    #[test]
    fn test_node_id_equality() {
        let id1 = NodeId("node1".to_string());
        let id2 = NodeId("node1".to_string());
        let id3 = NodeId("node2".to_string());
        
        assert_eq!(id1, id2);
        assert_ne!(id1, id3);
    }

    #[test]
    fn test_relation_id_equality() {
        let id1 = RelationId("rel1".to_string());
        let id2 = RelationId("rel1".to_string());
        let id3 = RelationId("rel2".to_string());
        
        assert_eq!(id1, id2);
        assert_ne!(id1, id3);
    }

    #[test]
    fn test_direction_equality() {
        assert_eq!(Direction::Outgoing, Direction::Outgoing);
        assert_eq!(Direction::Incoming, Direction::Incoming);
        assert_eq!(Direction::Either, Direction::Either);
        assert_ne!(Direction::Outgoing, Direction::Incoming);
    }

    // --- Return Item Tests ---

    #[test]
    fn test_return_items_all_variants() {
        let items = vec![
            ReturnItem::Variable("u".to_string()),
            ReturnItem::Property { variable: "u".to_string(), property: "name".to_string() },
            ReturnItem::Count { variable: "u".to_string() },
            ReturnItem::Avg { variable: "u".to_string(), property: "age".to_string() },
            ReturnItem::Sum { variable: "u".to_string(), property: "score".to_string() },
            ReturnItem::Min { variable: "u".to_string(), property: "date".to_string() },
            ReturnItem::Max { variable: "u".to_string(), property: "value".to_string() },
            ReturnItem::Collect { variable: "u".to_string() },
        ];
        
        assert_eq!(items.len(), 8);
    }

    // --- Complex Integration Tests ---

    #[test]
    fn test_complex_nested_where_clauses() {
        let w1 = where_clause!(u.age > 18);
        let w2 = where_clause!(u.age < 65);
        let age_range = where_clause!((w1) && (w2));
        
        let w3 = where_clause!(u.active == true);
        let final_clause = where_clause!((age_range) && (w3));
        
        match final_clause {
            WhereClause::And(left, right) => {
                match *left {
                    WhereClause::And(_, _) => {},
                    _ => panic!("Left should be And"),
                }
                match *right {
                    WhereClause::PropertyEquals { .. } => {},
                    _ => panic!("Right should be PropertyEquals"),
                }
            }
            _ => panic!("Should be And variant"),
        }
    }

    #[test]
    fn test_where_in_with_integers() {
        let w = where_clause!(u.level in [1, 2, 3, 4, 5]);
        match w {
            WhereClause::PropertyIn { values, .. } => {
                assert_eq!(values.len(), 5);
            }
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_multiple_order_by() {
        let query = Query::new()
            .order_by("u", Some("name"), OrderDirection::Ascending)
            .order_by("u", Some("age"), OrderDirection::Descending);
        
        assert_eq!(query.order_by.len(), 2);
        assert_eq!(query.order_by[0].property, Some("name".to_string()));
        assert_eq!(query.order_by[1].property, Some("age".to_string()));
    }

    #[test]
    fn test_query_with_all_match_types() {
        let query = Query::new()
            .match_node(node!("u", "User"))
            .match_relation(relation!(r: u => v, "KNOWS"))
            .match_node(node!("v", "User"));
        
        assert_eq!(query.matches.len(), 3);
        
        match &query.matches[0] {
            MatchClause::Node { .. } => {},
            _ => panic!("First should be Node"),
        }
        
        match &query.matches[1] {
            MatchClause::Relation { .. } => {},
            _ => panic!("Second should be Relation"),
        }
        
        match &query.matches[2] {
            MatchClause::Node { .. } => {},
            _ => panic!("Third should be Node"),
        }
    }

    #[test]
    fn test_empty_property_maps() {
        let node = NodeMatch::new("u");
        assert!(node.properties.is_empty());
        
        let rel = RelationMatch::new("r", "a", "b");
        assert!(rel.properties.is_empty());
    }

    #[test]
    fn test_multiple_properties_on_node() {
        let node = NodeMatch::new("u")
            .with_property("name", PropertyValue::String("Alice".to_string()))
            .with_property("age", PropertyValue::Integer(30))
            .with_property("active", PropertyValue::Boolean(true))
            .with_property("score", PropertyValue::Float(95.5));
        
        assert_eq!(node.properties.len(), 4);
    }

    #[test]
    fn test_multiple_properties_on_relation() {
        let rel = RelationMatch::new("r", "a", "b")
            .with_property("weight", PropertyValue::Float(0.8))
            .with_property("since", PropertyValue::Integer(2020))
            .with_property("active", PropertyValue::Boolean(true));
        
        assert_eq!(rel.properties.len(), 3);
    }
}