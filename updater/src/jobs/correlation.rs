//! Ticket correlation: decides whether a ticket that mentions MSCs, endpoints
//! or events is worth linking from them, and where. Only tickets with
//! deterministic mentions are considered at all.

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::{Context, Job, Profile, Subject, base_inputs, read_agent_toml, staleness};
use crate::anchor::Anchor;
use crate::hashing::hash_str;
use crate::model::{Correlation, MscMeta, PullState, Ticket, TicketLink};
use crate::msc;
use crate::playpen::Mount;

/// Tier for tickets: after every MSC profile.
const TIER: u8 = 3;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentCorrelation {
    relevant: bool,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    link: Vec<AgentLink>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentLink {
    msc: Option<u32>,
    api: Option<String>,
    operation_id: Option<String>,
    event: Option<String>,
    #[serde(default)]
    quote: String,
    reason: String,
}

/// What the agent is told the ticket mentions.
#[derive(Serialize)]
struct ContextFile {
    msc: Vec<ContextMsc>,
    endpoint: Vec<ContextEndpoint>,
    event: Vec<String>,
}

#[derive(Serialize)]
struct ContextMsc {
    number: u32,
    title: String,
}

#[derive(Serialize)]
struct ContextEndpoint {
    api: String,
    operation_id: String,
    method: String,
    path: String,
    summary: String,
}

fn all_tickets(store: &crate::store::Store) -> Result<Vec<String>> {
    let mut files = Vec::new();
    for rel in crate::reanchor::anchored_files(store)? {
        if rel.starts_with("tickets/") {
            files.push(rel);
        }
    }
    Ok(files)
}

fn ticket_hash(ticket: &Ticket) -> String {
    hash_str(&format!(
        "{}\n{:?}\n{:?}\n{}\n{:?}",
        ticket.title, ticket.state, ticket.labels, ticket.body, ticket.mentions
    ))
}

pub fn plan(ctx: &Context) -> Result<Vec<Job>> {
    let mut jobs = Vec::new();
    for rel in all_tickets(ctx.store)? {
        let Some(ticket) = ctx.store.read_toml::<Ticket>(&rel)? else {
            continue;
        };
        // Closed tickets keep whatever correlation they had.
        if ticket.mentions.is_empty() || ticket.state != PullState::Open {
            continue;
        }
        let mut inputs = base_inputs(Profile::TicketCorrelation, &ctx.model);
        inputs.insert("ticket".into(), ticket_hash(&ticket));
        if let Some(new) = staleness(
            ticket.correlation.as_ref().map(|c| &c.provenance),
            &inputs,
            &[],
            0,
        ) {
            jobs.push(Job {
                profile: Profile::TicketCorrelation,
                tier: TIER,
                new,
                heat: 0,
                updated_at: ticket.updated_at.clone(),
                subject: Subject::Ticket(rel),
                inputs,
            });
        }
    }
    Ok(jobs)
}

pub fn run(ctx: &mut Context, job: &Job) -> Result<()> {
    let Subject::Ticket(rel) = &job.subject else {
        unreachable!("correlation jobs are about tickets")
    };
    let mut ticket: Ticket = ctx
        .store
        .read_toml(rel)?
        .ok_or_else(|| anyhow::anyhow!("{rel} vanished"))?;
    let workspace = ctx.workspace(job)?;
    let mut shown = ticket.clone();
    shown.correlation = None;
    std::fs::write(
        workspace.join("ticket.toml"),
        crate::store::to_toml(&shown)?,
    )?;

    // The mentioned MSCs' texts, and a summary of everything mentioned.
    std::fs::create_dir_all(workspace.join("mscs"))?;
    let mut context = ContextFile {
        msc: Vec::new(),
        endpoint: Vec::new(),
        event: ticket.mentions.events.clone(),
    };
    for &number in &ticket.mentions.mscs {
        if let Some(meta) = ctx.store.read_toml::<MscMeta>(&msc::meta_path(number))? {
            context.msc.push(ContextMsc {
                number,
                title: meta.title,
            });
            if let Some(text) = ctx.store.read_text(&msc::text_path(number))? {
                std::fs::write(workspace.join(format!("mscs/{number}.md")), text)?;
            }
        }
    }
    for key in &ticket.mentions.endpoints {
        let Some((api, operation_id)) = key.split_once('/') else {
            continue;
        };
        if let Some(operation) = ctx
            .spec
            .operations
            .get(&(api.to_owned(), operation_id.to_owned()))
        {
            context.endpoint.push(ContextEndpoint {
                api: api.to_owned(),
                operation_id: operation_id.to_owned(),
                method: operation.method.clone(),
                path: operation.full_path.clone(),
                summary: operation.resolved["summary"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            });
        }
    }
    std::fs::write(
        workspace.join("context.toml"),
        crate::store::to_toml(&context)?,
    )?;

    let prompt = ctx.prompt(
        Profile::TicketCorrelation,
        &[("repository", &ticket.repository)],
    );
    let mounts = [Mount {
        source: ctx.store.path(&ctx.config.spec.path),
        target: "/spec".into(),
        read_only: true,
    }];
    let out = workspace.join("out/correlation.toml");
    let store = ctx.store;
    let spec = ctx.spec;
    let links = ctx.run_agent(job, &workspace, &mounts, &prompt, || {
        let agent: AgentCorrelation = read_agent_toml(&out)?;
        let mut problems = Vec::new();
        let mut links = Vec::new();
        for link in &agent.link {
            let targets = [
                link.msc.is_some(),
                link.api.is_some() || link.operation_id.is_some(),
                link.event.is_some(),
            ];
            if targets.iter().filter(|t| **t).count() != 1 {
                problems.push(format!(
                    "link {link:?} must give exactly one of msc, api + operation_id, or event"
                ));
                continue;
            }
            let mut anchor = None;
            if let Some(number) = link.msc {
                match store.read_text(&msc::text_path(number)) {
                    Ok(Some(text)) => match super::ambiguity::find_quote(
                        &msc::text_path(number),
                        &text,
                        &link.quote,
                    ) {
                        Ok(found) => anchor = found.map(Anchor::Text),
                        Err(problem) => problems.push(format!("MSC{number} link: {problem}")),
                    },
                    _ if store.exists(&msc::meta_path(number)) => {}
                    _ => problems.push(format!("MSC{number} is not known")),
                }
            }
            if let (Some(api), Some(operation_id)) = (&link.api, &link.operation_id) {
                if !spec
                    .operations
                    .contains_key(&(api.clone(), operation_id.clone()))
                {
                    problems.push(format!("no endpoint {api}/{operation_id} in the spec"));
                }
            } else if link.api.is_some() || link.operation_id.is_some() {
                problems.push("api and operation_id go together".to_owned());
            }
            if let Some(event) = &link.event
                && !spec.events.values().any(|e| &e.event_type == event)
            {
                problems.push(format!("no event {event} in the spec"));
            }
            links.push(TicketLink {
                msc: link.msc,
                api: link.api.clone(),
                operation_id: link.operation_id.clone(),
                event: link.event.clone(),
                anchor,
                reason: link.reason.trim().to_owned(),
            });
        }
        if !agent.relevant && !links.is_empty() {
            problems.push("an irrelevant ticket can't have links".to_owned());
        }
        if problems.is_empty() {
            Ok((agent.relevant, agent.summary.trim().to_owned(), links))
        } else {
            Err(problems)
        }
    })?;

    let (relevant, summary, link) = links;
    ticket.correlation = Some(Correlation {
        provenance: job.provenance(&ctx.model),
        relevant,
        summary,
        link,
    });
    ctx.store.write_toml(rel, &ticket)?;
    ctx.store.commit(
        &[rel],
        &format!("{}: correlate ticket", rel.trim_end_matches(".toml")),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Mentions;

    fn candidate(number: u64, title: &str, updated_at: &str, new: bool) -> Candidate {
        Candidate {
            rel: format!("tickets/github/a/b/{number}.toml"),
            ticket: Ticket {
                repository: "a/b".into(),
                number,
                title: title.into(),
                url: String::new(),
                state: PullState::Open,
                labels: Vec::new(),
                author: String::new(),
                created_at: String::new(),
                updated_at: updated_at.into(),
                body: String::new(),
                mentions: Mentions {
                    mscs: vec![4186],
                    ..Mentions::default()
                },
                correlation: None,
            },
            new,
            hash: format!("h{number}"),
        }
    }

    fn rels(job: &Job) -> Vec<&str> {
        match &job.subject {
            Subject::Tickets(rels) => rels.iter().map(String::as_str).collect(),
            _ => panic!("not a ticket batch"),
        }
    }

    #[test]
    fn batches_similar_tickets_together_most_urgent_first() {
        let base = BTreeMap::from([("model".to_owned(), "m".to_owned())]);
        let jobs = batch(
            vec![
                candidate(1, "Sliding sync drops timeline events", "2026-12-03", false),
                candidate(2, "Push rules ignore encrypted rooms", "2026-12-02", false),
                candidate(
                    3,
                    "Timeline events go missing over sliding sync",
                    "2026-12-01",
                    true,
                ),
            ],
            &base,
            2,
        );
        assert_eq!(jobs.len(), 2);
        // Never correlated before, so it leads.
        assert_eq!(
            rels(&jobs[0]),
            ["tickets/github/a/b/3.toml", "tickets/github/a/b/1.toml"]
        );
        assert!(jobs[0].new);
        assert_eq!(jobs[0].updated_at, "2026-12-03");
        assert_eq!(
            jobs[0].inputs,
            BTreeMap::from([
                ("model".to_owned(), "m".to_owned()),
                (
                    "ticket tickets/github/a/b/1.toml".to_owned(),
                    "h1".to_owned()
                ),
                (
                    "ticket tickets/github/a/b/3.toml".to_owned(),
                    "h3".to_owned()
                ),
            ])
        );
        assert_eq!(rels(&jobs[1]), ["tickets/github/a/b/2.toml"]);
        assert!(!jobs[1].new);
    }

    #[test]
    fn every_ticket_in_a_batch_needs_exactly_one_entry() {
        let expected = ["github/a/b/1".to_owned(), "github/a/b/2".to_owned()];
        assert!(coverage(&expected, &["github/a/b/2", "github/a/b/1"]).is_empty());
        assert_eq!(
            coverage(&expected, &["github/a/b/2", "github/a/b/3", "github/a/b/2"]),
            [
                "no [[ticket]] entry for github/a/b/1",
                "2 [[ticket]] entries for github/a/b/2; give one",
                "github/a/b/3 is not one of the tickets given",
            ]
        );
    }
}
