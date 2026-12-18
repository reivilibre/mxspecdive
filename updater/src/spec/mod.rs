//! The matrix-spec checkout: OpenAPI endpoints, event schemas and the Hugo
//! markdown prose, loaded into one normalised model.

pub mod areas;
pub mod diff;
pub mod markdown;
pub mod resolve;
pub mod routes;

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde_json::Value;

use self::resolve::Resolver;
use self::routes::EndpointPath;

pub const API_DIR: &str = "data/api";
pub const EVENT_DIR: &str = "data/event-schemas/schema";
pub const CONTENT_DIR: &str = "content";
pub const DATA_DIR: &str = "data";

const METHODS: [&str; 7] = ["get", "put", "post", "delete", "patch", "head", "options"];

#[derive(Debug, Clone)]
pub struct Operation {
    /// The API directory: `client-server`, `server-server`, ...
    pub api: String,
    pub operation_id: String,
    /// Upper case: `GET`.
    pub method: String,
    /// The full path template: `/_matrix/client/v3/rooms/{roomId}/join`.
    pub full_path: String,
    /// The OpenAPI file, relative to the checkout.
    pub file: String,
    pub endpoint: EndpointPath,
    /// The operation object, with path-level parameters merged in and every
    /// `$ref` inlined.
    pub resolved: Value,
}

impl Operation {
    pub fn key(&self) -> OperationKey {
        (self.api.clone(), self.operation_id.clone())
    }
}

/// `(api, operation_id)`; operation IDs are only unique within an API.
pub type OperationKey = (String, String);

#[derive(Debug, Clone)]
pub struct EventSchema {
    /// The schema's file stem: `m.room.member`, `m.room.message$m.text`.
    pub name: String,
    pub event_type: String,
    /// The `msgtype` (or similar) variant after `$`, if any.
    pub variant: Option<String>,
    pub file: String,
    pub resolved: Value,
}

#[derive(Debug, Default)]
pub struct Spec {
    pub operations: BTreeMap<OperationKey, Operation>,
    pub events: BTreeMap<String, EventSchema>,
    /// Markdown prose, by path relative to the checkout.
    pub documents: BTreeMap<String, String>,
    /// The schemas the prose includes, by path under `data/` without the
    /// extension (`api/server-server/definitions/edu`), with every `$ref`
    /// inlined.
    pub definitions: BTreeMap<String, Value>,
}

impl Spec {
    pub fn load(root: &Path) -> Result<Spec> {
        let mut resolver = Resolver::new(root);
        let mut spec = Spec::default();
        load_operations(root, &mut resolver, &mut spec)?;
        load_events(root, &mut resolver, &mut spec)?;
        load_documents(root, Path::new(CONTENT_DIR), &mut spec)?;
        load_definitions(root, &mut resolver, &mut spec)?;
        Ok(spec)
    }
}

fn load_operations(root: &Path, resolver: &mut Resolver, spec: &mut Spec) -> Result<()> {
    for api in sorted_entries(&root.join(API_DIR))? {
        if !root.join(API_DIR).join(&api).is_dir() {
            continue;
        }
        for name in sorted_entries(&root.join(API_DIR).join(&api))? {
            if !name.ends_with(".yaml") {
                continue;
            }
            let rel = format!("{API_DIR}/{api}/{name}");
            let document = resolver.load(Path::new(&rel))?.clone();
            let Some(Value::Object(paths)) = document.get("paths") else {
                continue;
            };
            let base_path = document
                .pointer("/servers/0/variables/basePath/default")
                .and_then(Value::as_str)
                .unwrap_or("");
            for (path, item) in paths {
                let path_parameters = item.get("parameters").cloned();
                for method in METHODS {
                    let Some(operation) = item.get(method) else {
                        continue;
                    };
                    let mut operation = operation.clone();
                    merge_path_parameters(&mut operation, path_parameters.as_ref());
                    let resolved = resolver
                        .resolve(Path::new(&rel), &operation)
                        .with_context(|| format!("resolving {method} {path} in {rel}"))?;
                    let full_path = format!("{base_path}{path}");
                    let operation_id = resolved
                        .get("operationId")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("{method}:{full_path}"));
                    let operation = Operation {
                        api: api.clone(),
                        operation_id,
                        method: method.to_uppercase(),
                        endpoint: routes::classify(&full_path),
                        full_path,
                        file: rel.clone(),
                        resolved,
                    };
                    spec.operations.insert(operation.key(), operation);
                }
            }
        }
    }
    Ok(())
}

