//! Ticket (issue) ingestion from matrix-spec and the implementation repos,
//! with deterministic extraction of what each ticket mentions.

use std::collections::BTreeSet;

use anyhow::Result;

use crate::config::{Config, RepoRef};
use crate::forge::{Forges, Issue};
use crate::http::{is_rate_limited, truncate};
use crate::model::{Cursors, Mentions, Ticket};
use crate::msc::CURSORS;
use crate::spec::Spec;
use crate::store::Store;

pub fn path(repo: &RepoRef, number: u64) -> String {
    format!("tickets/{}/{number}.toml", repo.storage_key())
}

/// Repositories whose tickets are ingested.
pub fn repositories(config: &Config) -> Vec<RepoRef> {
    std::iter::once(config.spec.repo.clone())
        .chain(config.implementations.iter().map(|i| i.source.repo.clone()))
        .collect()
}

pub fn ingest(store: &mut Store, config: &Config, forges: &mut Forges, spec: &Spec) -> Result<()> {
    let vocabulary = Vocabulary::new(spec);
    remention(store, &vocabulary)?;
    for repo in repositories(config) {
        match ingest_repo(store, config, forges, &vocabulary, &repo) {
            Ok(()) => {}
            Err(e) if is_rate_limited(&e) => {
                log::warn!("{e}");
                return Ok(());
            }
            Err(e) => log::error!("tickets for {}: {e:#}", repo.slug),
        }
    }
    Ok(())
}

fn ingest_repo(
    store: &mut Store,
    config: &Config,
    forges: &mut Forges,
    vocabulary: &Vocabulary,
    repo: &RepoRef,
) -> Result<()> {
    let mut cursors: Cursors = store.read_toml(CURSORS)?.unwrap_or_default();
    let key = repo.storage_key();
    let cursor = cursors.repository.get(&key).cloned().unwrap_or_default();
    let Some(listing) = forges.for_repo(repo).issues_since(
        repo,
        cursor.issues_since.as_deref(),
        cursor.etag.as_deref(),
        config.tickets.max_pages_per_run,
    )?
    else {
        log::info!("no ticket changes in {}", repo.slug);
        return Ok(());
    };

    let mut changed = 0;
    for issue in listing.issues.iter().filter(|i| !i.is_pull_request) {
        let rel = path(repo, issue.number);
        let previous: Option<Ticket> = store.read_toml(&rel)?;
        let ticket = ticket(
            repo,
            issue,
            vocabulary,
            config.tickets.max_body_chars,
            previous,
        );
        if store.write_toml(&rel, &ticket)? {
            changed += 1;
        }
    }

    let entry = cursors.repository.entry(key).or_default();
    entry.issues_since = listing.cursor;
    entry.etag = if listing.incomplete {
        None
    } else {
        listing.etag
    };
    store.write_toml(CURSORS, &cursors)?;
    // One commit for the batch: tickets are plain copies, not derived jobs.
    store.commit(
        &[&format!("tickets/{}", repo.storage_key()), CURSORS],
        &format!("tickets/{}: refresh {changed} ticket(s)", repo.slug),
    )?;
    Ok(())
}

/// Re-extracts what every stored ticket mentions, for when the spec or the
/// extraction has changed since it was fetched. Returns how many changed.
fn remention(store: &Store, vocabulary: &Vocabulary) -> Result<usize> {
    let mut changed = 0;
    for rel in crate::reanchor::anchored_files(store)? {
        if !rel.starts_with("tickets/") {
            continue;
        }
        let Some(mut ticket) = store.read_toml::<Ticket>(&rel)? else {
            continue;
        };
        let mentions = mentions_of(vocabulary, &ticket.title, &ticket.body);
        if mentions != ticket.mentions {
            ticket.mentions = mentions;
            store.write_toml(&rel, &ticket)?;
            changed += 1;
        }
    }
    store.commit(
        &["tickets"],
        &format!("tickets: re-extract the mentions of {changed} ticket(s)"),
    )?;
    Ok(changed)
}

fn mentions_of(vocabulary: &Vocabulary, title: &str, body: &str) -> Mentions {
    vocabulary.mentions(&format!("{title}\n{body}"))
}

fn ticket(
    repo: &RepoRef,
    issue: &Issue,
    vocabulary: &Vocabulary,
    max_body_chars: usize,
    previous: Option<Ticket>,
) -> Ticket {
    let body = truncate(&issue.body.replace("\r\n", "\n"), max_body_chars);
    Ticket {
        repository: repo.slug.clone(),
        number: issue.number,
        title: issue.title.clone(),
        url: issue.url.clone(),
        state: issue.state,
        labels: issue.labels.clone(),
        author: issue.author.clone(),
        created_at: issue.created_at.clone(),
        updated_at: issue.updated_at.clone(),
        mentions: mentions_of(vocabulary, &issue.title, &body),
        body,
        // Kept until the correlation job sees the new inputs and redoes it.
        correlation: previous.and_then(|p| p.correlation),
    }
}

