//! MSC spec conversion: the agent edits a matrix-spec checkout so that it
//! reads as if the MSC were accepted; the diff becomes the MSC's
//! `conversion.patch`. The result must load and pass matrix-spec's own
//! checks, or it goes back to the agent.
//!
//! An MSC can build on others. The agent can then stop and list the MSCs it
//! needs: the conversion is recorded as blocked, and redone once theirs are
//! up to date, on a checkout with their patches already applied.

use std::collections::BTreeSet;

use anyhow::{Context as _, Result};
use serde::Deserialize;
use serde_json::Value;

use super::ambiguity::find_quote;
use super::{Context, Job, Profile, Subject, base_inputs, msc_tier, read_agent_toml, staleness};
use crate::anchor::{Anchor, SchemaAnchor};
use crate::git::{git, git_with_input};
use crate::hashing::hash_str;
use crate::model::{
    Conversion, EndpointAlias, EventKind, EventKindEntry, MscBlock, MscMeta, UnstableName,
};
use crate::msc;
use crate::overlay::{self, conversion_path, overlay_path, patch_path};
use crate::spec::Spec;
use crate::spec::diff::{Change, SPEC_DOCUMENT_PREFIX};
use crate::spec::routes::unstable_alias;
use crate::stack::{self, Stack};

/// Where a conversion may make changes: the schemas, which the site shows
/// as they would be. What the MSC changes in prose goes in its blocks.
const ALLOWED_PREFIXES: [&str; 1] = ["data/"];

/// matrix-spec's own checks, run in the playpen without network.
const CHECKS: [&[&str]; 3] = [
    &["python3", "scripts/check-openapi-sources.py"],
    &["python3", "scripts/check-event-schema-examples.py"],
    &["python3", "scripts/check-json-schemas.py"],
];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentConversion {
    #[serde(default)]
    notes: Vec<String>,
    #[serde(default)]
    alias: Vec<EndpointAlias>,
    #[serde(default)]
    requires: Vec<u32>,
    #[serde(default)]
    event_kind: Vec<EventKindEntry>,
    #[serde(default)]
    unstable: Vec<AgentUnstable>,
    #[serde(default)]
    block: Vec<AgentBlock>,
}

/// What the MSC changes at a place: a quote from a spec document, or a
/// place in a schema.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentBlock {
    document: Option<String>,
    #[serde(default)]
    quote: String,
    api: Option<String>,
    operation_id: Option<String>,
    event: Option<String>,
    pointer: Option<String>,
    text: String,
}

/// The unstable name of an event type or field the MSC adds.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentUnstable {
    api: Option<String>,
    operation_id: Option<String>,
    event: Option<String>,
    #[serde(default)]
    pointer: String,
    unstable: String,
}

/// What the agent gave beyond the patch, checked.
#[derive(Default)]
struct Checked {
    blocks: Vec<MscBlock>,
    unstable: Vec<UnstableName>,
    event_kinds: Vec<EventKindEntry>,
}

/// What a conversion came to.
enum Outcome {
    Converted(String, AgentConversion, Checked),
    /// Needs these MSCs' changes first.
    Blocked(Vec<u32>, AgentConversion),
}

