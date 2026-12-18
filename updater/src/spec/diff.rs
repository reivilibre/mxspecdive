//! Semantic diff between two loaded specs: added and removed endpoints and
//! events, schema changes at JSON Pointer granularity, and prose changes at
//! block (paragraph) granularity. An MSC's overlay is the diff between the
//! base spec and the base spec with the MSC's conversion patch applied.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::markdown::{self, Block};
use super::{EventSchema, Operation, Spec};
use crate::anchor::{self, SchemaAnchor, TextAnchor};

/// Prefix of anchor documents that are files in the matrix-spec checkout.
pub const SPEC_DOCUMENT_PREFIX: &str = "spec:";

/// How similar a replaced block must be to count as changed rather than
/// removed and replaced.
const PAIRING_THRESHOLD: f64 = 0.5;

/// One semantic change an MSC makes to the base spec. Schemas and
/// operations are JSON strings, since TOML has no null.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "change", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Change {
    /// A new endpoint, at its proposed stable path.
    EndpointAdded {
        api: String,
        operation_id: String,
        method: String,
        path: String,
        /// Its canonical site route, as for base spec endpoints.
        route: String,
        /// The OpenAPI file it is in, relative to the matrix-spec checkout.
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
        /// The event schema name, as in `spec/events.toml`.
        event: String,
        /// The schema file, relative to the matrix-spec checkout.
        file: String,
        /// The resolved event schema, as JSON.
        schema_json: String,
    },
    EventRemoved {
        event: String,
    },
    /// A value (usually a property's schema) added at `anchor`.
    SchemaAdded {
        anchor: SchemaAnchor,
        /// The added value, as JSON.
        new_json: String,
    },
    SchemaRemoved {
        anchor: SchemaAnchor,
        /// The removed value, as JSON.
        old_json: String,
    },
    /// A scalar (or array) value replaced, such as a `maxLength`.
    SchemaChanged {
        anchor: SchemaAnchor,
        old_json: String,
        new_json: String,
    },
    /// New prose: a block (paragraph, heading or code) or a run of them.
    TextInserted {
        /// `spec:<path>` of the matrix-spec document.
        document: String,
        /// ID of the heading the new text sits under in the patched document.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        heading: Option<String>,
        /// The block the new text follows in the base document, if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<TextAnchor>,
        /// The inserted markdown.
        text: String,
    },
    /// A block of the base document removed.
    TextRemoved {
        anchor: TextAnchor,
    },
    /// A block of the base document reworded.
    TextChanged {
        /// The block as it is in the base document.
        anchor: TextAnchor,
        /// Its markdown in the patched document.
        text: String,
    },
}

pub fn diff(base: &Spec, patched: &Spec) -> Vec<Change> {
    let mut changes = Vec::new();

    for (key, operation) in &patched.operations {
        if !base.operations.contains_key(key) {
            changes.push(endpoint_added(operation));
        }
    }
    for (key, operation) in &base.operations {
        if !patched.operations.contains_key(key) {
            changes.push(Change::EndpointRemoved {
                api: operation.api.clone(),
                operation_id: operation.operation_id.clone(),
                method: operation.method.clone(),
                path: operation.full_path.clone(),
            });
        }
    }
    for (name, event) in &patched.events {
        if !base.events.contains_key(name) {
            changes.push(event_added(event));
        }
    }
    for name in base.events.keys() {
        if !patched.events.contains_key(name) {
            changes.push(Change::EventRemoved {
                event: name.clone(),
            });
        }
    }

    for (key, old) in &base.operations {
        if let Some(new) = patched.operations.get(key) {
            let anchor = SchemaAnchor {
                api: Some(old.api.clone()),
                operation_id: Some(old.operation_id.clone()),
                event: None,
                pointer: String::new(),
            };
            diff_values(&old.resolved, &new.resolved, &anchor, &mut changes);
        }
    }
    for (name, old) in &base.events {
        if let Some(new) = patched.events.get(name) {
            let anchor = SchemaAnchor {
                api: None,
                operation_id: None,
                event: Some(name.clone()),
                pointer: String::new(),
            };
            diff_values(&old.resolved, &new.resolved, &anchor, &mut changes);
        }
    }

    let empty = String::new();
    let documents: std::collections::BTreeSet<&String> = base
        .documents
        .keys()
        .chain(patched.documents.keys())
        .collect();
    for path in documents {
        let old = base.documents.get(path).unwrap_or(&empty);
        let new = patched.documents.get(path).unwrap_or(&empty);
        if old != new {
            diff_document(
                &format!("{SPEC_DOCUMENT_PREFIX}{path}"),
                old,
                new,
                &mut changes,
            );
        }
    }
    changes
}

fn endpoint_added(operation: &Operation) -> Change {
    Change::EndpointAdded {
        api: operation.api.clone(),
        operation_id: operation.operation_id.clone(),
        method: operation.method.clone(),
        path: operation.full_path.clone(),
        route: super::routes::canonical_route(&operation.endpoint),
        file: operation.file.clone(),
        operation_json: to_json(&operation.resolved),
    }
}

