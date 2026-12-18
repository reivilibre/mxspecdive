//! Ambiguity review of the base spec, one area at a time: its prose and the
//! schemas of the endpoints and events it places. Findings are anchored to
//! the prose (text anchors) or to a schema (operation or event plus JSON
//! Pointer, which never need relocating).
//!
//! A few hundred areas make a long backlog, worked through a few per run
//! (`budget.max_spec_reviews`), hottest first: areas whose endpoints and
//! events open tickets mention.

use std::path::Path;

use anyhow::Result;

use super::ambiguity::{AgentAmbiguities, find_quote_within, previous_review, validate};
use super::{Context, Job, Profile, Subject, base_inputs, read_agent_toml, staleness};
use crate::anchor::{Anchor, SchemaAnchor};
use crate::hashing::hash_str;
use crate::model::Ambiguities;
use crate::playpen::Mount;
use crate::spec::Spec;
use crate::spec::areas::{Area, areas};
use crate::spec::diff::SPEC_DOCUMENT_PREFIX;
use crate::tickets::Heat;

/// After FCP and open MSCs, alongside the MSC long tail.
const TIER: u8 = 2;

pub fn path(area: &Area) -> String {
    format!("{}/ambiguities.toml", area.dir())
}

/// The inputs an area's text and schemas contribute.
pub fn area_inputs(spec: &Spec, area: &Area) -> [(String, String); 2] {
    let text = area.text(&spec.documents[&area.document]);
    let mut schemas = String::new();
    for key in &area.operations {
        schemas.push_str(&spec.operations[key].resolved.to_string());
    }
    for name in &area.events {
        schemas.push_str(&spec.events[name].resolved.to_string());
    }
    [
        ("area_text".to_owned(), hash_str(text)),
        ("schemas".to_owned(), hash_str(&schemas)),
    ]
}

pub fn plan(ctx: &Context) -> Result<Vec<Job>> {
    let heat = Heat::load(ctx.store)?;
    let mut jobs = Vec::new();
    for area in areas(ctx.spec) {
        let mut inputs = base_inputs(Profile::SpecAmbiguityReview, &ctx.model);
        inputs.extend(area_inputs(ctx.spec, &area));
        let previous: Option<Ambiguities> = ctx.store.read_toml(&path(&area))?;
        if let Some(new) = staleness(previous.as_ref().map(|a| &a.provenance), &inputs, &[], 0) {
            jobs.push(Job {
                profile: Profile::SpecAmbiguityReview,
                tier: TIER,
                new,
                heat: heat.of_area(ctx.spec, &area),
                updated_at: String::new(),
                subject: Subject::Area(area),
                inputs,
            });
        }
    }
    Ok(jobs)
}

/// Puts the area's text and schemas in the workspace, returning a list of
/// the schemas for the prompt.
pub fn prepare_area(spec: &Spec, area: &Area, workspace: &Path) -> Result<String> {
    let text = area.text(&spec.documents[&area.document]);
    std::fs::write(workspace.join("area.md"), text)?;
    let mut listing = String::new();
    for key in &area.operations {
        let operation = &spec.operations[key];
        let dir = workspace.join("schemas/operations").join(&operation.api);
        std::fs::create_dir_all(&dir)?;
        std::fs::write(
            dir.join(format!("{}.json", operation.operation_id)),
            serde_json::to_string_pretty(&operation.resolved)?,
        )?;
        listing.push_str(&format!(
            "\n- `schemas/operations/{}/{}.json`: `{} {}` (api `{}`, operation_id `{}`)",
            operation.api,
            operation.operation_id,
            operation.method,
            operation.full_path,
            operation.api,
            operation.operation_id
        ));
    }
    for name in &area.events {
        let dir = workspace.join("schemas/events");
        std::fs::create_dir_all(&dir)?;
        std::fs::write(
            dir.join(format!("{name}.json")),
            serde_json::to_string_pretty(&spec.events[name].resolved)?,
        )?;
        listing.push_str(&format!(
            "\n- `schemas/events/{name}.json`: event schema (event `{name}`)"
        ));
    }
    if listing.is_empty() {
        listing.push_str("\n(none: this area is prose only)");
    }
    Ok(listing)
}

