//! Semantic diff between two loaded specs: added and removed endpoints and
//! events, schema changes at JSON Pointer granularity, and prose changes at
//! block (paragraph) granularity. An MSC's overlay is the diff between the
//! base spec and the base spec with the MSC's conversion patch applied.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::markdown::{self, Block};
use super::{EventSchema, Operation, Spec};
use crate::anchor::{self, SchemaAnchor, TextAnchor};

/// Prefix of anchor documents that are files in the matrix-spec checkout.
pub const SPEC_DOCUMENT_PREFIX: &str = "spec:";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Change {
    EndpointAdded {
        api: String,
        operation_id: String,
        method: String,
        path: String,
        route: String,
        file: String,
        /// The resolved operation, as JSON (TOML has no null).
        operation_json: String,
    },
    EndpointRemoved {
        api: String,
        operation_id: String,
        method: String,
        path: String,
    },
    EventAdded {
        event: String,
        file: String,
        schema_json: String,
    },
    EventRemoved {
        event: String,
    },
    SchemaAdded {
        anchor: SchemaAnchor,
        new_json: String,
    },
    SchemaRemoved {
        anchor: SchemaAnchor,
        old_json: String,
    },
    SchemaChanged {
        anchor: SchemaAnchor,
        old_json: String,
        new_json: String,
    },
    TextInserted {
        document: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        heading: Option<String>,
        /// The block the new text follows in the base document, if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<TextAnchor>,
        text: String,
    },
    TextRemoved {
        anchor: TextAnchor,
    },
    TextChanged {
        anchor: TextAnchor,
        text: String,
    },
}

pub fn diff(base: &Spec, patched: &Spec) -> Vec<Change> {
    todo!()
}

