//! LLM jobs, run like a build system.
//!
//! Every derived file records the hashes of its inputs (the source text, the
//! base spec commit, the profile's prompt and the model) in its provenance.
//! A run works out which outputs are stale, queues them by priority (MSCs in
//! final comment period first, then active ones, then the long tail), and
//! works through the queue until it hits a budget, committing after each
//! job. Independent jobs run at the same time. Whatever is still stale is
//! simply picked up next run.

pub mod ambiguity;
pub mod anchors;
pub mod conversion;
pub mod correlation;
pub mod divergence;
pub mod spec_audit;
pub mod spec_review;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use serde::de::DeserializeOwned;

use crate::config::Config;
use crate::hashing::{days_since, hash_str, now_rfc3339};
use crate::model::{Failure, Failures, MscMeta, Provenance, PullState};
use crate::playpen::{AgentOutcome, Mount, Playpen};
use crate::proxy::Usage;
use crate::spec::Spec;
use crate::spec::areas::Area;
use crate::store::Store;

pub const FAILURES: &str = "state/failures.toml";

/// How often a running agent's LLM usage is logged.
const ROUND_UP_EVERY: Duration = Duration::from_secs(60);

/// Prepended to every profile's prompt.
const COMMON_PROMPT: &str = include_str!("../../prompts/common.md");

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Profile {
    SpecConversion,
    AmbiguityReview,
    DivergenceAudit,
    TicketCorrelation,
    AnchorRelocation,
    SpecAmbiguityReview,
    SpecDivergenceAudit,
}

impl Profile {
    pub fn name(self) -> &'static str {
        match self {
            Profile::SpecConversion => "spec-conversion",
            Profile::AmbiguityReview => "ambiguity-review",
            Profile::DivergenceAudit => "divergence-audit",
            Profile::TicketCorrelation => "ticket-correlation",
            Profile::AnchorRelocation => "anchor-relocation",
            Profile::SpecAmbiguityReview => "spec-ambiguity-review",
            Profile::SpecDivergenceAudit => "spec-divergence-audit",
        }
    }

    fn prompt(self) -> &'static str {
        match self {
            Profile::SpecConversion => include_str!("../../prompts/spec-conversion.md"),
            Profile::AmbiguityReview => include_str!("../../prompts/ambiguity-review.md"),
            Profile::DivergenceAudit => include_str!("../../prompts/divergence-audit.md"),
            Profile::TicketCorrelation => include_str!("../../prompts/ticket-correlation.md"),
            Profile::AnchorRelocation => include_str!("../../prompts/anchor-relocation.md"),
            Profile::SpecAmbiguityReview => include_str!("../../prompts/spec-ambiguity-review.md"),
            Profile::SpecDivergenceAudit => include_str!("../../prompts/spec-divergence-audit.md"),
        }
    }

    /// Changes whenever the prompt does, making its outputs stale.
    pub fn prompt_version(self) -> String {
        hash_str(&format!("{COMMON_PROMPT}\n{}", self.prompt()))
    }
}

#[derive(Debug, Clone)]
pub enum Subject {
    Msc(MscMeta),
    MscImplementation(MscMeta, String),
    /// Ticket files, by data repo path, correlated together.
    Tickets(Vec<String>),
    /// An anchored document, with the files holding its orphaned anchors.
    Document(String, Vec<String>),
    /// An area of the base spec.
    Area(Area),
    AreaImplementation(Area, String),
}

#[derive(Debug, Clone)]
pub struct Job {
    pub profile: Profile,
    pub subject: Subject,
    pub inputs: BTreeMap<String, String>,
    /// 0 is most urgent.
    pub tier: u8,
    /// Never run before (rather than out of date).
    pub new: bool,
    /// For ordering within a tier: how many open tickets concern the
    /// subject (hottest first)...
    pub heat: u32,
    /// ...then most recently updated first.
    pub updated_at: String,
}

