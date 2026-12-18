//! `gaps.toml`: one structured list of the work still to do — unconverted
//! MSCs, missing reviews, failing jobs, orphaned anchors — so that there's a
//! list to work through.

use anyhow::Result;

use crate::config::{Config, RepoRef};
use crate::git::head_commit;
use crate::jobs::FAILURES;
use crate::jobs::divergence::{mentioned_mscs, support_path};
use crate::jobs::spec_audit;
use crate::model::{Conversion, Cursors, Failures, Gap, Gaps, Progress, PullState, Ticket};
use crate::msc;
use crate::msc::CURSORS;
use crate::overlay::conversion_path;
use crate::reanchor::{anchored_files, for_each_anchor};
use crate::spec::Spec;
use crate::stack;
use crate::store::Store;

pub const PATH: &str = "gaps.toml";

pub fn refresh(store: &mut Store, config: &Config, spec: &Spec, spec_commit: &str) -> Result<()> {
    let mut progress = Vec::new();
    let mut gaps = Vec::new();
    let mut gap = |subject: String, kind: &str, detail: String| {
        gaps.push(Gap {
            subject,
            kind: kind.to_owned(),
            detail,
        })
    };

    let requires = stack::load(store)?;
    let current = stack::current(store, &requires, spec_commit)?;
    let included = msc::included(store)?;
    let (mut with_text, mut converted, mut reviewed) = (0, 0, 0);
    for meta in &included {
        let subject = msc::dir(meta.number);
        // Without a proposal file there is nothing to work on.
        if meta.text_hash.is_none() {
            continue;
        }
        with_text += 1;
        match store.read_toml::<Conversion>(&conversion_path(meta.number))? {
            None => gap(
                subject.clone(),
                "not-converted",
                "no spec conversion yet".into(),
            ),
            Some(conversion) => {
                let waiting: Vec<String> = stack::order(&requires, meta.number)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|r| !current.contains_key(r))
                    .map(|r| format!("MSC{r}"))
                    .collect();
                if conversion.blocked {
                    gap(
                        subject.clone(),
                        "conversion-blocked",
                        format!(
                            "builds on {}; waiting for {}",
                            requires[&meta.number]
                                .iter()
                                .map(|r| format!("MSC{r}"))
                                .collect::<Vec<_>>()
                                .join(", "),
                            if waiting.is_empty() {
                                "the next run".to_owned()
                            } else {
                                waiting.join(", ")
                            }
                        ),
                    );
                } else if !waiting.is_empty() {
                    gap(
                        subject.clone(),
                        "conversion-outdated",
                        format!("waiting for {} to be converted", waiting.join(", ")),
                    );
                } else if conversion.base_commit != spec_commit {
                    gap(
                        subject.clone(),
                        "conversion-outdated",
                        format!(
                            "patch is against {} and needs redoing",
                            &conversion.base_commit[..12]
                        ),
                    );
                } else {
                    converted += 1;
                }
            }
        }
        if store.exists(&crate::jobs::ambiguity::path(meta.number)) {
            reviewed += 1;
        } else {
            gap(
                subject.clone(),
                "not-reviewed",
                "no ambiguity review yet".into(),
            );
        }
    }
    progress.push(progress_of("conversion", None, converted, with_text));
    progress.push(progress_of("msc-review", None, reviewed, with_text));

    // Implementations are only audited against the MSCs their code mentions.
    for implementation in &config.implementations {
        let checkout = store.path(&implementation.source.path);
        let Ok(commit) = head_commit(&checkout) else {
            continue;
        };
        let mentioned = mentioned_mscs(&checkout, &commit);
        let (mut audited, mut auditable) = (0, 0);
        for meta in included
            .iter()
            .filter(|m| m.text_hash.is_some() && mentioned.contains(&m.number))
        {
            auditable += 1;
            let support = support_path(meta.number, &implementation.id);
            if store.exists(&support) {
                audited += 1;
            } else {
                gap(
                    support.trim_end_matches(".toml").to_owned(),
                    "msc-not-audited",
                    format!("{} mentions it; not audited yet", implementation.name),
                );
            }
        }
        progress.push(progress_of(
            "msc-audit",
            Some(&implementation.id),
            audited,
            auditable,
        ));
    }

    // The base spec, in aggregate.
    let areas = crate::spec::areas::areas(spec);
    let unreviewed = areas
        .iter()
        .filter(|a| !store.exists(&crate::jobs::spec_review::path(a)))
        .count();
    progress.push(progress_of(
        "area-review",
        None,
        areas.len() - unreviewed,
        areas.len(),
    ));
    if unreviewed > 0 {
        gap(
            "spec-review".into(),
            "areas-not-reviewed",
            format!(
                "{unreviewed} of {} spec areas have no ambiguity review yet",
                areas.len()
            ),
        );
    }
    for implementation in &config.implementations {
        let auditable: Vec<_> = areas
            .iter()
            .filter(|a| a.has_schemas() && spec_audit::relevant(implementation, a))
            .collect();
        let audited = auditable
            .iter()
            .filter(|a| store.exists(&spec_audit::support_path(a, &implementation.id)))
            .count();
        progress.push(progress_of(
            "area-audit",
            Some(&implementation.id),
            audited,
            auditable.len(),
        ));
        if audited < auditable.len() {
            gap(
                format!("spec-review/*/support/{}", implementation.id),
                "areas-not-audited",
                format!("{audited} of {} spec areas audited", auditable.len()),
            );
        }
    }

    let cursors: Cursors = store.read_toml(CURSORS)?.unwrap_or_default();
    let mut tickets = Vec::new();
    for rel in anchored_files(store)? {
        if rel.starts_with("tickets/")
            && let Some(ticket) = store.read_toml::<Ticket>(&rel)?
        {
            tickets.push((rel, ticket));
        }
    }
    let tickets = ticket_gaps(&crate::tickets::repositories(config), &cursors, &tickets);
    progress.extend(tickets.progress);
    for g in tickets.gap {
        gap(g.subject, &g.kind, g.detail);
    }

    let failures: Failures = store.read_toml(FAILURES)?.unwrap_or_default();
    for (job, failure) in failures.job {
        gap(
            job,
            "job-failing",
            format!("{} failure(s): {}", failure.count, failure.last_error),
        );
    }

    let (mut placed, mut anchors) = (0, 0);
    for rel in anchored_files(store)? {
        let (mut orphans, mut here) = (0, 0);
        for_each_anchor(store, &rel, |anchor| {
            orphans += usize::from(anchor.orphaned);
            here += 1;
            false
        })?;
        anchors += here;
        placed += here - orphans;
        if orphans > 0 {
            gap(
                rel,
                "orphaned-anchors",
                format!("{orphans} anchor(s) no longer found in their text"),
            );
        }
    }

    progress.push(progress_of("anchor-placement", None, placed, anchors));

    gaps.sort();
    store.write_toml(
        PATH,
        &Gaps {
            progress,
            gap: gaps,
        },
    )?;
    store.commit(&[PATH], "gaps: refresh")?;
    Ok(())
}