pub fn plan(ctx: &Context) -> Result<Vec<Job>> {
    let mut jobs = Vec::new();
    let requires = stack::load(ctx.store)?;
    let current = stack::current(ctx.store, &requires, &ctx.spec_commit)?;
    for meta in msc::included(ctx.store)? {
        let Some(text_hash) = meta.text_hash.clone() else {
            continue;
        };
        // Waits until the conversions it builds on are up to date.
        let Ok(Some(stack)) = stack::of(&current, &requires, meta.number) else {
            continue;
        };
        let mut inputs = base_inputs(Profile::SpecConversion, &ctx.model);
        inputs.insert("msc_text".into(), text_hash);
        inputs.insert("base".into(), ctx.spec_commit.clone());
        if let Some(hash) = stack::hash(&stack) {
            inputs.insert(stack::INPUT.into(), hash);
        }
        let previous: Option<Conversion> = ctx.store.read_toml(&conversion_path(meta.number))?;
        // Blocked ones are only planned once what they need is available
        // (or no longer can be).
        let stale = match &previous {
            Some(previous) if previous.blocked => Some(false),
            _ => staleness(previous.as_ref().map(|c| &c.provenance), &inputs, &[], 0),
        };
        if let Some(new) = stale {
            jobs.push(Job {
                profile: Profile::SpecConversion,
                tier: msc_tier(ctx.config, &meta),
                new,
                heat: 0,
                updated_at: meta.updated_at.clone(),
                subject: Subject::Msc(meta),
                inputs,
            });
        }
    }
    Ok(jobs)
}