/// Escapes one JSON Pointer reference token.
pub fn escape_pointer_token(token: &str) -> String {
    token.replace('~', "~0").replace('/', "~1")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;

    use super::*;
    use crate::spec::routes;

    fn operation(api: &str, id: &str, path: &str, resolved: Value) -> Operation {
        Operation {
            api: api.into(),
            operation_id: id.into(),
            method: "GET".into(),
            full_path: path.into(),
            file: format!("data/api/{api}/x.yaml"),
            endpoint: routes::classify(path),
            resolved,
        }
    }

    fn spec(operations: Vec<Operation>, documents: &[(&str, &str)]) -> Spec {
        Spec {
            operations: operations.into_iter().map(|o| (o.key(), o)).collect(),
            events: BTreeMap::new(),
            documents: documents
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    fn schema(max_length: u32, extra: bool) -> Value {
        let mut properties = json!({"name": {"type": "string", "maxLength": max_length}});
        if extra {
            properties["topic"] = json!({"type": "string"});
        }
        json!({
            "operationId": "getRoom",
            "parameters": [
                {"in": "path", "name": "roomId", "schema": {"type": "string"}},
                {"in": "query", "name": "limit", "schema": {"type": "integer"}}
            ],
            "responses": {"200": {"content": {"application/json": {"schema": {
                "type": "object", "properties": properties, "required": ["name"]
            }}}}}
        })
    }

    const BODY: &str = "/responses/200/content/application~1json/schema";

    #[test]
    fn identical_specs_have_no_changes() {
        let a = spec(vec![operation("client-server", "getRoom", "/_matrix/client/v3/r", schema(255, false))], &[]);
        let b = spec(vec![operation("client-server", "getRoom", "/_matrix/client/v3/r", schema(255, false))], &[]);
        assert_eq!(diff(&a, &b), []);
    }

    #[test]
    fn schema_changes_are_keyword_level() {
        let a = spec(vec![operation("client-server", "getRoom", "/_matrix/client/v3/r", schema(255, false))], &[]);
        let b = spec(vec![operation("client-server", "getRoom", "/_matrix/client/v3/r", schema(128, true))], &[]);
        let changes = diff(&a, &b);
        let anchor = |pointer: String| SchemaAnchor {
            api: Some("client-server".into()),
            operation_id: Some("getRoom".into()),
            event: None,
            pointer,
        };
        assert_eq!(
            changes,
            [
                Change::SchemaChanged {
                    anchor: anchor(format!("{BODY}/properties/name/maxLength")),
                    old_json: "255".into(),
                    new_json: "128".into(),
                },
                Change::SchemaAdded {
                    anchor: anchor(format!("{BODY}/properties/topic")),
                    new_json: "{\n  \"type\": \"string\"\n}".into(),
                },
            ]
        );
    }

    #[test]
    fn parameters_are_matched_by_name() {
        let mut old = schema(255, false);
        let mut new = schema(255, false);
        // Reordered, and one changed: only the change is reported.
        new["parameters"].as_array_mut().unwrap().reverse();
        new["parameters"][0]["schema"]["maximum"] = json!(100);
        old["parameters"][1]["description"] = json!("Limit.");
        new["parameters"][0]["description"] = json!("Limit.");
        let a = spec(vec![operation("client-server", "getRoom", "/_matrix/client/v3/r", old)], &[]);
        let b = spec(vec![operation("client-server", "getRoom", "/_matrix/client/v3/r", new)], &[]);
        let changes = diff(&a, &b);
        assert_eq!(changes.len(), 1, "{changes:#?}");
        let Change::SchemaAdded { anchor, new_json } = &changes[0] else {
            panic!("{changes:?}")
        };
        assert_eq!(anchor.pointer, "/parameters/0/schema/maximum");
        assert_eq!(new_json, "100");
    }

    #[test]
    fn endpoints_added_and_removed() {
        let a = spec(vec![operation("client-server", "old", "/_matrix/client/v3/old", json!({}))], &[]);
        let b = spec(vec![operation("client-server", "new", "/_matrix/client/v1/new/{id}", json!({}))], &[]);
        let changes = diff(&a, &b);
        assert!(matches!(&changes[0], Change::EndpointAdded { operation_id, route, .. }
            if operation_id == "new" && route == "/api/client/v1/new/_id_"));
        assert!(matches!(&changes[1], Change::EndpointRemoved { operation_id, .. } if operation_id == "old"));
    }

    #[test]
    fn prose_changes_are_block_level() {
        let old = "# Rooms\n\nKeep this.\n\nChange this.\n\nRemove this.\n";
        let new = "# Rooms\n\nKeep this.\n\nInserted paragraph.\n\nChange this, a bit.\n";
        let a = spec(vec![], &[("content/rooms.md", old)]);
        let b = spec(vec![], &[("content/rooms.md", new)]);
        let changes = diff(&a, &b);
        assert_eq!(changes.len(), 3, "{changes:#?}");
        let Change::TextInserted { document, heading, after, text } = &changes[0] else {
            panic!("{changes:?}")
        };
        assert_eq!(document, "spec:content/rooms.md");
        assert_eq!(heading.as_deref(), Some("rooms"));
        assert_eq!(after.as_ref().unwrap().exact, "Keep this.");
        assert_eq!(text, "Inserted paragraph.");
        assert!(matches!(&changes[1], Change::TextChanged { anchor, text }
            if anchor.exact == "Change this." && text == "Change this, a bit."));
        assert!(matches!(&changes[2], Change::TextRemoved { anchor } if anchor.exact == "Remove this."));
    }

    #[test]
    fn changes_serialise_to_toml() {
        #[derive(Serialize, Deserialize)]
        struct File {
            change: Vec<Change>,
        }
        let a = spec(vec![], &[("content/rooms.md", "A.\n")]);
        let b = spec(vec![], &[("content/rooms.md", "A.\n\nB.\n")]);
        let file = File { change: diff(&a, &b) };
        let text = crate::store::to_toml(&file).unwrap();
        assert!(text.contains("[[change]]\nchange = \"text-inserted\""), "{text}");
        let back: File = toml::from_str(&text).unwrap();
        assert_eq!(back.change, file.change);
    }
}
