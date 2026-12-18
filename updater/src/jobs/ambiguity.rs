//! Ambiguity reviews: find the gaps a text leaves, with advice on what to do
//! meanwhile. This module has the MSC review and what it shares with the
//! review of the base spec (`spec_review`): the agent's output format and
//! its validation. Every finding must be anchored to something that exists.

use std::collections::BTreeSet;

use anyhow::Result;
use serde::Deserialize;

use super::{
    Context, Job, Profile, Subject, base_inputs, is_slug, msc_tier, read_agent_toml, staleness,
};
use crate::anchor::{self, Anchor, TextAnchor};
use crate::model::{Advice, Ambiguities, Ambiguity, AmbiguityCategory, Severity};
use crate::msc;
use crate::playpen::Mount;
use crate::spec::markdown;

pub fn path(number: u32) -> String {
    format!("{}/ambiguities.toml", msc::dir(number))
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentAmbiguities {
    #[serde(default)]
    pub ambiguity: Vec<AgentAmbiguity>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentAmbiguity {
    pub id: String,
    pub title: String,
    pub category: AmbiguityCategory,
    pub severity: Severity,
    pub description: String,
    /// Text the finding concerns, or `""`.
    #[serde(default)]
    pub quote: String,
    /// Or a place in a schema (spec reviews only).
    pub api: Option<String>,
    pub operation_id: Option<String>,
    pub event: Option<String>,
    pub pointer: Option<String>,
    pub advice: String,
    #[serde(default)]
    pub resolved: bool,
}

impl AgentAmbiguity {
    /// Whether it names a place in a schema.
    pub fn has_schema_target(&self) -> bool {
        self.api.is_some()
            || self.operation_id.is_some()
            || self.event.is_some()
            || self.pointer.is_some()
    }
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
        unreachable!("ambiguity reviews are about MSCs")
    };
    let number = meta.number;
    let workspace = ctx.workspace(job)?;
    let text = super::msc_text(ctx.store, meta)?;
    std::fs::write(workspace.join("msc.md"), &text)?;

    let previous_text = previous_review(ctx, &path(number), &workspace, "MSC")?;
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
        validate(&agent, |item| {
            if item.has_schema_target() {
                return Err("MSC reviews only quote text; remove the schema fields".to_owned());
            }
            Ok(find_quote(&document, &text, &item.quote)?.map(Anchor::Text))
        })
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

/// Puts an earlier review in the workspace, returning the prompt's note
/// about it (or `""`).
pub fn previous_review(
    ctx: &Context,
    rel: &str,
    workspace: &std::path::Path,
    what: &str,
) -> Result<&'static str> {
    Ok(match ctx.store.read_text(rel)? {
        Some(previous) => {
            std::fs::write(workspace.join("previous.toml"), previous)?;
            match what {
                "MSC" => {
                    "\n`/work/previous.toml` is the review of an earlier version of this MSC. \
                     Update it: keep the IDs of gaps that remain, and mark ones the MSC now \
                     answers as resolved."
                }
                _ => {
                    "\n`/work/previous.toml` is the review of an earlier version of this area. \
                     Update it: keep the IDs of gaps that remain, and mark ones the text now \
                     answers as resolved."
                }
            }
        }
        None => "",
    })
}

/// Checks the agent's findings, anchoring each with `anchor_of`.
pub fn validate(
    agent: &AgentAmbiguities,
    anchor_of: impl Fn(&AgentAmbiguity) -> Result<Option<Anchor>, String>,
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
        let anchor = match anchor_of(item) {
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
    find_quote_within(document, text, 0..text.len(), quote)
}

/// Like [`find_quote`], but the quote must lie within `range` of `text`
/// (an area of a document); the anchor is on the whole document.
pub fn find_quote_within(
    document: &str,
    text: &str,
    range: std::ops::Range<usize>,
    quote: &str,
) -> Result<Option<TextAnchor>, String> {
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
    let offset = range.start;
    match anchor::locate(&text[range], &probe) {
        Some(found) => {
            let start = offset + found.start;
            let mut anchor = anchor::quote(document, text, start, offset + found.end);
            anchor.heading = markdown::heading_at(text, start);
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
            api: None,
            operation_id: None,
            event: None,
            pointer: None,
            advice: "Limit to 255 bytes.".into(),
            resolved: false,
        }
    }

    fn quote_only(item: &AgentAmbiguity) -> Result<Option<Anchor>, String> {
        Ok(find_quote("msc/1/text.md", TEXT, &item.quote)?.map(Anchor::Text))
    }

    #[test]
    fn valid_review_is_anchored() {
        let agent = AgentAmbiguities {
            ambiguity: vec![item("name-length", "room name is a string")],
        };
        let out = validate(&agent, quote_only).unwrap();
        let Some(Anchor::Text(anchor)) = &out[0].anchor else {
            panic!("{out:?}")
        };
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
        let problems = validate(&agent, quote_only).unwrap_err();
        assert_eq!(problems.len(), 3, "{problems:?}");
    }

    #[test]
    fn quotes_within_an_area_anchor_on_the_document() {
        let text = "## A\n\nSame words.\n\n## B\n\nSame words.\n";
        let b = text.find("## B").unwrap();
        let anchor = find_quote_within("spec:x.md", text, b..text.len(), "Same words.")
            .unwrap()
            .unwrap();
        assert_eq!(anchor.start, text.rfind("Same words.").unwrap());
        assert_eq!(anchor.heading.as_deref(), Some("b"));
        assert!(find_quote_within("spec:x.md", text, 0..b, "## B").is_err());
    }

    #[test]
    fn advice_is_not_needed() {
        let text = r#"
[[ambiguity]]
id = "room-name-max-length"
title = "No maximum length for room names"
category = "missing-limit"
severity = "medium"
description = "What is unanswered."
quote = "The room name is a string."
"#;
        let agent: AgentAmbiguities = toml::from_str(text).unwrap();
        let out = validate(&agent, quote_only).unwrap();
        assert_eq!(out[0].advice, None);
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

[[ambiguity]]
id = "schema-one"
title = "T"
category = "missing-limit"
severity = "low"
description = "D"
api = "client-server"
operation_id = "createRoom"
pointer = "/requestBody/content/application~1json/schema/properties/name"
advice = "A"
"#;
        let agent: AgentAmbiguities = toml::from_str(text).unwrap();
        assert_eq!(agent.ambiguity.len(), 2);
        assert!(!agent.ambiguity[0].has_schema_target());
        assert_eq!(
            agent.ambiguity[1].operation_id.as_deref(),
            Some("createRoom")
        );
        let empty: AgentAmbiguities = toml::from_str("").unwrap();
        assert!(empty.ambiguity.is_empty());
    }
}