pub fn run(ctx: &mut Context, job: &Job) -> Result<()> {
    let Subject::Msc(meta) = &job.subject else {
        unreachable!("conversion jobs are about MSCs")
    };
    let number = meta.number;
    let requires = stack::load(ctx.store)?;
    let current = stack::current(ctx.store, &requires, &ctx.spec_commit)?;
    let stack_numbers = stack::of(&current, &requires, number)?
        .with_context(|| format!("msc/{number} is waiting for the conversions it builds on"))?;
    let stack = Stack::read(ctx.store, &stack_numbers)?;
    let workspace = ctx.workspace(job)?;
    std::fs::write(workspace.join("msc.md"), super::msc_text(ctx.store, meta)?)?;

    // A plain checkout of the base with its own fresh history, so the agent
    // sees nothing of the data repo.
    let spec_dir = workspace.join("spec");
    std::fs::create_dir_all(&spec_dir)?;
    let source = ctx.store.path(&ctx.config.spec.path);
    let archive = std::process::Command::new("sh")
        .arg("-c")
        .arg(r#"git -C "$1" archive "$2" | tar -x -C "$3""#)
        .arg("sh")
        .arg(&source)
        .arg(&ctx.spec_commit)
        .arg(&spec_dir)
        .status()?;
    anyhow::ensure!(
        archive.success(),
        "exporting matrix-spec at {}",
        ctx.spec_commit
    );
    git(&spec_dir, &["init", "-q"])?;
    for patch in &stack.patches {
        git_with_input(
            &spec_dir,
            &["apply", "--whitespace=nowarn", "-"],
            patch.as_bytes(),
        )
        .context("applying the conversions it builds on")?;
    }
    git(&spec_dir, &["add", "-A"])?;
    git(
        &spec_dir,
        &[
            "-c",
            "user.name=msd",
            "-c",
            "user.email=msd@localhost",
            "commit",
            "-q",
            "-m",
            "base",
        ],
    )?;

    let previous = match ctx.store.read_text(&patch_path(number))? {
        Some(patch) if !patch.trim().is_empty() => {
            std::fs::write(workspace.join("previous.patch"), patch)?;
            "\n`/work/previous.patch` is an earlier conversion of this MSC against an older \
             commit, which no longer applies (or the MSC has changed since). Reuse what still \
             holds."
        }
        _ => "",
    };
    let applied: Vec<u32> = stack_numbers.iter().map(|(n, _)| *n).collect();
    let builds_on = if applied.is_empty() {
        String::new()
    } else {
        format!(
            "\nThis MSC builds on {}: their changes are already in `/work/spec` (and in its \
             base commit), so make only this MSC's own changes.",
            mscs(&applied)
        )
    };
    let prompt = ctx.prompt(
        Profile::SpecConversion,
        &[
            ("number", &number.to_string()),
            ("title", &meta.title),
            ("previous", previous),
            ("builds_on", &builds_on),
        ],
    );

    // What the MSC adds is what isn't in the spec with its stack applied.
    let stacked = if stack.patches.is_empty() {
        None
    } else {
        Some(Spec::load(&spec_dir).context("loading the spec with the MSCs it builds on")?)
    };
    let stacked = stacked.as_ref().unwrap_or(ctx.spec);
    let out = workspace.join("out/conversion.toml");
    let outcome = ctx.run_agent(job, &workspace, &[], &prompt, || {
        let mut problems = Vec::new();
        let agent: Option<AgentConversion> = match read_agent_toml(&out) {
            Ok(agent) => Some(agent),
            Err(e) => {
                problems.extend(e);
                None
            }
        };
        let needed: Vec<u32> = agent
            .iter()
            .flat_map(|a| &a.requires)
            .copied()
            .filter(|r| !applied.contains(r))
            .collect();
        if !needed.is_empty() {
            problems.extend(requirement_problems(ctx, &requires, number, &needed)?);
            return match (problems.is_empty(), agent) {
                (true, Some(agent)) => Ok(Outcome::Blocked(needed, agent)),
                _ => Err(problems),
            };
        }
        let patch = match patch_of(&spec_dir) {
            Ok(patch) => patch,
            Err(e) => return Err(vec![format!("{e:#}")]),
        };
        for path in changed_paths(&spec_dir).unwrap_or_default() {
            if !ALLOWED_PREFIXES.iter().any(|p| path.starts_with(p)) {
                problems.push(format!(
                    "{path} is outside data/; revert it, and say what the MSC changes there in a block"
                ));
            }
        }
        let mut checked = Checked::default();
        match Spec::load(&spec_dir) {
            Err(e) => problems.push(format!("the spec no longer loads: {e:#}")),
            Ok(patched) => {
                for (i, item) in agent.iter().flat_map(|a| a.block.iter().enumerate()) {
                    match block_anchor(ctx.spec, &patched, item) {
                        Ok(anchor) => checked.blocks.push(MscBlock {
                            anchor,
                            text: item.text.trim().to_owned(),
                        }),
                        Err(problem) => problems.push(format!("block {}: {problem}", i + 1)),
                    }
                }
                for item in agent.iter().flat_map(|a| &a.unstable) {
                    match unstable_name(stacked, &patched, item) {
                        Ok(name) => checked.unstable.push(name),
                        Err(problem) => {
                            problems.push(format!("unstable name {:?}: {problem}", item.unstable))
                        }
                    }
                }
                let given = agent.as_ref().map_or(&[][..], |a| &a.event_kind[..]);
                match event_kinds(stacked, &patched, given) {
                    Ok(kinds) => checked.event_kinds = kinds,
                    Err(found) => problems.extend(found),
                }
            }
        }
        if !patch.is_empty() && problems.is_empty() {
            for check in CHECKS {
                match ctx.playpen.run_command(&job.key(), &spec_dir, &[], check) {
                    Ok(outcome) if outcome.success => {}
                    Ok(outcome) => problems.push(format!(
                        "`{}` failed:\n{}",
                        check.join(" "),
                        crate::http::truncate(&outcome.output, 3000)
                    )),
                    Err(e) => problems.push(format!("`{}` could not run: {e:#}", check.join(" "))),
                }
            }
        }
        match (problems.is_empty(), agent) {
            (true, Some(agent)) => Ok(Outcome::Converted(patch, agent, checked)),
            _ => Err(problems),
        }
    })?;
    let direct = requires.get(&number).cloned().unwrap_or_default();
    let (patch, agent, checked) = match outcome {
        Outcome::Converted(patch, agent, checked) => (patch, agent, checked),
        Outcome::Blocked(needed, agent) => return block(ctx, job, direct, needed, agent),
    };

    let overlay = overlay::compute(&source, ctx.spec, &ctx.spec_commit, number, &stack, &patch)
        .context("computing the overlay")?;
    let conversion = Conversion {
        provenance: job.provenance(&ctx.model),
        base_commit: ctx.spec_commit.clone(),
        patch_hash: hash_str(&patch),
        requires: direct,
        blocked: false,
        alias: aliases(number, &overlay.change, agent.alias),
        unstable: {
            let mut unstable = checked.unstable;
            unstable.sort();
            unstable.dedup();
            unstable
        },
        event_kind: checked.event_kinds,
        block: checked.blocks,
        notes: agent.notes,
    };
    ctx.store.write_text(&patch_path(number), &patch)?;
    ctx.store
        .write_toml(&conversion_path(number), &conversion)?;
    ctx.store.write_toml(&overlay_path(number), &overlay)?;
    ctx.store.commit(
        &[&msc::dir(number)],
        &format!("msc/{number}: convert to a spec patch"),
    )?;
    Ok(())
}

/// Why the agent can't have the MSCs in `needed` applied first, if it can't.
fn requirement_problems(
    ctx: &Context,
    requires: &stack::Requires,
    number: u32,
    needed: &[u32],
) -> Result<Vec<String>, Vec<String>> {
    let mut problems = Vec::new();
    for &r in needed {
        let meta: Option<MscMeta> = ctx
            .store
            .read_toml(&msc::meta_path(r))
            .map_err(|e| vec![format!("{e:#}")])?;
        if r == number {
            problems.push(format!("MSC{r} is this MSC; remove it from `requires`"));
        } else if !meta.is_some_and(|m| m.included) {
            problems.push(format!(
                "MSC{r} can't be applied first: it is already in the spec, was closed, or \
                 isn't known. Remove it from `requires`, convert this MSC without it, and say \
                 in the notes what is missing because of that"
            ));
        } else {
            let mut with = requires.clone();
            with.entry(number).or_default().push(r);
            if stack::order(&with, number).is_err() {
                problems.push(format!(
                    "MSC{r} builds on this MSC (directly or not), so it can't be applied first. \
                     Remove it from `requires`, convert this MSC without it, and say in the \
                     notes what is missing because of that"
                ));
            }
        }
    }
    Ok(problems)
}

/// Records that the conversion has to wait for the conversions of `needed`
/// (as well as `direct`, which it builds on already). Any earlier patch is
/// kept for the agent to reuse, but its overlay goes.
fn block(
    ctx: &mut Context,
    job: &Job,
    direct: Vec<u32>,
    needed: Vec<u32>,
    agent: AgentConversion,
) -> Result<()> {
    let Subject::Msc(meta) = &job.subject else {
        unreachable!("conversion jobs are about MSCs")
    };
    let number = meta.number;
    let patch = ctx
        .store
        .read_text(&patch_path(number))?
        .unwrap_or_default();
    let requires: BTreeSet<u32> = direct.into_iter().chain(needed.iter().copied()).collect();
    let conversion = Conversion {
        provenance: job.provenance(&ctx.model),
        base_commit: ctx.spec_commit.clone(),
        patch_hash: hash_str(&patch),
        requires: requires.into_iter().collect(),
        blocked: true,
        alias: Vec::new(),
        unstable: Vec::new(),
        event_kind: Vec::new(),
        block: Vec::new(),
        notes: agent.notes,
    };
    ctx.store
        .write_toml(&conversion_path(number), &conversion)?;
    ctx.store.remove(&overlay_path(number))?;
    ctx.store.commit(
        &[&msc::dir(number)],
        &format!("msc/{number}: wait for {} to be converted", mscs(&needed)),
    )?;
    Ok(())
}

/// `MSC1, MSC2 and MSC3`.
fn mscs(numbers: &[u32]) -> String {
    let names: Vec<String> = numbers.iter().map(|n| format!("MSC{n}")).collect();
    match names.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

fn patch_of(spec_dir: &std::path::Path) -> Result<String> {
    git(spec_dir, &["add", "-A"])?;
    git(spec_dir, &["diff", "--cached", "--binary", "HEAD"])
}

fn changed_paths(spec_dir: &std::path::Path) -> Result<Vec<String>> {
    Ok(git(spec_dir, &["diff", "--cached", "--name-only", "HEAD"])?
        .lines()
        .map(str::to_owned)
        .collect())
}

/// The resolved schema that `api` and `operation_id`, or `event`, name in
/// `spec`, if it has it.
fn schema_of<'a>(
    spec: &'a Spec,
    api: Option<&str>,
    operation_id: Option<&str>,
    event: Option<&str>,
) -> Result<Option<&'a Value>, String> {
    match (api, operation_id, event) {
        (Some(api), Some(operation_id), None) => Ok(spec
            .operations
            .get(&(api.to_owned(), operation_id.to_owned()))
            .map(|o| &o.resolved)),
        (None, None, Some(event)) => Ok(spec.events.get(event).map(|e| &e.resolved)),
        _ => Err("name either api and operation_id, or event".to_owned()),
    }
}

