//! Implementation divergence audits: check an implementation's code against
//! an MSC (here) or an area of the base spec (`spec_audit`), recording its
//! support and any divergences. Divergence notes are never deleted; ones the
//! code no longer has are marked fixed in the audited version.
//!
//! MSCs are only audited for implementations whose code mentions them
//! (found with `git grep`), which keeps the LLM's work proportionate.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::Deserialize;

use super::{
    Context, Job, Profile, Subject, base_inputs, is_slug, msc_tier, read_agent_toml, staleness,
};
use crate::anchor::Anchor;
use crate::config::Implementation;
use crate::git::{git_ok, head_commit};
use crate::model::{
    CodeReference, Divergence, ImplementationVersion, Severity, Support, SupportStatus,
};
use crate::msc;
use crate::overlay::overlay_path;
use crate::playpen::Mount;
use crate::sources;

pub fn support_path(number: u32, implementation: &str) -> String {
    format!("{}/support/{implementation}.toml", msc::dir(number))
}

pub fn divergence_path(implementation: &str, id: &str) -> String {
    format!("divergence/{implementation}/{id}.toml")
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentSupport {
    status: SupportStatus,
    #[serde(default)]
    unstable_only: bool,
    summary: String,
    #[serde(default)]
    evidence: Vec<CodeReference>,
    #[serde(default)]
    divergence: Vec<AgentDivergence>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentDivergence {
    pub id: String,
    title: String,
    description: String,
    severity: Severity,
    /// Text the code diverges from, or `""`.
    #[serde(default)]
    pub quote: String,
    /// Or a place in a schema (spec audits only).
    pub api: Option<String>,
    pub operation_id: Option<String>,
    pub event: Option<String>,
    pub pointer: Option<String>,
    #[serde(default)]
    fixed: bool,
    #[serde(default)]
    code: Vec<CodeReference>,
}

impl AgentDivergence {
    pub fn has_schema_target(&self) -> bool {
        self.api.is_some()
            || self.operation_id.is_some()
            || self.event.is_some()
            || self.pointer.is_some()
    }
}

/// MSC numbers mentioned anywhere in an implementation's code at `commit`.
pub fn mentioned_mscs(checkout: &Path, commit: &str) -> BTreeSet<u32> {
    let Some(output) = git_ok(
        checkout,
        &[
            "grep",
            "-I",
            "-i",
            "-o",
            "-h",
            "-E",
            "msc[-_ ]?[0-9]{3,5}",
            commit,
        ],
    ) else {
        return BTreeSet::new();
    };
    output
        .lines()
        .filter_map(|line| {
            let digits: String = line.chars().filter(char::is_ascii_digit).collect();
            digits.parse().ok()
        })
        .collect()
}

pub fn plan(ctx: &Context) -> Result<Vec<Job>> {
    let mut jobs = Vec::new();
    let mscs = msc::included(ctx.store)?;
    for implementation in &ctx.config.implementations {
        let checkout = ctx.store.path(&implementation.source.path);
        let Ok(commit) = head_commit(&checkout) else {
            log::warn!(
                "{} is not checked out; skipping its audits",
                implementation.id
            );
            continue;
        };
        let mentioned = mentioned_mscs(&checkout, &commit);
        for meta in &mscs {
            let Some(text_hash) = meta.text_hash.clone() else {
                continue;
            };
            if !mentioned.contains(&meta.number) {
                continue;
            }
            let mut inputs = base_inputs(Profile::DivergenceAudit, &ctx.model);
            inputs.insert("msc_text".into(), text_hash);
            inputs.insert("code".into(), commit.clone());
            if let Some(overlay) = ctx.store.read_text(&overlay_path(meta.number))? {
                inputs.insert("overlay".into(), crate::hashing::hash_str(&overlay));
            }
            let previous: Option<Support> = ctx
                .store
                .read_toml(&support_path(meta.number, &implementation.id))?;
            let stale = staleness(
                previous.as_ref().and_then(|s| s.provenance.as_ref()),
                &inputs,
                &["code"],
                ctx.config.data.audit_refresh_days,
            );
            if let Some(new) = stale {
                jobs.push(Job {
                    profile: Profile::DivergenceAudit,
                    // Audits come after the MSC's own profiles in its tier.
                    tier: msc_tier(ctx.config, meta),
                    new,
                    heat: 0,
                    updated_at: meta.updated_at.clone(),
                    subject: Subject::MscImplementation(meta.clone(), implementation.id.clone()),
                    inputs,
                });
            }
        }
    }
    Ok(jobs)
}

pub fn run(ctx: &mut Context, job: &Job) -> Result<()> {
    let Subject::MscImplementation(meta, implementation_id) = &job.subject else {
        unreachable!("divergence audits are about an MSC and an implementation")
    };
    let number = meta.number;
    let workspace = ctx.workspace(job)?;
    let text = super::msc_text(ctx.store, meta)?;
    std::fs::write(workspace.join("msc.md"), &text)?;
    if let Some(overlay) = ctx.store.read_text(&overlay_path(number))? {
        std::fs::write(workspace.join("overlay.toml"), overlay)?;
    }
    let document = msc::text_path(number);
    let target = AuditTarget {
        implementation_id,
        support_path: support_path(number, implementation_id),
        id_prefix: format!("msc{number}-"),
        msc: Some(number),
        area: None,
        title: meta.title.clone(),
        commit_subject: format!("msc/{number}"),
        prompt_values: vec![("number".into(), number.to_string())],
        extra_mounts: Vec::new(),
    };
    run_audit(ctx, job, &workspace, target, |item| {
        if item.has_schema_target() {
            return Err("MSC audits only quote text; remove the schema fields".to_owned());
        }
        Ok(super::ambiguity::find_quote(&document, &text, &item.quote)?.map(Anchor::Text))
    })
}

/// What an audit is about, beyond the implementation.
pub struct AuditTarget<'a> {
    pub implementation_id: &'a str,
    pub support_path: String,
    /// Every divergence ID must start with this.
    pub id_prefix: String,
    pub msc: Option<u32>,
    pub area: Option<String>,
    pub title: String,
    /// Start of the commit message: `msc/4186`, `spec-review/<area>`.
    pub commit_subject: String,
    /// Prompt placeholders beyond the common ones.
    pub prompt_values: Vec<(String, String)>,
    pub extra_mounts: Vec<Mount>,
}

/// Runs an audit whose workspace already holds the text audited against:
/// gives the agent the implementation's code and its previous findings, then
/// merges the new findings in.
pub fn run_audit(
    ctx: &mut Context,
    job: &Job,
    workspace: &Path,
    target: AuditTarget,
    anchor_of: impl Fn(&AgentDivergence) -> Result<Option<Anchor>, String>,
) -> Result<()> {
    let implementation_id = target.implementation_id;
    let implementation: &Implementation = ctx
        .config
        .implementation(implementation_id)
        .expect("planned from the configuration");

    // Earlier findings, for the agent to update.
    let previous_support: Option<Support> = ctx.store.read_toml(&target.support_path)?;
    let mut previous_divergences = BTreeMap::new();
    for id in previous_support.iter().flat_map(|s| &s.divergences) {
        if let Some(divergence) = ctx
            .store
            .read_toml::<Divergence>(&divergence_path(implementation_id, id))?
        {
            previous_divergences.insert(id.clone(), divergence);
        }
    }
    let previous_text = if let Some(support) = &previous_support {
        let dir = workspace.join("previous");
        std::fs::create_dir_all(dir.join("divergence"))?;
        std::fs::write(dir.join("support.toml"), crate::store::to_toml(support)?)?;
        for (id, divergence) in &previous_divergences {
            std::fs::write(
                dir.join(format!("divergence/{id}.toml")),
                crate::store::to_toml(divergence)?,
            )?;
        }
        "\n`/work/previous/` holds the previous audit (`support.toml`) and its divergences \
         (`divergence/`), from an older commit. Update them."
    } else {
        ""
    };

    let checkout = ctx.store.path(&implementation.source.path);
    let commit = head_commit(&checkout)?;
    let version = sources::describe(ctx.store, &implementation.source, &commit);
    let mut values: Vec<(&str, &str)> = vec![
        ("title", &target.title),
        ("implementation", &implementation.name),
        ("commit", &commit),
        ("previous", previous_text),
        ("prefix", &target.id_prefix),
    ];
    values.extend(
        target
            .prompt_values
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str())),
    );
    let prompt = ctx.prompt(job.profile, &values);
    let mut mounts = vec![
        Mount {
            source: checkout.clone(),
            target: "/repo".into(),
            read_only: true,
        },
        Mount {
            source: sources::git_dir(ctx.store, &implementation.source)?,
            target: "/repo.git".into(),
            read_only: true,
        },
    ];
    mounts.extend(target.extra_mounts.iter().cloned());

    let open_previous: BTreeSet<String> = previous_divergences
        .iter()
        .filter(|(_, d)| d.fixed_in.is_none())
        .map(|(id, _)| id.clone())
        .collect();
    let out: PathBuf = workspace.join("out/support.toml");
    let prefix = &target.id_prefix;
    let (agent, anchors) = ctx.run_agent(job, workspace, &mounts, &prompt, || {
        let agent: AgentSupport = read_agent_toml(&out)?;
        let mut problems = Vec::new();
        let mut ids = BTreeSet::new();
        let mut anchors = BTreeMap::new();
        for divergence in &agent.divergence {
            if !divergence.id.starts_with(prefix.as_str()) || !is_slug(&divergence.id) {
                problems.push(format!(
                    "divergence id {:?} must be {prefix}<lowercase-hyphenated-slug>",
                    divergence.id
                ));
            }
            if !ids.insert(divergence.id.clone()) {
                problems.push(format!("divergence id {:?} is used twice", divergence.id));
            }
            match anchor_of(divergence) {
                Ok(anchor) => {
                    anchors.insert(divergence.id.clone(), anchor);
                }
                Err(problem) => problems.push(format!("{}: {problem}", divergence.id)),
            }
        }
        for missing in open_previous.difference(&ids) {
            problems.push(format!(
                "earlier divergence {missing} is missing; list it, with fixed = true if it no longer applies"
            ));
        }
        if problems.is_empty() {
            Ok((agent, anchors))
        } else {
            Err(problems)
        }
    })?;

    let here = ImplementationVersion {
        version: version.clone(),
        commit: commit.clone(),
    };
    let provenance = job.provenance(&ctx.model);
    let mut ids = BTreeSet::new();
    for item in &agent.divergence {
        let previous = previous_divergences.get(&item.id);
        if item.fixed && previous.is_none() {
            // A new divergence that is already fixed is noise.
            continue;
        }
        let fixed_in = match previous.and_then(|p| p.fixed_in.clone()) {
            Some(fixed) => Some(fixed),
            None if item.fixed => Some(here.clone()),
            None => None,
        };
        let mut code = item.code.clone();
        code.sort();
        let divergence = Divergence {
            id: item.id.clone(),
            implementation: implementation_id.to_owned(),
            title: item.title.trim().to_owned(),
            description: item.description.trim().to_owned(),
            severity: item.severity,
            msc: target.msc,
            area: target.area.clone(),
            anchor: anchors.get(&item.id).cloned().flatten(),
            code,
            found_in: previous.map_or_else(|| here.clone(), |p| p.found_in.clone()),
            fixed_in,
            provenance: provenance.clone(),
        };
        ctx.store
            .write_toml(&divergence_path(implementation_id, &item.id), &divergence)?;
        ids.insert(item.id.clone());
    }
    // Never drop a divergence from the record, even if the agent forgot one
    // that was already fixed.
    ids.extend(previous_divergences.keys().cloned());

    let mut evidence = agent.evidence;
    evidence.sort();
    let support = Support {
        provenance: Some(provenance),
        implementation: implementation_id.to_owned(),
        commit,
        version,
        status: agent.status,
        unstable_only: agent.unstable_only,
        summary: Some(agent.summary.trim().to_owned()),
        evidence,
        divergences: ids.into_iter().collect(),
    };
    ctx.store.write_toml(&target.support_path, &support)?;
    ctx.store.commit(
        &[
            &target.support_path,
            &format!("divergence/{implementation_id}"),
        ],
        &format!(
            "{}: audit {implementation_id} support",
            target.commit_subject
        ),
    )?;
    Ok(())
}