/// Repositories whose tickets are still being fetched, and how many open
/// tickets that mention something are yet to be correlated, by repository.
fn ticket_gaps(repos: &[RepoRef], cursors: &Cursors, tickets: &[(String, Ticket)]) -> Gaps {
    let mut gaps = Vec::new();
    let (mut fetched, mut correlated, mut candidates_total) = (0, 0, 0);
    for repo in repos {
        let key = repo.storage_key();
        let subject = format!("tickets/{key}");
        let cursor = cursors.repository.get(&key);
        // A listing that reached the end keeps its first page's ETag.
        if cursor.is_some_and(|c| c.etag.is_some()) {
            fetched += 1;
        } else {
            let detail = match cursor.and_then(|c| c.issues_since.as_deref()) {
                Some(since) => format!("fetched up to {} so far", since.get(..10).unwrap_or(since)),
                None => "not fetched yet".to_owned(),
            };
            gaps.push(Gap {
                subject: subject.clone(),
                kind: "tickets-not-fetched".into(),
                detail,
            });
        }
        let prefix = format!("{subject}/");
        let candidates: Vec<&Ticket> = tickets
            .iter()
            .filter(|(rel, t)| {
                rel.starts_with(&prefix) && t.state == PullState::Open && !t.mentions.is_empty()
            })
            .map(|(_, t)| t)
            .collect();
        let waiting = candidates
            .iter()
            .filter(|t| t.correlation.is_none())
            .count();
        correlated += candidates.len() - waiting;
        candidates_total += candidates.len();
        if waiting > 0 {
            gaps.push(Gap {
                subject,
                kind: "tickets-not-correlated".into(),
                detail: format!(
                    "{waiting} of {} open issues mentioning an MSC, endpoint or event not \
                     correlated yet",
                    candidates.len()
                ),
            });
        }
    }
    gaps.sort();
    Gaps {
        progress: vec![
            progress_of("ticket-fetch", None, fetched, repos.len()),
            progress_of("ticket-correlation", None, correlated, candidates_total),
        ],
        gap: gaps,
    }
}