/// `client-server/getEvents`, `m.room.member`.
fn schema_name(api: Option<&str>, operation_id: Option<&str>, event: Option<&str>) -> String {
    event.map_or_else(
        || format!("{}/{}", api.unwrap_or(""), operation_id.unwrap_or("")),
        str::to_owned,
    )
}

/// Where a block goes: a quote from the base spec's prose (as the site
/// shows it), or a place in a schema of the spec with the MSC applied.
fn block_anchor(base: &Spec, patched: &Spec, block: &AgentBlock) -> Result<Anchor, String> {
    if block.text.trim().is_empty() {
        return Err("a block needs text".to_owned());
    }
    let (api, operation_id, event) = (
        block.api.as_deref(),
        block.operation_id.as_deref(),
        block.event.as_deref(),
    );
    if api.is_none() && operation_id.is_none() && event.is_none() && block.pointer.is_none() {
        let document = block
            .document
            .as_deref()
            .ok_or("give either a document and a quote from it, or a schema place")?;
        let text = base.documents.get(document).ok_or_else(|| {
            format!(
                "{document} isn't a document of the spec; give its path in /work/spec, like \
                 `content/client-server-api/_index.md`"
            )
        })?;
        return find_quote(
            &format!("{SPEC_DOCUMENT_PREFIX}{document}"),
            text,
            &block.quote,
        )?
        .map(Anchor::Text)
        .ok_or_else(|| "a block in a document needs a quote".to_owned());
    }
    if block.document.is_some() || !block.quote.trim().is_empty() {
        return Err("give either a quote or a schema place, not both".to_owned());
    }
    let pointer = block
        .pointer
        .as_deref()
        .ok_or("a schema place needs a pointer (\"\" for the whole endpoint or event)")?;
    let name = schema_name(api, operation_id, event);
    let schema = schema_of(patched, api, operation_id, event)?
        .ok_or_else(|| format!("{name} isn't in the spec, even with your changes"))?;
    if schema.pointer(pointer).is_none() {
        return Err(format!("pointer {pointer:?} doesn't exist in {name}"));
    }
    Ok(Anchor::Schema(SchemaAnchor {
        api: api.map(str::to_owned),
        operation_id: operation_id.map(str::to_owned),
        event: event.map(str::to_owned),
        pointer: pointer.to_owned(),
    }))
}