impl Job {
    pub fn key(&self) -> String {
        match &self.subject {
            Subject::Msc(meta) => format!("msc/{}: {}", meta.number, self.profile.name()),
            Subject::MscImplementation(meta, implementation) => {
                format!(
                    "msc/{}: {implementation} {}",
                    meta.number,
                    self.profile.name()
                )
            }
            Subject::Tickets(rels) => {
                let first = rels
                    .first()
                    .map_or("tickets", |r| r.trim_end_matches(".toml"));
                match rels.len() {
                    0 | 1 => format!("{first}: {}", self.profile.name()),
                    n => format!("{first}+{}: {}", n - 1, self.profile.name()),
                }
            }
            Subject::Document(document, _) => format!("{document}: {}", self.profile.name()),
            Subject::Area(area) => format!("spec-review/{}: {}", area.id, self.profile.name()),
            Subject::AreaImplementation(area, implementation) => {
                format!(
                    "spec-review/{}: {implementation} {}",
                    area.id,
                    self.profile.name()
                )
            }
        }
    }

    pub fn inputs_hash(&self) -> String {
        hash_str(&format!("{:?}", self.inputs))
    }

    /// Which persistent agent memory the job uses: shared by every job of
    /// the same kind (and implementation, for audits).
    pub fn memory_scope(&self) -> Option<String> {
        match (&self.profile, &self.subject) {
            (Profile::SpecConversion, _) => Some("spec-conversion".to_owned()),
            (Profile::AmbiguityReview | Profile::SpecAmbiguityReview, _) => {
                Some("ambiguity-review".to_owned())
            }
            (
                Profile::DivergenceAudit | Profile::SpecDivergenceAudit,
                Subject::MscImplementation(_, implementation)
                | Subject::AreaImplementation(_, implementation),
            ) => Some(format!("divergence-audit/{implementation}")),
            (Profile::TicketCorrelation, _) => Some("ticket-correlation".to_owned()),
            _ => None,
        }
    }

    pub fn provenance(&self, model: &str) -> Provenance {
        Provenance {
            profile: self.profile.name().to_owned(),
            inputs: self.inputs.clone(),
            model: Some(model.to_owned()),
            generated_at: now_rfc3339(),
        }
    }
}

/// The data repo paths a job writes, or reads from jobs that write them:
/// jobs whose claims overlap don't run at the same time. Agent memory is
/// merged rather than claimed (see `memory::collect`).
pub fn claims(job: &Job, requires: &crate::stack::Requires) -> Vec<String> {
    match &job.subject {
        Subject::Msc(meta) => {
            let mut out = vec![crate::msc::dir(meta.number)];
            // A conversion's patch goes on top of those it builds on.
            if job.profile == Profile::SpecConversion {
                out.extend(
                    crate::stack::order(requires, meta.number)
                        .unwrap_or_default()
                        .into_iter()
                        .map(crate::msc::dir),
                );
            }
            out
        }
        // Inside the MSC's directory, so not alongside its conversion (whose
        // overlay audits read). Audits commit the implementation's whole
        // divergence directory.
        Subject::MscImplementation(meta, implementation) => vec![
            divergence::support_path(meta.number, implementation),
            format!("divergence/{implementation}"),
        ],
        Subject::Tickets(rels) => rels.clone(),
        Subject::Document(_, files) => files.clone(),
        Subject::Area(area) => vec![area.dir()],
        Subject::AreaImplementation(area, implementation) => vec![
            spec_audit::support_path(area, implementation),
            format!("divergence/{implementation}"),
        ],
    }
}

/// Whether two jobs' claims overlap: a path, or one inside the other.
pub fn conflicts(a: &[String], b: &[String]) -> bool {
    let within = |inner: &str, outer: &str| {
        inner
            .strip_prefix(outer)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    a.iter()
        .any(|x| b.iter().any(|y| within(x, y) || within(y, x)))
}

/// The inputs every profile shares.
pub fn base_inputs(profile: Profile, model: &str) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("prompt".to_owned(), profile.prompt_version()),
        ("model".to_owned(), model.to_owned()),
    ])
}