fn progress_of(kind: &str, implementation: Option<&str>, done: usize, total: usize) -> Progress {
    Progress {
        kind: kind.to_owned(),
        implementation: implementation.map(str::to_owned),
        done: done.try_into().unwrap_or(u32::MAX),
        total: total.try_into().unwrap_or(u32::MAX),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ForgeKind;
    use crate::model::{
        Correlation, Cursors, Mentions, Provenance, PullState, RepositoryCursor, Ticket,
    };

    fn repo(slug: &str) -> RepoRef {
        RepoRef {
            forge: ForgeKind::Github,
            slug: slug.into(),
        }
    }

    fn ticket(
        slug: &str,
        number: u64,
        state: PullState,
        mscs: &[u32],
        correlated: bool,
    ) -> (String, Ticket) {
        let repo = repo(slug);
        let ticket = Ticket {
            repository: slug.into(),
            number,
            title: String::new(),
            url: String::new(),
            state,
            labels: Vec::new(),
            author: String::new(),
            created_at: String::new(),
            updated_at: String::new(),
            body: String::new(),
            mentions: Mentions {
                mscs: mscs.to_vec(),
                ..Mentions::default()
            },
            correlation: correlated.then(|| Correlation {
                provenance: Provenance {
                    profile: "ticket-correlation".into(),
                    inputs: Default::default(),
                    model: None,
                    generated_at: String::new(),
                },
                relevant: false,
                summary: String::new(),
                link: Vec::new(),
            }),
        };
        (crate::tickets::path(&repo, number), ticket)
    }

    #[test]
    fn repositories_still_being_fetched_are_gaps() {
        let repos = [repo("a/done"), repo("a/partway"), repo("a/new")];
        let mut cursors = Cursors::default();
        cursors.repository.insert(
            "github/a/done".into(),
            RepositoryCursor {
                issues_since: Some("2026-12-18T00:00:00Z".into()),
                etag: Some("W/\"x\"".into()),
            },
        );
        // A listing cut short by the page limit keeps no ETag.
        cursors.repository.insert(
            "github/a/partway".into(),
            RepositoryCursor {
                issues_since: Some("2023-12-18T06:27:38Z".into()),
                etag: None,
            },
        );
        assert_eq!(
            ticket_gaps(&repos, &cursors, &[]).gap,
            [
                Gap {
                    subject: "tickets/github/a/new".into(),
                    kind: "tickets-not-fetched".into(),
                    detail: "not fetched yet".into(),
                },
                Gap {
                    subject: "tickets/github/a/partway".into(),
                    kind: "tickets-not-fetched".into(),
                    detail: "fetched up to 2023-12-18 so far".into(),
                },
            ]
        );
    }

    #[test]
    fn open_tickets_that_mention_something_await_correlation() {
        let repos = [repo("a/b"), repo("a/c")];
        let mut cursors = Cursors::default();
        for key in ["github/a/b", "github/a/c"] {
            cursors.repository.insert(
                key.into(),
                RepositoryCursor {
                    issues_since: Some("2026-12-18T00:00:00Z".into()),
                    etag: Some("W/\"x\"".into()),
                },
            );
        }
        let tickets = [
            ticket("a/b", 1, PullState::Open, &[1234], false),
            ticket("a/b", 2, PullState::Open, &[1234], false),
            ticket("a/b", 3, PullState::Open, &[1234], true),
            // Neither of these is ever correlated.
            ticket("a/b", 4, PullState::Open, &[], false),
            ticket("a/b", 5, PullState::Closed, &[1234], false),
            ticket("a/c", 1, PullState::Open, &[1234], true),
        ];
        assert_eq!(
            ticket_gaps(&repos, &cursors, &tickets).gap,
            [Gap {
                subject: "tickets/github/a/b".into(),
                kind: "tickets-not-correlated".into(),
                detail:
                    "2 of 3 open issues mentioning an MSC, endpoint or event not correlated yet"
                        .into(),
            }]
        );
    }

    #[test]
    fn ticket_progress_counts_fetched_repositories_and_correlated_issues() {
        let repos = [repo("a/b"), repo("a/c")];
        let mut cursors = Cursors::default();
        cursors.repository.insert(
            "github/a/b".into(),
            RepositoryCursor {
                issues_since: Some("2026-12-18T00:00:00Z".into()),
                etag: Some("W/\"x\"".into()),
            },
        );
        let tickets = [
            ticket("a/b", 1, PullState::Open, &[1234], false),
            ticket("a/b", 2, PullState::Open, &[1234], true),
            ticket("a/b", 3, PullState::Open, &[], false),
            ticket("a/c", 1, PullState::Open, &[1234], true),
            ticket("a/c", 2, PullState::Closed, &[1234], false),
        ];
        assert_eq!(
            ticket_gaps(&repos, &cursors, &tickets).progress,
            [
                Progress {
                    kind: "ticket-fetch".into(),
                    implementation: None,
                    done: 1,
                    total: 2,
                },
                Progress {
                    kind: "ticket-correlation".into(),
                    implementation: None,
                    done: 2,
                    total: 3,
                },
            ]
        );
    }
}