/// Checks an unstable name is for an event or field that the MSC adds:
/// in `patched`, but not in `base`.
fn unstable_name(
    base: &Spec,
    patched: &Spec,
    item: &AgentUnstable,
) -> Result<UnstableName, String> {
    let unstable = item.unstable.trim();
    if unstable.is_empty() {
        return Err("give the unstable name".to_owned());
    }
    let (api, operation_id, event) = (
        item.api.as_deref(),
        item.operation_id.as_deref(),
        item.event.as_deref(),
    );
    if api.is_some() && item.pointer.is_empty() {
        return Err("unstable paths of endpoints go in [[alias]]".to_owned());
    }
    let name = schema_name(api, operation_id, event);
    let at = |spec: &Spec| -> Result<bool, String> {
        Ok(schema_of(spec, api, operation_id, event)?
            .is_some_and(|s| s.pointer(&item.pointer).is_some()))
    };
    if !at(patched)? {
        return Err(format!(
            "{name} has nothing at {:?}, even with your changes",
            item.pointer
        ));
    }
    if at(base)? {
        return Err(format!(
            "{name} already has {:?}: unstable names are only for what the MSC adds",
            item.pointer
        ));
    }
    Ok(UnstableName {
        anchor: SchemaAnchor {
            api: api.map(str::to_owned),
            operation_id: operation_id.map(str::to_owned),
            event: event.map(str::to_owned),
            pointer: item.pointer.clone(),
        },
        unstable: unstable.to_owned(),
    })
}