/// Whether an output with `previous` provenance is stale for `inputs`:
/// `Some(true)` if it was never made, `Some(false)` if out of date. Inputs
/// named in `soft` only count once the output is `refresh_days` old.
pub fn staleness(
    previous: Option<&Provenance>,
    inputs: &BTreeMap<String, String>,
    soft: &[&str],
    refresh_days: u32,
) -> Option<bool> {
    let Some(previous) = previous else {
        return Some(true);
    };
    let differs = |key: &String| previous.inputs.get(key) != inputs.get(key);
    let keys = inputs.keys().chain(previous.inputs.keys());
    let (soft_keys, hard_keys): (Vec<&String>, Vec<&String>) =
        keys.partition(|k| soft.contains(&k.as_str()));
    if hard_keys.into_iter().any(differs) {
        return Some(false);
    }
    if soft_keys.into_iter().any(differs)
        && days_since(&previous.generated_at).is_none_or(|d| d >= i64::from(refresh_days))
    {
        return Some(false);
    }
    None
}

/// Priority tier for an MSC: final comment period, then open, then the rest.
pub fn msc_tier(config: &Config, meta: &MscMeta) -> u8 {
    if meta
        .labels
        .iter()
        .any(|l| config.mscs.fcp_labels.contains(l))
    {
        0
    } else if meta.state == PullState::Open {
        1
    } else {
        2
    }
}

#[derive(Clone)]
pub struct Context<'a> {
    pub config: &'a Config,
    pub store: &'a Store,
    pub spec: &'a Spec,
    pub spec_commit: String,
    pub playpen: &'a Playpen,
    /// LLM usage this run, as the proxy counts it.
    pub usage: &'a Usage,
    /// Where job workspaces are made. Must be bind-mountable (see
    /// `MSD_HOST_PATH_MAP`).
    pub scratch: PathBuf,
    pub model: String,
    /// The agent memory the running job was seeded with, if any.
    pub seeded: RefCell<Option<crate::memory::Seeded>>,
}

