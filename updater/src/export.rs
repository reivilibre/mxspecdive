//! Exports the base spec into the data repo as structured data for the site.

use std::collections::BTreeSet;

use anyhow::Result;
use serde_json::Value;

use crate::model::{
    AreaEntry, AreaIndex, EndpointEntry, EndpointIndex, EventEntry, EventIndex, SpecMeta,
};
use crate::spec::{Operation, Spec, routes};
use crate::store::Store;

pub const SPEC_DIR: &str = "spec";

/// Writes the spec under `spec/` and commits. Returns whether it changed.
pub fn export_spec(store: &mut Store, spec: &Spec, commit: &str) -> Result<bool> {
    store.write_toml(
        &format!("{SPEC_DIR}/meta.toml"),
        &SpecMeta {
            commit: commit.to_owned(),
        },
    )?;

    let endpoints = EndpointIndex {
        endpoint: spec.operations.values().map(endpoint_entry).collect(),
    };
    store.write_toml(&format!("{SPEC_DIR}/endpoints.toml"), &endpoints)?;
    let mut wanted = BTreeSet::new();
    for operation in spec.operations.values() {
        let rel = format!(
            "{SPEC_DIR}/operations/{}/{}.json",
            operation.api, operation.operation_id
        );
        store.write_json(&rel, &operation.resolved)?;
        wanted.insert(rel);
    }

    let events = EventIndex {
        event: spec
            .events
            .values()
            .map(|e| EventEntry {
                name: e.name.clone(),
                event_type: e.event_type.clone(),
                variant: e.variant.clone(),
                file: e.file.clone(),
            })
            .collect(),
    };
    store.write_toml(&format!("{SPEC_DIR}/events.toml"), &events)?;
    for event in spec.events.values() {
        let rel = format!("{SPEC_DIR}/events/{}.json", event.name);
        store.write_json(&rel, &event.resolved)?;
        wanted.insert(rel);
    }

    for (path, definition) in &spec.definitions {
        let rel = format!("{SPEC_DIR}/definitions/{path}.json");
        store.write_json(&rel, definition)?;
        wanted.insert(rel);
    }

    let areas = AreaIndex {
        area: crate::spec::areas::areas(spec)
            .into_iter()
            .map(|a| AreaEntry {
                dir: a.dir(),
                endpoints: a
                    .operations
                    .iter()
                    .map(|(api, id)| format!("{api}/{id}"))
                    .collect(),
                id: a.id,
                document: a.document,
                heading: a.heading,
                title: a.title,
                start: a.start,
                end: a.end,
                events: a.events,
            })
            .collect(),
    };
    store.write_toml(&format!("{SPEC_DIR}/areas.toml"), &areas)?;

    remove_unwanted(store, &format!("{SPEC_DIR}/operations"), &wanted)?;
    remove_unwanted(store, &format!("{SPEC_DIR}/events"), &wanted)?;
    remove_unwanted(store, &format!("{SPEC_DIR}/definitions"), &wanted)?;

    let short = &commit[..commit.len().min(12)];
    store.commit(&[SPEC_DIR], &format!("spec: export matrix-spec at {short}"))
}

pub fn endpoint_entry(operation: &Operation) -> EndpointEntry {
    let resolved = &operation.resolved;
    EndpointEntry {
        api: operation.api.clone(),
        operation_id: operation.operation_id.clone(),
        method: operation.method.clone(),
        path: operation.full_path.clone(),
        section: operation.endpoint.section.clone(),
        version: operation.endpoint.version.clone(),
        route: routes::canonical_route(&operation.endpoint),
        short_name: routes::short_name(&operation.endpoint),
        file: operation.file.clone(),
        summary: resolved
            .get("summary")
            .and_then(Value::as_str)
            .map(str::to_owned),
        deprecated: resolved
            .get("deprecated")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        added_in: resolved
            .get("x-addedInMatrixVersion")
            .and_then(Value::as_str)
            .map(str::to_owned),
        changed_in: resolved
            .get("x-changedInMatrixVersion")
            .and_then(Value::as_object)
            .map(|versions| versions.keys().cloned().collect()),
    }
}

/// Removes files under `dir` (recursively) that aren't in `wanted`.
fn remove_unwanted(store: &Store, dir: &str, wanted: &BTreeSet<String>) -> Result<()> {
    for name in store.list_dir(dir)? {
        let rel = format!("{dir}/{name}");
        if store.path(&rel).is_dir() {
            remove_unwanted(store, &rel, wanted)?;
        } else if !wanted.contains(&rel) {
            store.remove(&rel)?;
        }
    }
    Ok(())
}