/// How many open tickets mention each endpoint (`api/operationId`) and
/// event type: a measure of where the trouble is, to review there first.
#[derive(Debug, Default)]
pub struct Heat {
    endpoints: std::collections::BTreeMap<String, u32>,
    events: std::collections::BTreeMap<String, u32>,
}

impl Heat {
    pub fn load(store: &Store) -> Result<Heat> {
        let mut heat = Heat::default();
        for rel in crate::reanchor::anchored_files(store)? {
            if !rel.starts_with("tickets/") {
                continue;
            }
            let Some(ticket) = store.read_toml::<Ticket>(&rel)? else {
                continue;
            };
            if ticket.state != crate::model::PullState::Open {
                continue;
            }
            for endpoint in ticket.mentions.endpoints {
                *heat.endpoints.entry(endpoint).or_default() += 1;
            }
            for event in ticket.mentions.events {
                *heat.events.entry(event).or_default() += 1;
            }
        }
        Ok(heat)
    }

    pub fn of_area(&self, spec: &Spec, area: &crate::spec::areas::Area) -> u32 {
        let endpoints: u32 = area
            .operations
            .iter()
            .map(|(api, id)| {
                self.endpoints
                    .get(&format!("{api}/{id}"))
                    .copied()
                    .unwrap_or(0)
            })
            .sum();
        let types: BTreeSet<&str> = area
            .events
            .iter()
            .filter_map(|name| spec.events.get(name).map(|e| e.event_type.as_str()))
            .collect();
        let events: u32 = types
            .iter()
            .map(|t| self.events.get(*t).copied().unwrap_or(0))
            .sum();
        endpoints + events
    }
}

/// What a ticket can mention: MSC numbers, endpoint paths and event types.
pub struct Vocabulary {
    /// `(section, needle, endpoint key)`: the section (`client`, ...) and
    /// the path after the version, e.g. `rooms/{roomId}/join`, with
    /// variables as wildcards.
    endpoints: Vec<(String, Vec<String>, String)>,
    events: BTreeSet<String>,
}

impl Vocabulary {
    pub fn new(spec: &Spec) -> Vocabulary {
        let mut endpoints: Vec<(String, Vec<String>, String)> = spec
            .operations
            .values()
            .filter(|o| !o.endpoint.rest.is_empty())
            .map(|o| {
                (
                    o.endpoint.section.clone(),
                    o.endpoint.rest.split('/').map(str::to_owned).collect(),
                    format!("{}/{}", o.api, o.operation_id),
                )
            })
            .collect();
        endpoints.sort();
        Vocabulary {
            endpoints,
            events: spec.events.values().map(|e| e.event_type.clone()).collect(),
        }
    }