fn event_added(event: &EventSchema) -> Change {
    Change::EventAdded {
        event: event.name.clone(),
        file: event.file.clone(),
        schema_json: to_json(&event.resolved),
    }
}

fn to_json(value: &Value) -> String {
    serde_json::to_string_pretty(value).expect("JSON values always serialise")
}

fn at(anchor: &SchemaAnchor, token: &str) -> SchemaAnchor {
    SchemaAnchor {
        pointer: format!("{}/{}", anchor.pointer, escape_pointer_token(token)),
        ..anchor.clone()
    }
}

fn diff_values(old: &Value, new: &Value, anchor: &SchemaAnchor, changes: &mut Vec<Change>) {
    if old == new {
        return;
    }
    match (old, new) {
        (Value::Object(old_object), Value::Object(new_object)) => {
            let keys: std::collections::BTreeSet<&String> =
                old_object.keys().chain(new_object.keys()).collect();
            for key in keys {
                let child = at(anchor, key);
                match (old_object.get(key), new_object.get(key)) {
                    (Some(o), Some(n)) => diff_values(o, n, &child, changes),
                    (None, Some(n)) => changes.push(Change::SchemaAdded {
                        anchor: child,
                        new_json: to_json(n),
                    }),
                    (Some(o), None) => changes.push(Change::SchemaRemoved {
                        anchor: child,
                        old_json: to_json(o),
                    }),
                    (None, None) => unreachable!(),
                }
            }
        }
        (Value::Array(old_items), Value::Array(new_items))
            if old_items
                .iter()
                .chain(new_items)
                .all(|v| parameter_key(v).is_some()) =>
        {
            // Parameters: match by (in, name) rather than position. Removed
            // ones are pointed at by their index in the base.
            for (index, new_item) in new_items.iter().enumerate() {
                let child = at(anchor, &index.to_string());
                match old_items
                    .iter()
                    .find(|o| parameter_key(o) == parameter_key(new_item))
                {
                    Some(old_item) => diff_values(old_item, new_item, &child, changes),
                    None => changes.push(Change::SchemaAdded {
                        anchor: child,
                        new_json: to_json(new_item),
                    }),
                }
            }
            for (index, old_item) in old_items.iter().enumerate() {
                if !new_items
                    .iter()
                    .any(|n| parameter_key(n) == parameter_key(old_item))
                {
                    changes.push(Change::SchemaRemoved {
                        anchor: at(anchor, &index.to_string()),
                        old_json: to_json(old_item),
                    });
                }
            }
        }
        (Value::Array(old_items), Value::Array(new_items))
            if old_items.len() == new_items.len()
                && old_items.iter().chain(new_items).all(Value::is_object) =>
        {
            for (index, (o, n)) in old_items.iter().zip(new_items).enumerate() {
                diff_values(o, n, &at(anchor, &index.to_string()), changes);
            }
        }
        _ => changes.push(Change::SchemaChanged {
            anchor: anchor.clone(),
            old_json: to_json(old),
            new_json: to_json(new),
        }),
    }
}

fn parameter_key(value: &Value) -> Option<(&str, &str)> {
    Some((value.get("in")?.as_str()?, value.get("name")?.as_str()?))
}

