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

use super::{Context, Job, Profile, Subject, base_inputs, msc_tier, read_agent_toml, staleness};
use crate::git::{git, git_with_input};
use crate::hashing::hash_str;
use crate::model::{Conversion, EndpointAlias, MscMeta};
use crate::msc;
use crate::overlay::{self, conversion_path, overlay_path, patch_path};
use crate::spec::Spec;
use crate::spec::diff::Change;
use crate::spec::routes::unstable_alias;
use crate::stack::{self, Stack};

/// Where a conversion may make changes.
const ALLOWED_PREFIXES: [&str; 2] = ["data/", "content/"];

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
}

/// What a conversion came to.
enum Outcome {
    Converted(String, AgentConversion),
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
                problems.push(format!("{path} is outside data/ and content/; revert it"));
            }
        }
        if let Err(e) = Spec::load(&spec_dir) {
            problems.push(format!("the spec no longer loads: {e:#}"));
        } else if !patch.is_empty() {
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
            (true, Some(agent)) => Ok(Outcome::Converted(patch, agent)),
            _ => Err(problems),
        }
    })?;
    let direct = requires.get(&number).cloned().unwrap_or_default();
    let (patch, agent) = match outcome {
        Outcome::Converted(patch, agent) => (patch, agent),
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
        unstable: Vec::new(),
        block: Vec::new(),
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

/// The agent's aliases, plus the conventional unstable path for every new
/// endpoint it didn't give one for.
fn aliases(number: u32, changes: &[Change], given: Vec<EndpointAlias>) -> Vec<EndpointAlias> {
    let mut aliases: BTreeSet<EndpointAlias> = given.into_iter().collect();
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

    fn block(document: Option<&str>, quote: &str, event: Option<&str>, pointer: Option<&str>) -> AgentBlock {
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
        let anchor = block_anchor(&base, &patched, &block(Some("content/rooms.md"), "have names", None, None));
        assert!(matches!(anchor, Ok(Anchor::Text(a)) if a.document == "spec:content/rooms.md" && a.exact == "have names"));
        assert!(block_anchor(&base, &patched, &block(Some("content/rooms.md"), "have topics", None, None)).is_err());
        assert!(block_anchor(&base, &patched, &block(Some("content/nowhere.md"), "have names", None, None)).is_err());
        assert!(block_anchor(&base, &patched, &block(None, "have names", None, None)).is_err());
    }

    #[test]
    fn places_blocks_in_schemas() {
        let (base, patched) = specs();
        let pointer = "/properties/content/properties/y";
        let anchor = block_anchor(&base, &patched, &block(None, "", Some("m.a"), Some(pointer)));
        assert!(matches!(anchor, Ok(Anchor::Schema(a)) if a.event.as_deref() == Some("m.a") && a.pointer == pointer));
        assert!(block_anchor(&base, &patched, &block(None, "", Some("m.b"), Some(""))).is_ok());
        assert!(block_anchor(&base, &patched, &block(None, "", Some("m.a"), Some("/nope"))).is_err());
        assert!(block_anchor(&base, &patched, &block(None, "", Some("m.c"), Some(""))).is_err());
        assert!(
            block_anchor(&base, &patched, &block(Some("content/rooms.md"), "have names", Some("m.a"), Some(""))).is_err()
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
        assert!(unstable_name(&base, &patched, &unstable("m.a", "/properties/content/properties/y")).is_ok());
        assert!(unstable_name(&base, &patched, &unstable("m.a", "")).is_err());
        assert!(unstable_name(&base, &patched, &unstable("m.a", "/properties/content/properties/x")).is_err());
        assert!(unstable_name(&base, &patched, &unstable("m.c", "")).is_err());
    }

    #[test]
    fn lists_mscs() {
        assert_eq!(mscs(&[]), "");
        assert_eq!(mscs(&[1]), "MSC1");
        assert_eq!(mscs(&[1, 2]), "MSC1 and MSC2");
        assert_eq!(mscs(&[1, 2, 3]), "MSC1, MSC2 and MSC3");
    }
}