impl Context<'_> {
    /// A fresh, empty workspace for `job`. Old ones are removed where
    /// possible; files the playpen made may not be ours to remove when not
    /// running as root, hence the unique name.
    pub fn workspace(&self, job: &Job) -> Result<PathBuf> {
        let slug: String = job
            .key()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        for name in std::fs::read_dir(&self.scratch)?.flatten() {
            if name.file_name().to_string_lossy().starts_with(&slug) {
                let _ = std::fs::remove_dir_all(name.path());
            }
        }
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis();
        let dir = self.scratch.join(format!("{slug}-{unique}"));
        std::fs::create_dir_all(dir.join("out"))?;
        Ok(dir)
    }

    /// Renders the profile's prompt with `{{name}}` placeholders filled in.
    pub fn prompt(&self, profile: Profile, values: &[(&str, &str)]) -> String {
        let mut prompt = format!("{COMMON_PROMPT}\n{}", profile.prompt());
        for (name, value) in values {
            prompt = prompt.replace(&format!("{{{{{name}}}}}"), value);
        }
        prompt
    }

    /// Runs the agent, then validates its output, going back to it with the
    /// problems found (continuing its session) until it passes or we give up.
    pub fn run_agent<T>(
        &self,
        job: &Job,
        workspace: &Path,
        mounts: &[Mount],
        prompt: &str,
        mut validate: impl FnMut() -> Result<T, Vec<String>>,
    ) -> Result<T> {
        let key = job.key();
        if let Some(scope) = job.memory_scope() {
            let notes = crate::memory::seed(self.store, &scope, workspace)?;
            // Kept (and committed by `run`) only once the job succeeds.
            *self.seeded.borrow_mut() = Some(crate::memory::Seeded {
                scope,
                workspace: workspace.to_owned(),
                notes,
            });
        }
        let outcome = self.call_agent(&key, workspace, mounts, prompt, false)?;
        if !outcome.success {
            bail!(
                "agent failed: {}",
                crate::http::truncate(&outcome.result, 2000)
            );
        }
        let mut attempt = 0;
        loop {
            match validate() {
                Ok(value) => return Ok(value),
                Err(problems) if attempt >= self.config.playpen.max_fix_attempts => {
                    bail!(
                        "output still invalid after {attempt} fix-up(s):\n- {}",
                        problems.join("\n- ")
                    );
                }
                Err(problems) => {
                    attempt += 1;
                    log::info!("{key}: fix-up {attempt}: {} problem(s)", problems.len());
                    let fix = format!(
                        "Your output failed validation. Fix these problems, changing nothing else, \
                         then finish:\n\n- {}\n",
                        problems.join("\n- ")
                    );
                    let outcome = self.call_agent(&key, workspace, mounts, &fix, true)?;
                    if !outcome.success {
                        bail!(
                            "agent failed during fix-up: {}",
                            crate::http::truncate(&outcome.result, 2000)
                        );
                    }
                }
            }
        }
    }

    /// Runs the agent once, rounding up its LLM usage every minute and when
    /// it ends.
    fn call_agent(
        &self,
        key: &str,
        workspace: &Path,
        mounts: &[Mount],
        prompt: &str,
        continue_session: bool,
    ) -> Result<AgentOutcome> {
        let usage = self.usage;
        let start = usage.tally();
        let round_up = |state: &str| {
            log::info!("{key}: agent {state}: {}", usage.tally().since(&start));
        };
        let (done, finished) = mpsc::channel::<()>();
        let outcome = std::thread::scope(|scope| {
            let round_up = &round_up;
            scope.spawn(move || {
                while finished.recv_timeout(ROUND_UP_EVERY) == Err(RecvTimeoutError::Timeout) {
                    round_up("so far");
                }
            });
            let outcome = self
                .playpen
                .run_agent(key, workspace, mounts, prompt, continue_session);
            drop(done);
            outcome
        });
        round_up("done");
        outcome
    }
}

/// Reads and strictly parses a TOML file the agent wrote.
pub fn read_agent_toml<T: DeserializeOwned>(path: &Path) -> Result<T, Vec<String>> {
    // As the agent sees it: outputs are always in the workspace's `out/`.
    let shown = format!(
        "{}/out/{}",
        crate::playpen::WORKSPACE,
        path.file_name().unwrap_or_default().to_string_lossy()
    );
    let text =
        std::fs::read_to_string(path).map_err(|e| vec![format!("could not read {shown}: {e}")])?;
    toml::from_str(&text).map_err(|e| vec![format!("{shown} is not valid: {e}")])
}