/// Puts path-level parameters into the operation, unless it overrides them.
fn merge_path_parameters(operation: &mut Value, path_parameters: Option<&Value>) {
    let Some(Value::Array(shared)) = path_parameters else {
        return;
    };
    let Value::Object(object) = operation else {
        return;
    };
    let own = object
        .entry("parameters")
        .or_insert_with(|| Value::Array(Vec::new()));
    if let Value::Array(own) = own {
        let mut merged: Vec<Value> = shared
            .iter()
            .filter(|p| !own.iter().any(|o| same_parameter(o, p)))
            .cloned()
            .collect();
        merged.append(own);
        *own = merged;
    }
}

fn same_parameter(a: &Value, b: &Value) -> bool {
    a.get("name").is_some() && a.get("name") == b.get("name") && a.get("in") == b.get("in")
}

fn load_events(root: &Path, resolver: &mut Resolver, spec: &mut Spec) -> Result<()> {
    for name in sorted_entries(&root.join(EVENT_DIR))? {
        let Some(stem) = name.strip_suffix(".yaml") else {
            continue;
        };
        let rel = format!("{EVENT_DIR}/{name}");
        let raw = resolver.load(Path::new(&rel))?.clone();
        let resolved = resolver
            .resolve(Path::new(&rel), &raw)
            .with_context(|| format!("resolving {rel}"))?;
        let (event_type, variant) = match stem.split_once('$') {
            Some((event_type, variant)) => (event_type.to_owned(), Some(variant.to_owned())),
            None => (stem.to_owned(), None),
        };
        spec.events.insert(
            stem.to_owned(),
            EventSchema {
                name: stem.to_owned(),
                event_type,
                variant,
                file: rel,
                resolved,
            },
        );
    }
    Ok(())
}

fn load_definitions(root: &Path, resolver: &mut Resolver, spec: &mut Spec) -> Result<()> {
    let paths: std::collections::BTreeSet<String> = spec
        .documents
        .values()
        .flat_map(|text| areas::included_definitions(text))
        .collect();
    for path in paths {
        let rel = format!("{DATA_DIR}/{path}.yaml");
        // Hugo would fail on a missing one; the site just doesn't show it.
        if !root.join(&rel).is_file() {
            continue;
        }
        let raw = resolver.load(Path::new(&rel))?.clone();
        let resolved = resolver
            .resolve(Path::new(&rel), &raw)
            .with_context(|| format!("resolving {rel}"))?;
        spec.definitions.insert(path, resolved);
    }
    Ok(())
}

fn load_documents(root: &Path, rel: &Path, spec: &mut Spec) -> Result<()> {
    for name in sorted_entries(&root.join(rel))? {
        let child = rel.join(&name);
        let path = root.join(&child);
        if path.is_dir() {
            // Changelogs are generated history, not spec text.
            if name != "changelog" {
                load_documents(root, &child, spec)?;
            }
        } else if name.ends_with(".md") {
            let text = std::fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            spec.documents
                .insert(child.to_string_lossy().into_owned(), text);
        }
    }
    Ok(())
}

fn sorted_entries(dir: &Path) -> Result<Vec<String>> {
    let mut names = Vec::new();
    match std::fs::read_dir(dir) {
        Ok(entries) => {
            for entry in entries {
                names.push(entry?.file_name().to_string_lossy().into_owned());
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("listing {}", dir.display())),
    }
    names.sort();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Loads a real matrix-spec checkout when `MSD_TEST_SPEC` points at one.
    #[test]
    fn loads_real_spec() {
        let Ok(root) = std::env::var("MSD_TEST_SPEC") else {
            return;
        };
        let spec = Spec::load(Path::new(&root)).unwrap();
        let join = &spec.operations[&("client-server".into(), "joinRoomById".into())];
        assert_eq!(join.full_path, "/_matrix/client/v3/rooms/{roomId}/join");
        assert!(spec.events.contains_key("m.room.member"));
        assert!(
            spec.documents
                .contains_key("content/client-server-api/_index.md")
        );
        assert!(spec.operations.len() > 200, "{}", spec.operations.len());
        assert!(
            spec.definitions
                .contains_key("api/server-server/definitions/edu_with_example")
        );
    }
}
