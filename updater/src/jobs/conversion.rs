//! MSC spec conversion: the agent edits a matrix-spec checkout so that it
//! reads as if the MSC were accepted; the diff becomes the MSC's
//! `conversion.patch`. The result must load and pass matrix-spec's own
//! checks, or it goes back to the agent.

use std::collections::BTreeSet;

use anyhow::{Context as _, Result};
use serde::Deserialize;

use super::{Context, Job, Profile, Subject, base_inputs, msc_tier, read_agent_toml, staleness};
use crate::git::git;
use crate::hashing::hash_str;
use crate::model::{Conversion, EndpointAlias};
use crate::msc;
use crate::overlay::{self, conversion_path, overlay_path, patch_path};
use crate::spec::Spec;
use crate::spec::diff::Change;
use crate::spec::routes::unstable_alias;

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
}

pub fn plan(ctx: &Context) -> Result<Vec<Job>> {
    let mut jobs = Vec::new();
    for meta in msc::included(ctx.store)? {
        let Some(text_hash) = meta.text_hash.clone() else {
            continue;
        };
        let mut inputs = base_inputs(Profile::SpecConversion, &ctx.model);
        inputs.insert("msc_text".into(), text_hash);
        inputs.insert("base".into(), ctx.spec_commit.clone());
        let previous: Option<Conversion> = ctx.store.read_toml(&conversion_path(meta.number))?;
        if let Some(new) = staleness(previous.as_ref().map(|c| &c.provenance), &inputs, &[], 0) {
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
    let prompt = ctx.prompt(
        Profile::SpecConversion,
        &[
            ("number", &number.to_string()),
            ("title", &meta.title),
            ("previous", previous),
        ],
    );

    let out = workspace.join("out/conversion.toml");
    let (patch, agent) = ctx.run_agent(job, &workspace, &[], &prompt, || {
        let mut problems = Vec::new();
        let agent: Option<AgentConversion> = match read_agent_toml(&out) {
            Ok(agent) => Some(agent),
            Err(e) => {
                problems.extend(e);
                None
            }
        };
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
            (true, Some(agent)) => Ok((patch, agent)),
            _ => Err(problems),
        }
    })?;

    let overlay = overlay::compute(
        &source,
        ctx.spec,
        &ctx.spec_commit,
        number,
        &crate::stack::Stack::default(),
        &patch,
    )
    .context("computing the overlay")?;
    let conversion = Conversion {
        provenance: job.provenance(&ctx.model),
        base_commit: ctx.spec_commit.clone(),
        patch_hash: hash_str(&patch),
        requires: Vec::new(),
        blocked: false,
        alias: aliases(number, &overlay.change, agent.alias),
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