/// A stable slug: lowercase letters, digits and hyphens.
pub fn is_slug(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 160
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Every stale job, most urgent first.
pub fn plan(ctx: &Context) -> Result<Vec<Job>> {
    let mut jobs = Vec::new();
    jobs.extend(conversion::plan(ctx)?);
    jobs.extend(ambiguity::plan(ctx)?);
    jobs.extend(divergence::plan(ctx)?);
    jobs.extend(correlation::plan(ctx)?);
    jobs.extend(anchors::plan(ctx)?);
    jobs.extend(spec_review::plan(ctx)?);
    jobs.extend(spec_audit::plan(ctx)?);
    jobs.sort_by(|a, b| {
        (a.tier, !a.new, a.profile)
            .cmp(&(b.tier, !b.new, b.profile))
            .then_with(|| b.heat.cmp(&a.heat))
            .then_with(|| b.updated_at.cmp(&a.updated_at))
    });
    reserve(
        &mut jobs,
        Profile::TicketCorrelation,
        ctx.config.budget.ticket_correlations,
    );
    Ok(jobs)
}

/// Moves the first `share` jobs of `profile` to the front of the queue, so
/// that a backlog low in the priority order still gets some of each run.
fn reserve(jobs: &mut Vec<Job>, profile: Profile, share: u32) {
    let mut taken = 0;
    let (mut front, back): (Vec<Job>, Vec<Job>) =
        std::mem::take(jobs).into_iter().partition(|job| {
            let take = job.profile == profile && taken < share;
            taken += u32::from(take);
            take
        });
    front.extend(back);
    *jobs = front;
}

fn run_job(ctx: &mut Context, job: &Job) -> Result<()> {
    match job.profile {
        Profile::SpecConversion => conversion::run(ctx, job),
        Profile::AmbiguityReview => ambiguity::run(ctx, job),
        Profile::DivergenceAudit => divergence::run(ctx, job),
        Profile::TicketCorrelation => correlation::run(ctx, job),
        Profile::AnchorRelocation => anchors::run(ctx, job),
        Profile::SpecAmbiguityReview => spec_review::run(ctx, job),
        Profile::SpecDivergenceAudit => spec_audit::run(ctx, job),
    }
}

/// The most jobs of `profile` a run may do, if it is capped: reviewing the
/// whole base spec is a long backlog that mustn't crowd out MSC work.
fn profile_cap(config: &Config, profile: Profile) -> Option<u32> {
    match profile {
        Profile::SpecAmbiguityReview => Some(config.budget.max_spec_reviews),
        Profile::SpecDivergenceAudit => Some(config.budget.max_spec_audits),
        _ => None,
    }
}

/// Works through the queue until it is empty or a budget is spent, running
/// up to `parallel_jobs` jobs at a time: the most urgent that don't conflict
/// with those already running (see `claims`). Once a budget is spent, no
/// more jobs start, but running ones finish.
pub fn run(ctx: &Context) -> Result<()> {
    let started = Instant::now();
    let wall = Duration::from_secs(ctx.config.budget.max_wall_minutes * 60);
    let parallel = ctx.config.budget.parallel_jobs.max(1) as usize;
    let jobs = plan(ctx)?;
    log::info!(
        "{} stale job(s) queued; running up to {parallel} at a time",
        jobs.len()
    );
    let requires = crate::stack::load(ctx.store)?;
    let mut failures: Failures = ctx.store.read_toml(FAILURES)?.unwrap_or_default();
    if forget_unplanned(&mut failures, &jobs) {
        ctx.store.write_toml(FAILURES, &failures)?;
        ctx.store.commit(
            &[FAILURES],
            "state: forget failures of jobs no longer planned",
        )?;
    }
    let mut done = 0;
    let mut done_by_profile: BTreeMap<Profile, u32> = BTreeMap::new();
    let mut queue: Vec<usize> = (0..jobs.len()).collect();
    // Running jobs' claims, by index in `jobs`.
    let mut running: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    let mut stopped = false;
    let (finish, finished) = mpsc::channel::<(usize, Result<()>)>();

    std::thread::scope(|scope| -> Result<()> {
        loop {
            while !stopped && running.len() < parallel {
                if done >= ctx.config.budget.max_jobs {
                    log::info!("job budget spent");
                    stopped = true;
                } else if started.elapsed() >= wall {
                    log::info!("wall-clock budget spent");
                    stopped = true;
                } else if let Some(reason) = ctx.usage.exhaustion() {
                    log::info!("LLM {reason}");
                    stopped = true;
                }
                if stopped {
                    break;
                }
                let mut picked = None;
                let mut position = 0;
                while position < queue.len() {
                    let index = queue[position];
                    let job = &jobs[index];
                    let profile_done = done_by_profile.get(&job.profile).copied().unwrap_or(0);
                    if profile_cap(ctx.config, job.profile).is_some_and(|cap| profile_done >= cap) {
                        queue.remove(position);
                        continue;
                    }
                    let key = job.key();
                    if let Some(failure) = failures.job.get(&key)
                        && failure.inputs_hash == job.inputs_hash()
                        && failure.count >= ctx.config.budget.max_failures
                    {
                        log::debug!("{key}: skipped after {} failures", failure.count);
                        queue.remove(position);
                        continue;
                    }
                    let claimed = claims(job, &requires);
                    if running.values().any(|other| conflicts(other, &claimed)) {
                        position += 1;
                        continue;
                    }
                    queue.remove(position);
                    picked = Some((index, claimed));
                    break;
                }
                // Whatever is left waits for a running job to finish.
                let Some((index, claimed)) = picked else {
                    break;
                };
                let job = &jobs[index];
                log::info!("{}: running", job.key());
                done += 1;
                *done_by_profile.entry(job.profile).or_default() += 1;
                running.insert(index, claimed);
                let finish = finish.clone();
                let mut worker = ctx.clone();
                scope.spawn(move || {
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        run_job(&mut worker, job)?;
                        if let Some(seeded) = worker.seeded.take() {
                            crate::memory::keep(worker.store, &seeded, &job.key())?;
                        }
                        Ok(())
                    }))
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("the job panicked")));
                    let _ = finish.send((index, result));
                });
            }
            if running.is_empty() {
                break;
            }
            let (index, result) = finished.recv().expect("the run loop holds a sender");
            running.remove(&index);
            let job = &jobs[index];
            let key = job.key();
            match result {
                Ok(()) => {
                    if failures.job.remove(&key).is_some() {
                        ctx.store.write_toml(FAILURES, &failures)?;
                        ctx.store
                            .commit(&[FAILURES], &format!("state: clear failures of {key}"))?;
                    }
                }
                Err(e) => {
                    log::error!("{key}: {e:#}");
                    let inputs_hash = job.inputs_hash();
                    let failure = failures.job.entry(key.clone()).or_insert(Failure {
                        inputs_hash: inputs_hash.clone(),
                        count: 0,
                        last_error: String::new(),
                    });
                    if failure.inputs_hash != inputs_hash {
                        failure.inputs_hash = inputs_hash;
                        failure.count = 0;
                    }
                    failure.count += 1;
                    failure.last_error = crate::http::truncate(&format!("{e:#}"), 1000);
                    ctx.store.write_toml(FAILURES, &failures)?;
                    ctx.store
                        .commit(&[FAILURES], &format!("state: record failure of {key}"))?;
                }
            }
        }
        Ok(())
    })?;
    log::info!(
        "ran {done} job(s); {} left for next time",
        jobs.len().saturating_sub(done as usize)
    );
    Ok(())
}

