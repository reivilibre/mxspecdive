//! MSC ambiguity review: finds the gaps an MSC leaves, with advice on what to
//! do meanwhile. Every quote must be found in the MSC text, and becomes a
//! text anchor.

use std::collections::BTreeSet;

use anyhow::Result;
use serde::Deserialize;

use super::{
    Context, Job, Profile, Subject, base_inputs, is_slug, msc_tier, read_agent_toml, staleness,
};
use crate::anchor::{self, TextAnchor};
use crate::model::{Advice, Ambiguities, Ambiguity, AmbiguityCategory, Severity};
use crate::msc;
use crate::playpen::Mount;
use crate::spec::markdown;

pub fn path(number: u32) -> String {
    format!("{}/ambiguities.toml", msc::dir(number))
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentAmbiguities {
    #[serde(default)]
    ambiguity: Vec<AgentAmbiguity>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentAmbiguity {
    id: String,
    title: String,
    category: AmbiguityCategory,
    severity: Severity,
    description: String,
    quote: String,
    advice: String,
    #[serde(default)]
    resolved: bool,
}

pub fn plan(ctx: &Context) -> Result<Vec<Job>> {
    let mut jobs = Vec::new();
    for meta in msc::included(ctx.store)? {
        let Some(text_hash) = meta.text_hash.clone() else {
            continue;
        };
        let mut inputs = base_inputs(Profile::AmbiguityReview, &ctx.model);
        inputs.insert("msc_text".into(), text_hash);
        let previous: Option<Ambiguities> = ctx.store.read_toml(&path(meta.number))?;
        if let Some(new) = staleness(previous.as_ref().map(|a| &a.provenance), &inputs, &[], 0) {
            jobs.push(Job {
                profile: Profile::AmbiguityReview,
                tier: msc_tier(ctx.config, &meta),
                new,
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
        unreachable!("ambiguity reviews are about MSCs")
    };
    let number = meta.number;
    let workspace = ctx.workspace(job)?;
    let text = super::msc_text(ctx.store, meta)?;
    std::fs::write(workspace.join("msc.md"), &text)?;

    let previous_text = match ctx.store.read_text(&path(number))? {
        Some(previous) => {
            std::fs::write(workspace.join("previous.toml"), previous)?;
            "\n`/work/previous.toml` is the review of an earlier version of this MSC. Update it: \
             keep the IDs of gaps that remain, and mark ones the MSC now answers as resolved."
        }
        None => "",
    };
    let prompt = ctx.prompt(
        Profile::AmbiguityReview,
        &[
            ("number", &number.to_string()),
            ("title", &meta.title),
            ("previous", previous_text),
        ],
    );
    let mounts = [Mount {
        source: ctx.store.path(&ctx.config.spec.path),
        target: "/spec".into(),
        read_only: true,
    }];

    let document = msc::text_path(number);
    let out = workspace.join("out/ambiguities.toml");
    let ambiguity = ctx.run_agent(job, &workspace, &mounts, &prompt, || {
        let agent: AgentAmbiguities = read_agent_toml(&out)?;
        validate(&agent, &document, &text)
    })?;

    let file = Ambiguities {
        provenance: job.provenance(&ctx.model),
        ambiguity,
    };
    ctx.store.write_toml(&path(number), &file)?;
    ctx.store.commit(
        &[&path(number)],
        &format!("msc/{number}: refresh ambiguity review"),
    )?;
    Ok(())
}

fn validate(
    agent: &AgentAmbiguities,
    document: &str,
    text: &str,
) -> Result<Vec<Ambiguity>, Vec<String>> {
    let mut problems = Vec::new();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for item in &agent.ambiguity {
        if !is_slug(&item.id) {
            problems.push(format!(
                "id {:?} must be a lowercase hyphenated slug",
                item.id
            ));
        }
        if !seen.insert(&item.id) {
            problems.push(format!("id {:?} is used twice", item.id));
        }
        for (field, value) in [
            ("title", &item.title),
            ("description", &item.description),
            ("advice", &item.advice),
        ] {
            if value.trim().is_empty() {
                problems.push(format!("{}: {field} is empty", item.id));
            }
        }
        let anchor = match find_quote(document, text, &item.quote) {
            Ok(anchor) => anchor,
            Err(problem) => {
                problems.push(format!("{}: {problem}", item.id));
                None
            }
        };
        out.push(Ambiguity {
            id: item.id.clone(),
            title: item.title.trim().to_owned(),
            category: item.category,
            severity: item.severity,
            description: item.description.trim().to_owned(),
            anchor,
            advice: Advice {
                text: item.advice.trim().to_owned(),
            },
            resolved: item.resolved,
        });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    if problems.is_empty() {
        Ok(out)
    } else {
        Err(problems)
    }
}

/// Turns an agent's quote into an anchor; `""` means none.
pub fn find_quote(document: &str, text: &str, quote: &str) -> Result<Option<TextAnchor>, String> {
    let quote = quote.trim();
    if quote.is_empty() {
        return Ok(None);
    }
    let probe = TextAnchor {
        document: document.to_owned(),
        heading: None,
        prefix: String::new(),
        exact: quote.to_owned(),
        suffix: String::new(),
        start: 0,
        orphaned: false,
    };
    match anchor::locate(text, &probe) {
        Some(found) => {
            let mut anchor = anchor::quote(document, text, found.start, found.end);
            anchor.heading = markdown::heading_at(text, found.start);
            Ok(Some(anchor))
        }
        None => Err(format!(
            "quote {:?} is not in the text; copy it exactly",
            crate::http::truncate(quote, 120)
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "# Proposal\n\nThe room name is a string.\n";

    fn item(id: &str, quote: &str) -> AgentAmbiguity {
        AgentAmbiguity {
            id: id.into(),
            title: "No maximum length".into(),
            category: AmbiguityCategory::MissingLimit,
            severity: Severity::Medium,
            description: "Unbounded.".into(),
            quote: quote.into(),
            advice: "Limit to 255 bytes.".into(),
            resolved: false,
        }
    }

    #[test]
    fn valid_review_is_anchored() {
        let agent = AgentAmbiguities {
            ambiguity: vec![item("name-length", "room name is a string")],
        };
        let out = validate(&agent, "msc/1/text.md", TEXT).unwrap();
        let anchor = out[0].anchor.as_ref().unwrap();
        assert_eq!(anchor.exact, "room name is a string");
        assert_eq!(anchor.heading.as_deref(), Some("proposal"));
    }

    #[test]
    fn problems_are_reported_for_fixing() {
        let agent = AgentAmbiguities {
            ambiguity: vec![
                item("Bad Id", "not in the text at all, really"),
                item("x", ""),
                item("x", ""),
            ],
        };
        let problems = validate(&agent, "msc/1/text.md", TEXT).unwrap_err();
        assert_eq!(problems.len(), 3, "{problems:?}");
    }

    #[test]
    fn agent_format_parses() {
        let text = r#"
[[ambiguity]]
id = "room-name-max-length"
title = "No maximum length for room names"
category = "missing-limit"
severity = "medium"
description = "What is unanswered."
quote = "The room name is a string."
advice = "What to do."
resolved = false
"#;
        let agent: AgentAmbiguities = toml::from_str(text).unwrap();
        assert_eq!(agent.ambiguity.len(), 1);
        let empty: AgentAmbiguities = toml::from_str("").unwrap();
        assert!(empty.ambiguity.is_empty());
    }
}