fn diff_document(document: &str, old: &str, new: &str, changes: &mut Vec<Change>) {
    let old_blocks = markdown::blocks(old);
    let new_blocks = markdown::blocks(new);
    let old_texts: Vec<&str> = old_blocks.iter().map(|b| b.text(old)).collect();
    let new_texts: Vec<&str> = new_blocks.iter().map(|b| b.text(new)).collect();

    let anchor_for = |block: &Block| {
        let mut anchor = anchor::quote(document, old, block.start, block.end);
        anchor.heading = block.heading.clone();
        anchor
    };
    let inserted = |old_index: usize, block: &Block| Change::TextInserted {
        document: document.to_owned(),
        heading: block.heading.clone(),
        after: old_index.checked_sub(1).map(|i| anchor_for(&old_blocks[i])),
        text: block.text(new).to_owned(),
    };

    for op in similar::capture_diff_slices(similar::Algorithm::Patience, &old_texts, &new_texts) {
        match op {
            similar::DiffOp::Equal { .. } => {}
            similar::DiffOp::Delete {
                old_index, old_len, ..
            } => {
                for block in &old_blocks[old_index..old_index + old_len] {
                    changes.push(Change::TextRemoved {
                        anchor: anchor_for(block),
                    });
                }
            }
            similar::DiffOp::Insert {
                old_index,
                new_index,
                new_len,
            } => {
                for block in &new_blocks[new_index..new_index + new_len] {
                    changes.push(inserted(old_index, block));
                }
            }
            similar::DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => {
                // Pair each old block with the most similar later new block,
                // in order; whatever is left over was inserted or removed.
                let mut next_new = new_index;
                for old_at in old_index..old_index + old_len {
                    let old_text = old_texts[old_at];
                    let best = (next_new..new_index + new_len)
                        .map(|n| (n, strsim::normalized_levenshtein(old_text, new_texts[n])))
                        .filter(|&(_, similarity)| similarity >= PAIRING_THRESHOLD)
                        .max_by(|a, b| a.1.total_cmp(&b.1));
                    match best {
                        Some((new_at, _)) => {
                            for block in &new_blocks[next_new..new_at] {
                                changes.push(inserted(old_at, block));
                            }
                            changes.push(Change::TextChanged {
                                anchor: anchor_for(&old_blocks[old_at]),
                                text: new_texts[new_at].to_owned(),
                            });
                            next_new = new_at + 1;
                        }
                        None => changes.push(Change::TextRemoved {
                            anchor: anchor_for(&old_blocks[old_at]),
                        }),
                    }
                }
                for block in &new_blocks[next_new..new_index + new_len] {
                    changes.push(inserted(old_index + old_len, block));
                }
            }
        }
    }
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
            definitions: BTreeMap::new(),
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
        let a = spec(
            vec![operation(
                "client-server",
                "getRoom",
                "/_matrix/client/v3/r",
                schema(255, false),
            )],
            &[],
        );
        let b = spec(
            vec![operation(
                "client-server",
                "getRoom",
                "/_matrix/client/v3/r",
                schema(255, false),
            )],
            &[],
        );
        assert_eq!(diff(&a, &b), []);
    }

    #[test]
    fn schema_changes_are_keyword_level() {
        let a = spec(
            vec![operation(
                "client-server",
                "getRoom",
                "/_matrix/client/v3/r",
                schema(255, false),
            )],
            &[],
        );
        let b = spec(
            vec![operation(
                "client-server",
                "getRoom",
                "/_matrix/client/v3/r",
                schema(128, true),
            )],
            &[],
        );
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
        let a = spec(
            vec![operation(
                "client-server",
                "getRoom",
                "/_matrix/client/v3/r",
                old,
            )],
            &[],
        );
        let b = spec(
            vec![operation(
                "client-server",
                "getRoom",
                "/_matrix/client/v3/r",
                new,
            )],
            &[],
        );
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
        let a = spec(
            vec![operation(
                "client-server",
                "old",
                "/_matrix/client/v3/old",
                json!({}),
            )],
            &[],
        );
        let b = spec(
            vec![operation(
                "client-server",
                "new",
                "/_matrix/client/v1/new/{id}",
                json!({}),
            )],
            &[],
        );
        let changes = diff(&a, &b);
        assert!(
            matches!(&changes[0], Change::EndpointAdded { operation_id, route, .. }
            if operation_id == "new" && route == "/api/client/v1/new/_id_")
        );
        assert!(
            matches!(&changes[1], Change::EndpointRemoved { operation_id, .. } if operation_id == "old")
        );
    }

    #[test]
    fn prose_changes_are_block_level() {
        let old = "# Rooms\n\nKeep this.\n\nChange this.\n\nRemove this.\n";
        let new = "# Rooms\n\nKeep this.\n\nInserted paragraph.\n\nChange this, a bit.\n";
        let a = spec(vec![], &[("content/rooms.md", old)]);
        let b = spec(vec![], &[("content/rooms.md", new)]);
        let changes = diff(&a, &b);
        assert_eq!(changes.len(), 3, "{changes:#?}");
        let Change::TextInserted {
            document,
            heading,
            after,
            text,
        } = &changes[0]
        else {
            panic!("{changes:?}")
        };
        assert_eq!(document, "spec:content/rooms.md");
        assert_eq!(heading.as_deref(), Some("rooms"));
        assert_eq!(after.as_ref().unwrap().exact, "Keep this.");
        assert_eq!(text, "Inserted paragraph.");
        assert!(matches!(&changes[1], Change::TextChanged { anchor, text }
            if anchor.exact == "Change this." && text == "Change this, a bit."));
        assert!(
            matches!(&changes[2], Change::TextRemoved { anchor } if anchor.exact == "Remove this.")
        );
    }

    #[test]
    fn changes_serialise_to_toml() {
        #[derive(Serialize, Deserialize)]
        struct File {
            change: Vec<Change>,
        }
        let a = spec(vec![], &[("content/rooms.md", "A.\n")]);
        let b = spec(vec![], &[("content/rooms.md", "A.\n\nB.\n")]);
        let file = File {
            change: diff(&a, &b),
        };
        let text = crate::store::to_toml(&file).unwrap();
        assert!(
            text.contains("[[change]]\nchange = \"text-inserted\""),
            "{text}"
        );
        let back: File = toml::from_str(&text).unwrap();
        assert_eq!(back.change, file.change);
    }
}