/// Whether `schema` is, or inlines, a schema titled `title`.
fn inlines(schema: &Value, title: &str) -> bool {
    schema.get("title").and_then(Value::as_str) == Some(title)
        || schema
            .get("allOf")
            .and_then(Value::as_array)
            .is_some_and(|all| all.iter().any(|s| inlines(s, title)))
}

/// As in `conversion.toml`: `account-data`.
fn kind_name(kind: EventKind) -> String {
    serde_json::to_value(kind)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Checks there's one kind for every event the MSC adds (in `patched` but
/// not `base`), agreeing with the room event schema it inlines, if any.
fn event_kinds(
    base: &Spec,
    patched: &Spec,
    given: &[EventKindEntry],
) -> Result<Vec<EventKindEntry>, Vec<String>> {
    let mut problems = Vec::new();
    let added: Vec<&str> = patched
        .events
        .keys()
        .filter(|name| !base.events.contains_key(*name))
        .map(String::as_str)
        .collect();
    for entry in given {
        if !added.contains(&entry.event.as_str()) {
            problems.push(format!(
                "[[event_kind]] {}: only give kinds for the events the MSC adds",
                entry.event
            ));
        } else if given.iter().filter(|e| e.event == entry.event).count() > 1 {
            problems.push(format!("[[event_kind]] {} is given twice", entry.event));
        }
    }
    for name in &added {
        let schema = &patched.events[*name].resolved;
        let expected = if inlines(schema, "StateEvent") {
            Some(EventKind::State)
        } else if inlines(schema, "RoomEvent") {
            Some(EventKind::Message)
        } else {
            None
        };
        match given.iter().find(|e| e.event == *name) {
            None => problems.push(format!("give the kind of {name} in [[event_kind]]")),
            Some(entry) => match expected {
                Some(kind) if kind != entry.kind => problems.push(format!(
                    "{name} inlines the {} event schema, so its kind is {kind:?}",
                    if kind == EventKind::State {
                        "state"
                    } else {
                        "room"
                    },
                )),
                None if matches!(entry.kind, EventKind::State | EventKind::Message) => problems
                    .push(format!(
                        "{name} is a {} event, so it must inline the {} event schema",
                        kind_name(entry.kind),
                        if entry.kind == EventKind::State {
                            "state"
                        } else {
                            "room"
                        },
                    )),
                _ => {}
            },
        }
    }
    if problems.is_empty() {
        let mut kinds = given.to_vec();
        kinds.sort();
        Ok(kinds)
    } else {
        Err(problems)
    }
}

/// The agent's aliases, plus the conventional unstable path for every new
/// endpoint it didn't give one for. An alias of a path to itself is no alias:
/// agents write those when the MSC gives no unstable path.
fn aliases(number: u32, changes: &[Change], given: Vec<EndpointAlias>) -> Vec<EndpointAlias> {
    let mut aliases: BTreeSet<EndpointAlias> = given
        .into_iter()
        .filter(|a| a.unstable_path != a.stable_path)
        .collect();
    for change in changes {
        if let Change::EndpointAdded { method, path, .. } = change
            && !aliases
                .iter()
                .any(|a| &a.stable_path == path && &a.method == method)
            && let Some(unstable_path) = unstable_alias(path, number)
        {
            aliases.insert(EndpointAlias {
                method: method.clone(),
                stable_path: path.clone(),
                unstable_path,
            });
        }
    }
    aliases.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::spec::EventSchema;
    use serde_json::json;

    fn event(name: &str, resolved: serde_json::Value) -> (String, EventSchema) {
        (
            name.to_owned(),
            EventSchema {
                name: name.to_owned(),
                event_type: name.to_owned(),
                variant: None,
                file: format!("data/event-schemas/schema/{name}.yaml"),
                resolved,
            },
        )
    }

    /// `m.a` gains `content.y`, and `m.b` is new.
    fn specs() -> (Spec, Spec) {
        let base = Spec {
            events: [event(
                "m.a",
                json!({"properties": {"content": {"properties": {"x": {}}}}}),
            )]
            .into(),
            documents: [(
                "content/rooms.md".to_owned(),
                "# Rooms\n\nRooms have names.\n".to_owned(),
            )]
            .into(),
            ..Spec::default()
        };
        let patched = Spec {
            events: [
                event(
                    "m.a",
                    json!({"properties": {"content": {"properties": {"x": {}, "y": {}}}}}),
                ),
                event("m.b", json!({"properties": {}})),
            ]
            .into(),
            documents: base.documents.clone(),
            ..Spec::default()
        };
        (base, patched)
    }

    fn block(
        document: Option<&str>,
        quote: &str,
        event: Option<&str>,
        pointer: Option<&str>,
    ) -> AgentBlock {
        AgentBlock {
            document: document.map(str::to_owned),
            quote: quote.to_owned(),
            api: None,
            operation_id: None,
            event: event.map(str::to_owned),
            pointer: pointer.map(str::to_owned),
            text: "Rooms also have topics.".to_owned(),
        }
    }

    #[test]
    fn places_blocks_by_quote() {
        let (base, patched) = specs();
        let anchor = block_anchor(
            &base,
            &patched,
            &block(Some("content/rooms.md"), "have names", None, None),
        );
        assert!(
            matches!(anchor, Ok(Anchor::Text(a)) if a.document == "spec:content/rooms.md" && a.exact == "have names")
        );
        assert!(
            block_anchor(
                &base,
                &patched,
                &block(Some("content/rooms.md"), "have topics", None, None)
            )
            .is_err()
        );
        assert!(
            block_anchor(
                &base,
                &patched,
                &block(Some("content/nowhere.md"), "have names", None, None)
            )
            .is_err()
        );
        assert!(block_anchor(&base, &patched, &block(None, "have names", None, None)).is_err());
    }

    #[test]
    fn places_blocks_in_schemas() {
        let (base, patched) = specs();
        let pointer = "/properties/content/properties/y";
        let anchor = block_anchor(
            &base,
            &patched,
            &block(None, "", Some("m.a"), Some(pointer)),
        );
        assert!(
            matches!(anchor, Ok(Anchor::Schema(a)) if a.event.as_deref() == Some("m.a") && a.pointer == pointer)
        );
        assert!(block_anchor(&base, &patched, &block(None, "", Some("m.b"), Some(""))).is_ok());
        assert!(
            block_anchor(
                &base,
                &patched,
                &block(None, "", Some("m.a"), Some("/nope"))
            )
            .is_err()
        );
        assert!(block_anchor(&base, &patched, &block(None, "", Some("m.c"), Some(""))).is_err());
        assert!(
            block_anchor(
                &base,
                &patched,
                &block(
                    Some("content/rooms.md"),
                    "have names",
                    Some("m.a"),
                    Some("")
                )
            )
            .is_err()
        );
    }

    #[test]
    fn needs_block_text() {
        let (base, patched) = specs();
        let mut empty = block(None, "", Some("m.a"), Some(""));
        empty.text = " ".to_owned();
        assert!(block_anchor(&base, &patched, &empty).is_err());
    }

    fn unstable(event: &str, pointer: &str) -> AgentUnstable {
        AgentUnstable {
            api: None,
            operation_id: None,
            event: Some(event.to_owned()),
            pointer: pointer.to_owned(),
            unstable: "org.matrix.msc1.example".to_owned(),
        }
    }

    #[test]
    fn names_only_what_the_msc_adds() {
        let (base, patched) = specs();
        let name = unstable_name(&base, &patched, &unstable("m.b", "")).unwrap();
        assert_eq!(name.anchor.event.as_deref(), Some("m.b"));
        assert_eq!(name.unstable, "org.matrix.msc1.example");
        assert!(
            unstable_name(
                &base,
                &patched,
                &unstable("m.a", "/properties/content/properties/y")
            )
            .is_ok()
        );
        assert!(unstable_name(&base, &patched, &unstable("m.a", "")).is_err());
        assert!(
            unstable_name(
                &base,
                &patched,
                &unstable("m.a", "/properties/content/properties/x")
            )
            .is_err()
        );
        assert!(unstable_name(&base, &patched, &unstable("m.c", "")).is_err());
    }

    #[test]
    fn replaces_aliases_that_are_their_own_stable_path() {
        let path = "/_matrix/client/v1/rooms/{roomId}/labels";
        let added = Change::EndpointAdded {
            api: "client-server".to_owned(),
            operation_id: "getRoomLabels".to_owned(),
            method: "GET".to_owned(),
            path: path.to_owned(),
            route: "/api/client/v1/rooms/_roomId_/labels".to_owned(),
            file: "data/api/client-server/labels.yaml".to_owned(),
            operation_json: "{}".to_owned(),
        };
        let given = EndpointAlias {
            method: "GET".to_owned(),
            stable_path: path.to_owned(),
            unstable_path: path.to_owned(),
        };
        assert_eq!(
            aliases(4152, &[added], vec![given]),
            [EndpointAlias {
                method: "GET".to_owned(),
                stable_path: path.to_owned(),
                unstable_path: "/_matrix/client/unstable/org.matrix.msc4152/rooms/{roomId}/labels"
                    .to_owned(),
            }],
        );
    }

    fn kind(event: &str, kind: EventKind) -> EventKindEntry {
        EventKindEntry {
            event: event.to_owned(),
            kind,
        }
    }

    #[test]
    fn needs_a_kind_for_every_new_event() {
        let (base, mut patched) = specs();
        patched.events.extend([event(
            "m.s",
            json!({"allOf": [{"title": "StateEvent", "allOf": [{"title": "RoomEvent"}]}]}),
        )]);
        let kinds = event_kinds(
            &base,
            &patched,
            &[
                kind("m.b", EventKind::AccountData),
                kind("m.s", EventKind::State),
            ],
        )
        .unwrap();
        assert_eq!(kinds.len(), 2);
        // m.s is missing.
        assert!(event_kinds(&base, &patched, &[kind("m.b", EventKind::ToDevice)]).is_err());
        // m.a isn't new.
        assert!(
            event_kinds(
                &base,
                &patched,
                &[
                    kind("m.a", EventKind::Other),
                    kind("m.b", EventKind::Other),
                    kind("m.s", EventKind::State)
                ]
            )
            .is_err()
        );
        // m.s inlines the state event schema; m.b doesn't.
        assert!(
            event_kinds(
                &base,
                &patched,
                &[
                    kind("m.b", EventKind::Other),
                    kind("m.s", EventKind::Message)
                ]
            )
            .is_err()
        );
        assert!(
            event_kinds(
                &base,
                &patched,
                &[kind("m.b", EventKind::State), kind("m.s", EventKind::State)]
            )
            .is_err()
        );
    }

    #[test]
    fn lists_mscs() {
        assert_eq!(mscs(&[]), "");
        assert_eq!(mscs(&[1]), "MSC1");
        assert_eq!(mscs(&[1, 2]), "MSC1 and MSC2");
        assert_eq!(mscs(&[1, 2, 3]), "MSC1, MSC2 and MSC3");
    }
}