/// Turns what the agent names (a quote, or a schema place) into an anchor
/// within `area`.
pub fn area_anchor(
    spec: &Spec,
    area: &Area,
    quote: &str,
    api: Option<&str>,
    operation_id: Option<&str>,
    event: Option<&str>,
    pointer: Option<&str>,
) -> Result<Option<Anchor>, String> {
    let document_text = &spec.documents[&area.document];
    if api.is_none() && operation_id.is_none() && event.is_none() && pointer.is_none() {
        return Ok(find_quote_within(
            &format!("{SPEC_DOCUMENT_PREFIX}{}", area.document),
            document_text,
            area.start..area.end,
            quote,
        )?
        .map(Anchor::Text));
    }
    if !quote.trim().is_empty() {
        return Err("give either a quote or a schema place, not both".to_owned());
    }
    let pointer = pointer.ok_or("a schema place needs a pointer (\"\" for the whole schema)")?;
    let resolved = match (api, operation_id, event) {
        (Some(api), Some(operation_id), None) => {
            let key = (api.to_owned(), operation_id.to_owned());
            if !area.operations.contains(&key) {
                return Err(format!(
                    "{api}/{operation_id} isn't one of this area's endpoints"
                ));
            }
            &spec.operations[&key].resolved
        }
        (None, None, Some(event)) => {
            if !area.events.iter().any(|e| e == event) {
                return Err(format!("{event} isn't one of this area's events"));
            }
            &spec.events[event].resolved
        }
        _ => return Err("name either api and operation_id, or event".to_owned()),
    };
    if resolved.pointer(pointer).is_none() {
        return Err(format!("pointer {pointer:?} doesn't exist in that schema"));
    }
    Ok(Some(Anchor::Schema(SchemaAnchor {
        api: api.map(str::to_owned),
        operation_id: operation_id.map(str::to_owned),
        event: event.map(str::to_owned),
        pointer: pointer.to_owned(),
    })))
}

pub fn run(ctx: &mut Context, job: &Job) -> Result<()> {
    let Subject::Area(area) = &job.subject else {
        unreachable!("spec reviews are about areas")
    };
    let workspace = ctx.workspace(job)?;
    let schemas = prepare_area(ctx.spec, area, &workspace)?;
    let previous_text = previous_review(ctx, &path(area), &workspace, "area")?;
    let prompt = ctx.prompt(
        Profile::SpecAmbiguityReview,
        &[
            ("title", &area.title),
            ("document", &area.document),
            ("schemas", &schemas),
            ("previous", previous_text),
        ],
    );
    let mounts = [Mount {
        source: ctx.store.path(&ctx.config.spec.path),
        target: "/spec".into(),
        read_only: true,
    }];

    let out = workspace.join("out/ambiguities.toml");
    let spec = ctx.spec;
    let ambiguity = ctx.run_agent(job, &workspace, &mounts, &prompt, || {
        let agent: AgentAmbiguities = read_agent_toml(&out)?;
        validate(&agent, |item| {
            area_anchor(
                spec,
                area,
                &item.quote,
                item.api.as_deref(),
                item.operation_id.as_deref(),
                item.event.as_deref(),
                item.pointer.as_deref(),
            )
        })
    })?;

    let file = Ambiguities {
        provenance: job.provenance(&ctx.model),
        ambiguity,
    };
    ctx.store.write_toml(&path(area), &file)?;
    ctx.store.commit(
        &[&path(area)],
        &format!("spec-review/{}: refresh ambiguity review", area.id),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;

    use super::*;
    use crate::spec::{Operation, routes};

    #[test]
    fn anchors_quotes_and_schema_places() {
        let text = "## Rooms\n\nNames are strings.\n\n{{% http-api spec=\"client-server\" api=\"rooms\" %}}\n";
        let path = "/_matrix/client/v3/createRoom";
        let operation = Operation {
            api: "client-server".into(),
            operation_id: "createRoom".into(),
            method: "POST".into(),
            full_path: path.into(),
            file: "data/api/client-server/rooms.yaml".into(),
            endpoint: routes::classify(path),
            resolved: json!({"requestBody": {"properties": {"name": {"type": "string"}}}}),
        };
        let spec = Spec {
            definitions: BTreeMap::new(),
            operations: BTreeMap::from([(operation.key(), operation)]),
            events: BTreeMap::new(),
            documents: BTreeMap::from([("content/rooms.md".to_owned(), text.to_owned())]),
        };
        let area = &areas(&spec)[0];
        let quoted = area_anchor(&spec, area, "Names are strings.", None, None, None, None)
            .unwrap()
            .unwrap();
        assert!(matches!(quoted, Anchor::Text(a) if a.document == "spec:content/rooms.md"));

        let pointer = "/requestBody/properties/name";
        let schema = area_anchor(
            &spec,
            area,
            "",
            Some("client-server"),
            Some("createRoom"),
            None,
            Some(pointer),
        )
        .unwrap()
        .unwrap();
        assert!(matches!(schema, Anchor::Schema(a) if a.pointer == pointer));

        assert!(
            area_anchor(
                &spec,
                area,
                "",
                Some("client-server"),
                Some("createRoom"),
                None,
                Some("/nope")
            )
            .is_err()
        );
        assert!(
            area_anchor(
                &spec,
                area,
                "",
                Some("client-server"),
                Some("other"),
                None,
                Some("")
            )
            .is_err()
        );
        assert!(
            area_anchor(
                &spec,
                area,
                "x",
                Some("client-server"),
                Some("createRoom"),
                None,
                Some("")
            )
            .is_err()
        );
    }
}