    pub fn mentions(&self, text: &str) -> Mentions {
        let mut mscs = BTreeSet::new();
        let upper = text.to_ascii_uppercase();
        for (i, _) in upper.match_indices("MSC") {
            let digits: String = upper[i + 3..]
                .trim_start_matches([' ', '-', '#'])
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            if (3..=5).contains(&digits.len())
                && let Ok(n) = digits.parse()
            {
                mscs.insert(n);
            }
        }

        let mut endpoints = BTreeSet::new();
        for token in text.split(|c: char| c.is_whitespace() || "`'\"()[]<>,".contains(c)) {
            let Some(at) = token.find("/_matrix/") else {
                continue;
            };
            // Without any query or fragment, or the punctuation of a sentence.
            let path = token[at..]
                .split(['?', '#'])
                .next()
                .unwrap_or_default()
                .trim_end_matches(['.', ',', ':', ';', '!']);
            let path = crate::spec::routes::classify(path);
            let components: Vec<&str> = path.rest.trim_end_matches('/').split('/').collect();
            for (section, pattern, key) in &self.endpoints {
                if *section == path.section
                    && pattern.len() == components.len()
                    && pattern
                        .iter()
                        .zip(&components)
                        .all(|(p, c)| p == c || p.starts_with('{'))
                {
                    endpoints.insert(key.clone());
                }
            }
        }

        let events = text
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_'))
            .map(|t| t.trim_end_matches('.'))
            .filter(|t| self.events.contains(*t))
            .map(str::to_owned)
            .collect::<BTreeSet<_>>();

        Mentions {
            mscs: mscs.into_iter().collect(),
            endpoints: endpoints.into_iter().collect(),
            events: events.into_iter().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::spec::{EventSchema, Operation, routes};

    #[test]
    fn finds_mentions() {
        let path = "/_matrix/client/v3/rooms/{roomId}/join";
        let operation = Operation {
            api: "client-server".into(),
            operation_id: "joinRoomById".into(),
            method: "POST".into(),
            full_path: path.into(),
            file: String::new(),
            endpoint: routes::classify(path),
            resolved: serde_json::Value::Null,
        };
        let event = EventSchema {
            name: "m.room.member".into(),
            event_type: "m.room.member".into(),
            variant: None,
            file: String::new(),
            resolved: serde_json::Value::Null,
        };
        let spec = Spec {
            definitions: BTreeMap::new(),
            operations: BTreeMap::from([(operation.key(), operation)]),
            events: BTreeMap::from([("m.room.member".into(), event)]),
            documents: BTreeMap::new(),
        };
        let vocabulary = Vocabulary::new(&spec);
        let mentions = vocabulary.mentions(
            "Joining via `POST /_matrix/client/v3/rooms/!abc:example.org/join` sends an \
             m.room.member event. See MSC4186 and msc 3061, not MSC1.",
        );
        assert_eq!(mentions.mscs, [3061, 4186]);
        assert_eq!(mentions.endpoints, ["client-server/joinRoomById"]);
        assert_eq!(mentions.events, ["m.room.member"]);
    }

    fn operation(api: &str, operation_id: &str, path: &str) -> Operation {
        Operation {
            api: api.into(),
            operation_id: operation_id.into(),
            method: "GET".into(),
            full_path: path.into(),
            file: String::new(),
            endpoint: routes::classify(path),
            resolved: serde_json::Value::Null,
        }
    }

    #[test]
    fn finds_single_component_endpoints_within_their_api() {
        let operations = [
            operation("client-server", "sync", "/_matrix/client/v3/sync"),
            operation(
                "client-server",
                "getPublicRooms",
                "/_matrix/client/v3/publicRooms",
            ),
            operation(
                "server-server",
                "getPublicRooms",
                "/_matrix/federation/v1/publicRooms",
            ),
        ];
        let spec = Spec {
            definitions: BTreeMap::new(),
            operations: operations.into_iter().map(|o| (o.key(), o)).collect(),
            events: BTreeMap::new(),
            documents: BTreeMap::new(),
        };
        let vocabulary = Vocabulary::new(&spec);
        let mentions = vocabulary.mentions(
            "`/_matrix/client/v3/sync` times out, as does /_matrix/client/r0/publicRooms",
        );
        assert_eq!(
            mentions.endpoints,
            ["client-server/getPublicRooms", "client-server/sync"]
        );
    }

    #[test]
    fn finds_endpoints_with_queries_or_at_the_end_of_a_sentence() {
        let operation = operation("client-server", "sync", "/_matrix/client/v3/sync");
        let spec = Spec {
            definitions: BTreeMap::new(),
            operations: BTreeMap::from([(operation.key(), operation)]),
            events: BTreeMap::new(),
            documents: BTreeMap::new(),
        };
        let vocabulary = Vocabulary::new(&spec);
        for text in [
            "GET /_matrix/client/v3/sync?since=s1_2&timeout=30000 hangs",
            "It hangs in /_matrix/client/v3/sync.",
            "Calling /_matrix/client/v3/sync/: it hangs",
        ] {
            assert_eq!(
                vocabulary.mentions(text).endpoints,
                ["client-server/sync"],
                "{text}"
            );
        }
    }

    fn stored(store: &Store, number: u64, body: &str, mentions: Mentions) -> String {
        let repo = RepoRef {
            forge: crate::config::ForgeKind::Github,
            slug: "a/b".into(),
        };
        let rel = path(&repo, number);
        let ticket = Ticket {
            repository: repo.slug.clone(),
            number,
            title: "Joining fails".into(),
            url: String::new(),
            state: crate::model::PullState::Open,
            labels: Vec::new(),
            author: String::new(),
            created_at: String::new(),
            updated_at: String::new(),
            body: body.into(),
            mentions,
            correlation: None,
        };
        store.write_toml(&rel, &ticket).unwrap();
        store.commit(&[&rel], "ticket").unwrap();
        rel
    }

    #[test]
    fn re_extracts_stored_tickets_mentions() {
        let data = tempfile::tempdir().unwrap();
        crate::git::git(data.path(), &["init", "-q"]).unwrap();
        crate::git::git(data.path(), &["config", "user.name", "Test"]).unwrap();
        crate::git::git(data.path(), &["config", "user.email", "test@example.org"]).unwrap();
        let store = Store::open(data.path(), false, 10).unwrap();
        let operation = operation("client-server", "sync", "/_matrix/client/v3/sync");
        let spec = Spec {
            definitions: BTreeMap::new(),
            operations: BTreeMap::from([(operation.key(), operation)]),
            events: BTreeMap::new(),
            documents: BTreeMap::new(),
        };
        let vocabulary = Vocabulary::new(&spec);
        let msc = Mentions {
            mscs: vec![4186],
            ..Mentions::default()
        };
        let outdated = stored(
            &store,
            1,
            "See MSC4186 and /_matrix/client/v3/sync",
            msc.clone(),
        );
        let current = stored(&store, 2, "See MSC4186", msc);

        assert_eq!(remention(&store, &vocabulary).unwrap(), 1);
        let ticket: Ticket = store.read_toml(&outdated).unwrap().unwrap();
        assert_eq!(ticket.mentions.mscs, [4186]);
        assert_eq!(ticket.mentions.endpoints, ["client-server/sync"]);
        let ticket: Ticket = store.read_toml(&current).unwrap().unwrap();
        assert_eq!(ticket.mentions.mscs, [4186]);
        assert!(ticket.mentions.endpoints.is_empty());
    }
}
