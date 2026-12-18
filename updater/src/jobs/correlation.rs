//! Ticket correlation: decides whether a ticket that mentions MSCs, endpoints
//! or events is worth linking from them, and where. Only tickets with
//! deterministic mentions are considered at all. Tickets are correlated in
//! batches of similar ones, which share one agent run and its context.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::{Context, Job, Profile, Subject, base_inputs, read_agent_toml, staleness};
use crate::anchor::Anchor;
use crate::hashing::hash_str;
use crate::model::{Correlation, MscMeta, Provenance, PullState, Ticket, TicketLink};
use crate::msc;
use crate::playpen::Mount;
use crate::similarity;

/// Tier for tickets: after every MSC profile.
const TIER: u8 = 3;

/// Tickets per agent run.
const BATCH_SIZE: usize = 8;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentCorrelations {
    #[serde(default)]
    ticket: Vec<AgentCorrelation>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentCorrelation {
    id: String,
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

/// What the agent is told the batch's tickets mention.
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

/// How the agent knows a ticket: its path without `tickets/` and `.toml`.
fn ticket_id(rel: &str) -> &str {
    rel.trim_start_matches("tickets/").trim_end_matches(".toml")
}

/// The key a ticket's hash has among its batch's inputs.
fn input_key(rel: &str) -> String {
    format!("ticket {rel}")
}

/// A ticket whose correlation is stale.
struct Candidate {
    rel: String,
    ticket: Ticket,
    /// Never correlated before.
    new: bool,
    hash: String,
}

pub fn plan(ctx: &Context) -> Result<Vec<Job>> {
    let base = base_inputs(Profile::TicketCorrelation, &ctx.model);
    let mut candidates = Vec::new();
    for rel in all_tickets(ctx.store)? {
        let Some(ticket) = ctx.store.read_toml::<Ticket>(&rel)? else {
            continue;
        };
        // Closed tickets keep whatever correlation they had.
        if ticket.mentions.is_empty() || ticket.state != PullState::Open {
            continue;
        }
        let hash = ticket_hash(&ticket);
        let mut inputs = base.clone();
        inputs.insert("ticket".into(), hash.clone());
        if let Some(new) = staleness(
            ticket.correlation.as_ref().map(|c| &c.provenance),
            &inputs,
            &[],
            0,
        ) {
            candidates.push(Candidate {
                rel,
                ticket,
                new,
                hash,
            });
        }
    }
    Ok(batch(candidates, &base, BATCH_SIZE))
}

/// Groups stale tickets into jobs of up to `size` similar ones, each led by
/// the most urgent ticket left: never correlated, then most recently
/// updated. What they mention counts for more than their words, since the
/// batch shares its context.
fn batch(mut candidates: Vec<Candidate>, base: &BTreeMap<String, String>, size: usize) -> Vec<Job> {
    candidates.sort_by(|a, b| (!a.new, &b.ticket.updated_at).cmp(&(!b.new, &a.ticket.updated_at)));
    let terms: Vec<Vec<String>> = candidates
        .iter()
        .map(|c| {
            let mut terms = similarity::words(&format!("{}\n{}", c.ticket.title, c.ticket.body));
            let mentions = &c.ticket.mentions;
            let mentioned = (mentions.mscs.iter().map(|n| format!("msc:{n}")))
                .chain(mentions.endpoints.iter().map(|e| format!("endpoint:{e}")))
                .chain(mentions.events.iter().map(|e| format!("event:{e}")));
            for term in mentioned {
                terms.extend([term.clone(), term]);
            }
            terms
        })
        .collect();
    similarity::group(&terms, size)
        .into_iter()
        .map(|members| {
            let members: Vec<&Candidate> = members.iter().map(|&i| &candidates[i]).collect();
            let mut inputs = base.clone();
            for c in &members {
                inputs.insert(input_key(&c.rel), c.hash.clone());
            }
            Job {
                profile: Profile::TicketCorrelation,
                tier: TIER,
                new: members.iter().any(|c| c.new),
                heat: 0,
                updated_at: members
                    .iter()
                    .map(|c| c.ticket.updated_at.clone())
                    .max()
                    .unwrap_or_default(),
                subject: Subject::Tickets(members.iter().map(|c| c.rel.clone()).collect()),
                inputs,
            }
        })
        .collect()
}

/// Problems with which tickets the agent gave entries for: each of
/// `expected` exactly once, and nothing else.
fn coverage(expected: &[String], given: &[&str]) -> Vec<String> {
    let mut problems = Vec::new();
    for id in expected {
        match given.iter().filter(|g| **g == id).count() {
            0 => problems.push(format!("no [[ticket]] entry for {id}")),
            1 => {}
            n => problems.push(format!("{n} [[ticket]] entries for {id}; give one")),
        }
    }
    let mut unknown = BTreeSet::new();
    for id in given {
        if !expected.iter().any(|e| e == id) && unknown.insert(*id) {
            problems.push(format!("{id} is not one of the tickets given"));
        }
    }
    problems
}

pub fn run(ctx: &mut Context, job: &Job) -> Result<()> {
    let Subject::Tickets(rels) = &job.subject else {
        unreachable!("correlation jobs are about tickets")
    };
    let mut tickets = Vec::new();
    for rel in rels {
        let ticket: Ticket = ctx
            .store
            .read_toml(rel)?
            .ok_or_else(|| anyhow::anyhow!("{rel} vanished"))?;
        tickets.push(ticket);
    }
    let workspace = ctx.workspace(job)?;
    for (rel, ticket) in rels.iter().zip(&tickets) {
        let mut shown = ticket.clone();
        shown.correlation = None;
        let path = workspace.join(format!("tickets/{}.toml", ticket_id(rel)));
        std::fs::create_dir_all(path.parent().expect("ticket files are in a directory"))?;
        std::fs::write(path, crate::store::to_toml(&shown)?)?;
    }

    // The mentioned MSCs' texts, and a summary of everything mentioned.
    let mscs: BTreeSet<u32> = tickets
        .iter()
        .flat_map(|t| t.mentions.mscs.iter().copied())
        .collect();
    let endpoints: BTreeSet<&String> = tickets.iter().flat_map(|t| &t.mentions.endpoints).collect();
    let events: BTreeSet<&String> = tickets.iter().flat_map(|t| &t.mentions.events).collect();
    std::fs::create_dir_all(workspace.join("mscs"))?;
    let mut context = ContextFile {
        msc: Vec::new(),
        endpoint: Vec::new(),
        event: events.into_iter().cloned().collect(),
    };
    for number in mscs {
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
    for key in endpoints {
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

    let prompt = ctx.prompt(Profile::TicketCorrelation, &[]);
    let mounts = [Mount {
        source: ctx.store.path(&ctx.config.spec.path),
        target: "/spec".into(),
        read_only: true,
    }];
    let out = workspace.join("out/correlations.toml");
    let store = ctx.store;
    let spec = ctx.spec;
    let ids: Vec<String> = rels.iter().map(|rel| ticket_id(rel).to_owned()).collect();
    // On the last attempt, whatever is valid is kept rather than losing the
    // whole batch to one ticket's problems.
    let attempts = ctx.config.playpen.max_fix_attempts + 1;
    let mut attempt = 0;
    let (mut correlations, problems) = ctx.run_agent(job, &workspace, &mounts, &prompt, || {
        attempt += 1;
        let agent: AgentCorrelations = read_agent_toml(&out)?;
        let given: Vec<&str> = agent.ticket.iter().map(|t| t.id.as_str()).collect();
        let mut problems = coverage(&ids, &given);
        let mut faulty = BTreeSet::new();
        let mut correlations = BTreeMap::new();
        for entry in &agent.ticket {
            let mut links = Vec::new();
            for link in &entry.link {
                match check_link(store, spec, link) {
                    Ok(link) => links.push(link),
                    Err(problem) => {
                        problems.push(format!("{}: {problem}", entry.id));
                        faulty.insert(entry.id.as_str());
                    }
                }
            }
            if !entry.relevant && !links.is_empty() {
                problems.push(format!(
                    "{}: an irrelevant ticket can't have links",
                    entry.id
                ));
                faulty.insert(entry.id.as_str());
            }
            correlations.insert(
                entry.id.clone(),
                (entry.relevant, entry.summary.trim().to_owned(), links),
            );
        }
        if problems.is_empty() {
            Ok((correlations, problems))
        } else if attempt >= attempts {
            let keep = keepable(&ids, &given, &faulty);
            correlations.retain(|id, _| keep.contains(id));
            Ok((correlations, problems))
        } else {
            Err(problems)
        }
    })?;

    let mut done = Vec::new();
    for (rel, mut ticket) in rels.iter().zip(tickets) {
        let Some((relevant, summary, link)) = correlations.remove(ticket_id(rel)) else {
            continue;
        };
        let mut inputs = base_inputs(Profile::TicketCorrelation, &ctx.model);
        inputs.insert("ticket".into(), job.inputs[&input_key(rel)].clone());
        ticket.correlation = Some(Correlation {
            provenance: Provenance {
                inputs,
                ..job.provenance(&ctx.model)
            },
            relevant,
            summary,
            link,
        });
        ctx.store.write_toml(rel, &ticket)?;
        done.push(rel.as_str());
    }
    ctx.store.commit(
        &done,
        &format!("{}: correlate {} ticket(s)", job.key(), done.len()),
    )?;
    if !problems.is_empty() {
        anyhow::bail!(
            "{} of {} ticket(s) left uncorrelated:\n- {}",
            rels.len() - done.len(),
            rels.len(),
            problems.join("\n- ")
        );
    }
    Ok(())
}

/// Which tickets' entries can be kept: those given exactly once, for a
/// ticket in the batch, without problems.
fn keepable(expected: &[String], given: &[&str], faulty: &BTreeSet<&str>) -> BTreeSet<String> {
    expected
        .iter()
        .filter(|id| {
            given.iter().filter(|g| **g == id.as_str()).count() == 1
                && !faulty.contains(id.as_str())
        })
        .cloned()
        .collect()
}

/// Checks one of the agent's links, anchoring its quote in the MSC's text.
fn check_link(
    store: &crate::store::Store,
    spec: &crate::spec::Spec,
    link: &AgentLink,
) -> Result<TicketLink, String> {
    let targets = [
        link.msc.is_some(),
        link.api.is_some() || link.operation_id.is_some(),
        link.event.is_some(),
    ];
    if targets.iter().filter(|t| **t).count() != 1 {
        return Err(format!(
            "link {link:?} must give exactly one of msc, api + operation_id, or event"
        ));
    }
    let mut anchor = None;
    if let Some(number) = link.msc {
        match store.read_text(&msc::text_path(number)) {
            Ok(Some(text)) => {
                anchor = super::ambiguity::find_quote(&msc::text_path(number), &text, &link.quote)
                    .map_err(|problem| format!("MSC{number} link: {problem}"))?
                    .map(Anchor::Text);
            }
            _ if store.exists(&msc::meta_path(number)) => {}
            _ => return Err(format!("MSC{number} is not known")),
        }
    }
    if let (Some(api), Some(operation_id)) = (&link.api, &link.operation_id) {
        if !spec
            .operations
            .contains_key(&(api.clone(), operation_id.clone()))
        {
            return Err(format!("no endpoint {api}/{operation_id} in the spec"));
        }
    } else if link.api.is_some() || link.operation_id.is_some() {
        return Err("api and operation_id go together".to_owned());
    }
    if let Some(event) = &link.event
        && !spec.events.values().any(|e| &e.event_type == event)
    {
        return Err(format!("no event {event} in the spec"));
    }
    Ok(TicketLink {
        msc: link.msc,
        api: link.api.clone(),
        operation_id: link.operation_id.clone(),
        event: link.event.clone(),
        anchor,
        reason: link.reason.trim().to_owned(),
    })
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

    #[test]
    fn keeps_entries_given_once_and_without_problems() {
        let expected = [
            "github/a/b/1".to_owned(),
            "github/a/b/2".to_owned(),
            "github/a/b/3".to_owned(),
            "github/a/b/4".to_owned(),
        ];
        let given = [
            "github/a/b/1",
            "github/a/b/2",
            "github/a/b/2",
            "github/a/b/3",
            "github/a/b/5",
        ];
        let faulty = BTreeSet::from(["github/a/b/3"]);
        assert_eq!(
            keepable(&expected, &given, &faulty),
            BTreeSet::from(["github/a/b/1".to_owned()])
        );
    }
}
