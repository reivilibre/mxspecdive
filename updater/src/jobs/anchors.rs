//! Anchor relocation: for text anchors that fuzzy matching couldn't
//! re-attach (orphans), asks the agent where the passage went. Anchors it
//! can't place stay orphaned; the attempt is remembered through the job's
//! failure record, so it isn't retried until the document changes.

use std::collections::BTreeMap;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use super::{Context, Job, Profile, Subject, base_inputs, read_agent_toml};
use crate::anchor::{self, TextAnchor};
use crate::hashing::hash_str;
use crate::reanchor::{Documents, anchored_files, for_each_anchor};
use crate::spec::markdown;

/// Orphans are low priority: the annotations still show, just unplaced.
const TIER: u8 = 2;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentRelocated {
    #[serde(default)]
    anchor: Vec<AgentAnchor>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentAnchor {
    id: String,
    quote: String,
}

#[derive(Serialize)]
struct OrphansFile {
    orphan: Vec<Orphan>,
}

#[derive(Serialize)]
struct Orphan {
    id: String,
    prefix: String,
    exact: String,
    suffix: String,
}

/// An orphan's ID: stable across runs, as it is derived from the quote.
fn orphan_id(anchor: &TextAnchor) -> String {
    hash_str(&format!(
        "{}\n{}\n{}",
        anchor.prefix, anchor.exact, anchor.suffix
    ))[7..19]
        .to_owned()
}

/// Orphaned anchors and the files holding them.
type OrphansByDocument = BTreeMap<String, (Vec<TextAnchor>, Vec<String>)>;

/// Orphaned anchors, by document.
fn orphans(ctx: &Context) -> Result<OrphansByDocument> {
    let mut by_document = OrphansByDocument::new();
    for rel in anchored_files(ctx.store)? {
        let mut found = Vec::new();
        // Read-only pass: the closure changes nothing, so nothing is written.
        for_each_anchor(ctx.store, &rel, |anchor| {
            if anchor.orphaned {
                found.push(anchor.clone());
            }
            false
        })?;
        for anchor in found {
            let entry = by_document.entry(anchor.document.clone()).or_default();
            if !entry.1.contains(&rel) {
                entry.1.push(rel.clone());
            }
            entry.0.push(anchor);
        }
    }
    Ok(by_document)
}

pub fn plan(ctx: &Context) -> Result<Vec<Job>> {
    let mut jobs = Vec::new();
    let mut documents = Documents::new(ctx.store, ctx.config);
    for (document, (anchors, files)) in orphans(ctx)? {
        let Some(text) = documents.get(&document) else {
            // The document itself is gone; nothing to relocate into.
            continue;
        };
        let mut inputs = base_inputs(Profile::AnchorRelocation, &ctx.model);
        inputs.insert("document".into(), hash_str(text));
        let mut ids: Vec<String> = anchors.iter().map(orphan_id).collect();
        ids.sort();
        ids.dedup();
        inputs.insert("orphans".into(), hash_str(&ids.join(",")));
        jobs.push(Job {
            profile: Profile::AnchorRelocation,
            tier: TIER,
            new: true,
            heat: 0,
            updated_at: String::new(),
            subject: Subject::Document(document, files),
            inputs,
        });
    }
    Ok(jobs)
}

pub fn run(ctx: &mut Context, job: &Job) -> Result<()> {
    let Subject::Document(document, files) = &job.subject else {
        unreachable!("anchor relocation is about a document")
    };
    let text = Documents::new(ctx.store, ctx.config)
        .get(document)
        .map(str::to_owned)
        .ok_or_else(|| anyhow::anyhow!("{document} vanished"))?;
    let workspace = ctx.workspace(job)?;
    std::fs::write(workspace.join("document.md"), &text)?;

    let mut orphans = BTreeMap::new();
    for rel in files {
        for_each_anchor(ctx.store, rel, |anchor| {
            if anchor.orphaned && &anchor.document == document {
                orphans.insert(orphan_id(anchor), anchor.clone());
            }
            false
        })?;
    }
    let file = OrphansFile {
        orphan: orphans
            .iter()
            .map(|(id, a)| Orphan {
                id: id.clone(),
                prefix: a.prefix.clone(),
                exact: a.exact.clone(),
                suffix: a.suffix.clone(),
            })
            .collect(),
    };
    std::fs::write(
        workspace.join("orphans.toml"),
        crate::store::to_toml(&file)?,
    )?;

    let prompt = ctx.prompt(Profile::AnchorRelocation, &[]);
    let out = workspace.join("out/relocated.toml");
    let relocated: BTreeMap<String, Option<TextAnchor>> =
        ctx.run_agent(job, &workspace, &[], &prompt, || {
            let agent: AgentRelocated = read_agent_toml(&out)?;
            let mut problems = Vec::new();
            let mut relocated = BTreeMap::new();
            for item in &agent.anchor {
                if !orphans.contains_key(&item.id) {
                    problems.push(format!("unknown orphan id {:?}", item.id));
                    continue;
                }
                match super::ambiguity::find_quote(document, &text, &item.quote) {
                    Ok(anchor) => {
                        relocated.insert(item.id.clone(), anchor);
                    }
                    Err(problem) => problems.push(format!("{}: {problem}", item.id)),
                }
            }
            for id in orphans.keys() {
                if !relocated.contains_key(id) {
                    problems.push(format!("orphan {id} is missing from the output"));
                }
            }
            if problems.is_empty() {
                Ok(relocated)
            } else {
                Err(problems)
            }
        })?;

    let mut placed = 0;
    for rel in files {
        for_each_anchor(ctx.store, rel, |anchor| {
            if !(anchor.orphaned && &anchor.document == document) {
                return false;
            }
            match relocated.get(&orphan_id(anchor)) {
                Some(Some(new)) => {
                    let mut new =
                        anchor::quote(document, &text, new.start, new.start + new.exact.len());
                    new.heading = markdown::heading_at(&text, new.start);
                    *anchor = new;
                    placed += 1;
                    true
                }
                _ => false,
            }
        })?;
    }
    let paths: Vec<&str> = files.iter().map(String::as_str).collect();
    ctx.store
        .commit(&paths, &format!("{document}: relocate {placed} anchor(s)"))?;
    if placed < orphans.len() {
        // Recorded as a failure, so the rest aren't retried until the
        // document (or the set of orphans) changes.
        bail!(
            "{} anchor(s) are gone from {document}",
            orphans.len() - placed
        );
    }
    Ok(())
}
