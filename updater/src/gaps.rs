//! `gaps.toml`: one structured list of everything still missing or uncertain
//! — unconverted MSCs, open ambiguities, failing jobs, orphaned anchors —
//! so that there's a list to work through.

use anyhow::Result;

use crate::config::Config;
use crate::git::head_commit;
use crate::jobs::FAILURES;
use crate::jobs::divergence::{mentioned_mscs, support_path};
use crate::model::{Ambiguities, Conversion, Failures, Gap, Gaps};
use crate::msc;
use crate::overlay::conversion_path;
use crate::reanchor::{anchored_files, for_each_anchor};
use crate::spec::Spec;
use crate::stack;
use crate::store::Store;

pub const PATH: &str = "gaps.toml";

pub fn refresh(store: &mut Store, config: &Config, spec: &Spec, spec_commit: &str) -> Result<()> {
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
    for meta in &included {
        let subject = msc::dir(meta.number);
        if meta.text_hash.is_none() {
            gap(
                subject.clone(),
                "no-proposal-text",
                "no proposal file found in the pull request".into(),
            );
            continue;
        }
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
                }
            }
        }
        match store.read_toml::<Ambiguities>(&crate::jobs::ambiguity::path(meta.number))? {
            None => gap(
                subject.clone(),
                "not-reviewed",
                "no ambiguity review yet".into(),
            ),
            Some(review) => {
                for ambiguity in review.ambiguity.iter().filter(|a| !a.resolved) {
                    gap(
                        format!("{subject}#{}", ambiguity.id),
                        "open-ambiguity",
                        ambiguity.title.clone(),
                    );
                }
            }
        }
    }

    // Implementations are only audited against the MSCs their code mentions.
    for implementation in &config.implementations {
        let checkout = store.path(&implementation.source.path);
        let Ok(commit) = head_commit(&checkout) else {
            continue;
        };
        let mentioned = mentioned_mscs(&checkout, &commit);
        for meta in included
            .iter()
            .filter(|m| m.text_hash.is_some() && mentioned.contains(&m.number))
        {
            let support = support_path(meta.number, &implementation.id);
            if !store.exists(&support) {
                gap(
                    support.trim_end_matches(".toml").to_owned(),
                    "msc-not-audited",
                    format!("{} mentions it; not audited yet", implementation.name),
                );
            }
        }
    }

    // The base spec: open ambiguities individually, coverage in aggregate.
    let areas = crate::spec::areas::areas(spec);
    let mut unreviewed = 0;
    for area in &areas {
        match store.read_toml::<Ambiguities>(&crate::jobs::spec_review::path(area))? {
            None => unreviewed += 1,
            Some(review) => {
                for ambiguity in review.ambiguity.iter().filter(|a| !a.resolved) {
                    gap(
                        format!("spec-review/{}#{}", area.id, ambiguity.id),
                        "open-ambiguity",
                        ambiguity.title.clone(),
                    );
                }
            }
        }
    }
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
        let audited = areas
            .iter()
            .filter(|a| {
                store.exists(&crate::jobs::spec_audit::support_path(
                    a,
                    &implementation.id,
                ))
            })
            .count();
        let auditable = areas.iter().filter(|a| a.has_schemas()).count();
        if audited < auditable {
            gap(
                format!("spec-review/*/support/{}", implementation.id),
                "areas-not-audited",
                format!("{audited} of up to {auditable} spec areas audited"),
            );
        }
    }

    let failures: Failures = store.read_toml(FAILURES)?.unwrap_or_default();
    for (job, failure) in failures.job {
        gap(
            job,
            "job-failing",
            format!("{} failure(s): {}", failure.count, failure.last_error),
        );
    }

    for rel in anchored_files(store)? {
        let mut orphans = 0;
        for_each_anchor(store, &rel, |anchor| {
            orphans += usize::from(anchor.orphaned);
            false
        })?;
        if orphans > 0 {
            gap(
                rel,
                "orphaned-anchors",
                format!("{orphans} anchor(s) no longer found in their text"),
            );
        }
    }

    gaps.sort();
    store.write_toml(PATH, &Gaps { gap: gaps })?;
    store.commit(&[PATH], "gaps: refresh")?;
    Ok(())
}
