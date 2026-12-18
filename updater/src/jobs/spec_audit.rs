//! Divergence audits of implementations against the base spec, one
//! (implementation, area) at a time, for areas that place endpoints or
//! events the implementation is meant to implement.
//!
//! Deliberately very incremental: only `budget.max_spec_audits` a run, never
//! before every MSC job, and each refreshed at most every
//! `data.spec_audit_refresh_days`. The first pass over every implementation
//! takes months, which is fine: findings accumulate as it goes, hottest areas
//! first (open tickets, and event types the code mentions).

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::Result;

use super::divergence::{AuditTarget, run_audit};
use super::spec_review::{area_anchor, area_inputs, prepare_area};
use super::{Context, Job, Profile, Subject, base_inputs, staleness};
use crate::config::Implementation;
use crate::git::{git_ok, head_commit};
use crate::model::Support;
use crate::playpen::Mount;
use crate::spec::Spec;
use crate::spec::areas::{Area, areas};
use crate::tickets::Heat;

/// Last of all: after every MSC profile and ticket correlation.
const TIER: u8 = 4;

pub fn support_path(area: &Area, implementation: &str) -> String {
    format!("{}/support/{implementation}.toml", area.dir())
}

/// Whether `implementation` is meant to implement anything in `area`.
pub fn relevant(implementation: &Implementation, area: &Area) -> bool {
    !area.events.is_empty()
        || area
            .operations
            .iter()
            .any(|(api, _)| implementation.apis.contains(api))
}

/// Event types the implementation's code mentions at `commit`.
fn mentioned_event_types(checkout: &Path, commit: &str, spec: &Spec) -> BTreeSet<String> {
    let types: BTreeSet<&str> = spec
        .events
        .values()
        .map(|e| e.event_type.as_str())
        .collect();
    let mut args = vec!["grep", "-I", "-o", "-h", "-F"];
    for event_type in &types {
        args.push("-e");
        args.push(event_type);
    }
    args.push(commit);
    git_ok(checkout, &args)
        .map(|out| out.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

pub fn plan(ctx: &Context) -> Result<Vec<Job>> {
    let heat = Heat::load(ctx.store)?;
    let areas: Vec<Area> = areas(ctx.spec)
        .into_iter()
        .filter(Area::has_schemas)
        .collect();
    let mut jobs = Vec::new();
    for implementation in &ctx.config.implementations {
        let checkout = ctx.store.path(&implementation.source.path);
        let Ok(commit) = head_commit(&checkout) else {
            continue;
        };
        let mentioned = mentioned_event_types(&checkout, &commit, ctx.spec);
        for area in areas.iter().filter(|a| relevant(implementation, a)) {
            let mut inputs = base_inputs(Profile::SpecDivergenceAudit, &ctx.model);
            inputs.extend(area_inputs(ctx.spec, area));
            inputs.insert("code".into(), commit.clone());
            let previous: Option<Support> = ctx
                .store
                .read_toml(&support_path(area, &implementation.id))?;
            let stale = staleness(
                previous.as_ref().and_then(|s| s.provenance.as_ref()),
                &inputs,
                &["code"],
                ctx.config.data.spec_audit_refresh_days,
            );
            let Some(new) = stale else {
                continue;
            };
            let event_mentions = area
                .events
                .iter()
                .filter(|name| mentioned.contains(&ctx.spec.events[*name].event_type))
                .count() as u32;
            jobs.push(Job {
                profile: Profile::SpecDivergenceAudit,
                tier: TIER,
                new,
                heat: heat.of_area(ctx.spec, area) * 10 + event_mentions,
                updated_at: String::new(),
                subject: Subject::AreaImplementation(area.clone(), implementation.id.clone()),
                inputs,
            });
        }
    }
    Ok(jobs)
}

pub fn run(ctx: &mut Context, job: &Job) -> Result<()> {
    let Subject::AreaImplementation(area, implementation_id) = &job.subject else {
        unreachable!("spec audits are about an area and an implementation")
    };
    let workspace = ctx.workspace(job)?;
    let schemas = prepare_area(ctx.spec, area, &workspace)?;
    let target = AuditTarget {
        implementation_id,
        support_path: support_path(area, implementation_id),
        id_prefix: format!("{}-", area.slug()),
        msc: None,
        area: Some(area.id.clone()),
        title: area.title.clone(),
        commit_subject: format!("spec-review/{}", area.id),
        prompt_values: vec![
            ("document".into(), area.document.clone()),
            ("schemas".into(), schemas),
        ],
        extra_mounts: vec![Mount {
            source: ctx.store.path(&ctx.config.spec.path),
            target: "/spec".into(),
            read_only: true,
        }],
    };
    let spec = ctx.spec;
    run_audit(ctx, job, &workspace, target, |item| {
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
}