/// Forgets the failures of jobs that aren't planned any more: their subject
/// is gone, they were redone some other way, or, for ticket batches, their
/// tickets are batched differently now. Returns whether any were forgotten.
fn forget_unplanned(failures: &mut Failures, jobs: &[Job]) -> bool {
    let planned: std::collections::BTreeSet<String> = jobs.iter().map(Job::key).collect();
    let before = failures.job.len();
    failures.job.retain(|key, _| planned.contains(key));
    failures.job.len() != before
}

/// The MSC's text, which every MSC profile needs.
pub fn msc_text(store: &Store, meta: &MscMeta) -> Result<String> {
    store
        .read_text(&crate::msc::text_path(meta.number))?
        .with_context(|| format!("msc/{} has no text", meta.number))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provenance(inputs: &[(&str, &str)], generated_at: &str) -> Provenance {
        Provenance {
            profile: "p".into(),
            inputs: inputs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            model: None,
            generated_at: generated_at.into(),
        }
    }

    fn inputs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn staleness_rules() {
        let now = now_rfc3339();
        let current = inputs(&[("text", "a"), ("code", "1")]);
        assert_eq!(staleness(None, &current, &[], 30), Some(true));
        assert_eq!(
            staleness(
                Some(&provenance(&[("text", "a"), ("code", "1")], &now)),
                &current,
                &[],
                30
            ),
            None
        );
        assert_eq!(
            staleness(
                Some(&provenance(&[("text", "b"), ("code", "1")], &now)),
                &current,
                &[],
                30
            ),
            Some(false)
        );
        // Soft inputs wait for the refresh interval.
        let changed_code = provenance(&[("text", "a"), ("code", "0")], &now);
        assert_eq!(
            staleness(Some(&changed_code), &current, &["code"], 30),
            None
        );
        let old = provenance(&[("text", "a"), ("code", "0")], "2020-01-01T00:00:00Z");
        assert_eq!(staleness(Some(&old), &current, &["code"], 30), Some(false));
        // A new input counts as a change.
        assert_eq!(
            staleness(Some(&provenance(&[("text", "a")], &now)), &current, &[], 30),
            Some(false)
        );
    }

    fn meta(number: u32) -> MscMeta {
        MscMeta {
            number,
            title: String::new(),
            url: String::new(),
            author: String::new(),
            state: PullState::Open,
            labels: Vec::new(),
            created_at: String::new(),
            updated_at: String::new(),
            pull_request: number,
            head_commit: None,
            proposal_path: None,
            text_hash: None,
            included: true,
            exclusion_reason: None,
        }
    }

    fn job(profile: Profile, subject: Subject) -> Job {
        Job {
            profile,
            subject,
            inputs: BTreeMap::new(),
            tier: 0,
            new: true,
            heat: 0,
            updated_at: String::new(),
        }
    }

    fn clash(a: &Job, b: &Job, requires: &crate::stack::Requires) -> bool {
        conflicts(&claims(a, requires), &claims(b, requires))
    }

    #[test]
    fn claimed_paths_conflict_by_whole_components() {
        let claim = |paths: &[&str]| paths.iter().map(|p| p.to_string()).collect::<Vec<_>>();
        assert!(conflicts(&claim(&["msc/1"]), &claim(&["msc/1"])));
        assert!(conflicts(
            &claim(&["msc/1"]),
            &claim(&["msc/1/ambiguities.toml"])
        ));
        assert!(conflicts(
            &claim(&["msc/1/x", "b"]),
            &claim(&["a", "msc/1"])
        ));
        assert!(!conflicts(&claim(&["msc/1"]), &claim(&["msc/12"])));
        assert!(!conflicts(&claim(&[]), &claim(&["msc/1"])));
    }

    #[test]
    fn jobs_on_different_subjects_run_together() {
        let requires = crate::stack::Requires::new();
        let convert = |n| job(Profile::SpecConversion, Subject::Msc(meta(n)));
        let review = |n| job(Profile::AmbiguityReview, Subject::Msc(meta(n)));
        let audit = |n, i: &str| {
            job(
                Profile::DivergenceAudit,
                Subject::MscImplementation(meta(n), i.into()),
            )
        };
        let ticket = |rel: &str| {
            job(
                Profile::TicketCorrelation,
                Subject::Tickets(vec![rel.into()]),
            )
        };

        // Different MSCs, even with the same memory scope.
        assert!(!clash(&review(1), &convert(2), &requires));
        assert!(!clash(&review(1), &review(2), &requires));
        assert!(!clash(&convert(1), &convert(2), &requires));
        assert!(!clash(
            &audit(1, "synapse"),
            &audit(2, "matrix-js-sdk"),
            &requires
        ));
        assert!(!clash(
            &ticket("tickets/a/1.toml"),
            &ticket("tickets/a/2.toml"),
            &requires
        ));
        // Different implementations on the same MSC.
        assert!(!clash(
            &audit(1, "synapse"),
            &audit(1, "matrix-js-sdk"),
            &requires
        ));
        // The same MSC.
        assert!(clash(&review(1), &convert(1), &requires));
        assert!(clash(&audit(1, "synapse"), &convert(1), &requires));
        // The same implementation's divergences.
        assert!(clash(&audit(1, "synapse"), &audit(2, "synapse"), &requires));
    }

    #[test]
    fn conversions_claim_what_they_build_on() {
        let requires = crate::stack::Requires::from([(2, vec![1]), (1, vec![]), (3, vec![])]);
        let review = |n| job(Profile::AmbiguityReview, Subject::Msc(meta(n)));
        let convert2 = job(Profile::SpecConversion, Subject::Msc(meta(2)));
        assert!(clash(&convert2, &review(1), &requires));
        assert!(!clash(&convert2, &review(3), &requires));
    }

    #[test]
    fn anchor_relocation_claims_the_files_it_rewrites() {
        let requires = crate::stack::Requires::new();
        let relocate = job(
            Profile::AnchorRelocation,
            Subject::Document(
                "msc/1/text.md".into(),
                vec![
                    "msc/1/ambiguities.toml".into(),
                    "divergence/synapse/x.toml".into(),
                ],
            ),
        );
        let review = |n| job(Profile::AmbiguityReview, Subject::Msc(meta(n)));
        let audit = job(
            Profile::DivergenceAudit,
            Subject::MscImplementation(meta(5), "synapse".into()),
        );
        assert!(clash(&relocate, &review(1), &requires));
        assert!(clash(&relocate, &audit, &requires));
        assert!(!clash(&relocate, &review(2), &requires));
    }

    #[test]
    fn reserved_jobs_go_first_and_the_rest_keep_their_place() {
        let convert = |n| job(Profile::SpecConversion, Subject::Msc(meta(n)));
        let ticket = |rel: &str| {
            job(
                Profile::TicketCorrelation,
                Subject::Tickets(vec![rel.into()]),
            )
        };
        let queue = || {
            vec![
                convert(1),
                ticket("tickets/a/1.toml"),
                convert(2),
                ticket("tickets/a/2.toml"),
                ticket("tickets/a/3.toml"),
            ]
        };
        let keys = |jobs: &[Job]| jobs.iter().map(Job::key).collect::<Vec<_>>();

        let mut jobs = queue();
        reserve(&mut jobs, Profile::TicketCorrelation, 2);
        assert_eq!(
            keys(&jobs),
            [
                "tickets/a/1: ticket-correlation",
                "tickets/a/2: ticket-correlation",
                "msc/1: spec-conversion",
                "msc/2: spec-conversion",
                "tickets/a/3: ticket-correlation",
            ]
        );

        let mut jobs = queue();
        reserve(&mut jobs, Profile::TicketCorrelation, 0);
        assert_eq!(keys(&jobs), keys(&queue()));
    }

    #[test]
    fn ticket_batches_are_named_after_their_first_ticket() {
        let batch = |rels: &[&str]| {
            job(
                Profile::TicketCorrelation,
                Subject::Tickets(rels.iter().map(|r| r.to_string()).collect()),
            )
        };
        assert_eq!(
            batch(&["tickets/a/1.toml"]).key(),
            "tickets/a/1: ticket-correlation"
        );
        assert_eq!(
            batch(&["tickets/a/3.toml", "tickets/a/1.toml", "tickets/b/2.toml"]).key(),
            "tickets/a/3+2: ticket-correlation"
        );
        let requires = crate::stack::Requires::new();
        assert!(clash(
            &batch(&["tickets/a/3.toml", "tickets/a/1.toml"]),
            &batch(&["tickets/a/1.toml"]),
            &requires
        ));
    }

    #[test]
    fn forgets_failures_of_jobs_no_longer_planned() {
        let failure = || Failure {
            inputs_hash: String::new(),
            count: 1,
            last_error: String::new(),
        };
        let mut failures = Failures::default();
        failures
            .job
            .insert("msc/1: spec-conversion".into(), failure());
        failures
            .job
            .insert("tickets/a/1+7: ticket-correlation".into(), failure());
        let jobs = [job(Profile::SpecConversion, Subject::Msc(meta(1)))];

        assert!(forget_unplanned(&mut failures, &jobs));
        assert_eq!(
            failures.job.keys().collect::<Vec<_>>(),
            ["msc/1: spec-conversion"]
        );
        assert!(!forget_unplanned(&mut failures, &jobs));
    }

    #[test]
    fn slugs() {
        assert!(is_slug("missing-max-length-2"));
        assert!(!is_slug("Missing"));
        assert!(!is_slug(""));
        assert!(!is_slug("a/b"));
    }
}
