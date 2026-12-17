//! MSC ingestion: metadata from the forge, full text from the fetched pull
//! request heads, and open review threads anchored to the text they discuss.

use anyhow::{Context, Result};

use crate::anchor::{self, TextAnchor};
use crate::config::{Config, MscConfig};
use crate::forge::{Forges, Issue, ReviewThread};
use crate::git::{git_ok, show_file};
use crate::hashing::hash_str;
use crate::http::{is_rate_limited, truncate};
use crate::model::{Cursors, MscMeta, PullState, Thread, Threads};
use crate::spec::markdown;
use crate::store::Store;

pub const CURSORS: &str = "state/cursors.toml";

pub fn dir(number: u32) -> String {
    format!("msc/{number}")
}

pub fn text_path(number: u32) -> String {
    format!("msc/{number}/text.md")
}

pub fn meta_path(number: u32) -> String {
    format!("msc/{number}/meta.toml")
}

/// Fetches MSCs updated since the last run and refreshes their files, in one
/// commit with the advanced cursor.
pub fn ingest(store: &mut Store, config: &Config, forges: &mut Forges) -> Result<()> {
    ingest_updates(store, config, forges)?;
    reclassify(store, config)
}

fn ingest_updates(store: &mut Store, config: &Config, forges: &mut Forges) -> Result<()> {
    let repo = &config.mscs.source.repo;
    let mut cursors: Cursors = store.read_toml(CURSORS)?.unwrap_or_default();
    let key = repo.storage_key();
    let cursor = cursors.repository.get(&key).cloned().unwrap_or_default();

    let listing = match forges.for_repo(repo).issues_since(
        repo,
        cursor.issues_since.as_deref(),
        cursor.etag.as_deref(),
        config.mscs.max_pages_per_run,
    ) {
        Ok(Some(listing)) => listing,
        Ok(None) => {
            log::info!("no MSC changes since {:?}", cursor.issues_since);
            return Ok(());
        }
        Err(e) if is_rate_limited(&e) => {
            log::warn!("{e}");
            return Ok(());
        }
        Err(e) => return Err(e),
    };
    log::info!("{} MSC pull request(s) updated", listing.issues.len());

    // One commit for the batch: this is a plain copy, not a derived job.
    let mut changed = Vec::new();
    let mut rate_limited = false;
    for issue in listing.issues.iter().filter(|i| i.is_pull_request) {
        match ingest_one(store, config, forges, issue) {
            Ok(Some(number)) => changed.push(dir(number)),
            Ok(None) => {}
            Err(e) if is_rate_limited(&e) => {
                log::warn!("{e}");
                rate_limited = true;
                break;
            }
            Err(e) => log::error!("MSC pull request #{}: {e:#}", issue.number),
        }
    }
    let mut paths: Vec<&str> = changed.iter().map(String::as_str).collect();
    let message = format!("msc: refresh {} MSC(s)", changed.len());
    if rate_limited {
        // Keep what was fetched, but list from the same cursor next time.
        store.commit(&paths, &message)?;
        return Ok(());
    }

    let entry = cursors.repository.entry(key).or_default();
    entry.issues_since = listing.cursor;
    // The ETag only describes a complete listing from this cursor.
    entry.etag = if listing.incomplete {
        None
    } else {
        listing.etag
    };
    store.write_toml(CURSORS, &cursors)?;
    paths.push(CURSORS);
    store.commit(&paths, &message)?;
    Ok(())
}

/// Refreshes the MSC a pull request introduces, if any, and returns its number
/// if any of its files changed.
fn ingest_one(
    store: &mut Store,
    config: &Config,
    forges: &mut Forges,
    issue: &Issue,
) -> Result<Option<u32>> {
    let checkout = store.path(&config.mscs.source.path);
    let pull_ref = format!("refs/remotes/pr/{}", issue.number);
    let head_commit =
        git_ok(&checkout, &["rev-parse", "--verify", "-q", &pull_ref]).map(|s| s.trim().to_owned());
    let pull_request = issue.number as u32;
    let proposal_path = head_commit.as_deref().and_then(|commit| {
        let listing = git_ok(&checkout, &["ls-tree", "--name-only", commit, "proposals/"])?;
        proposal_file(pull_request, &listing.lines().collect::<Vec<_>>())
    });
    if !introduces_msc(pull_request, &issue.title, proposal_path.as_deref()) {
        log::debug!("#{} is not an MSC: {}", issue.number, issue.title);
        return Ok(None);
    }
    let number = pull_request;

    let text = match (&head_commit, &proposal_path) {
        (Some(commit), Some(path)) => show_file(&checkout, commit, path),
        _ => None,
    };
    let exclusion_reason = exclusion_reason(&config.mscs, number, issue.state, &issue.labels);
    let meta = MscMeta {
        number,
        title: issue.title.clone(),
        url: issue.url.clone(),
        author: issue.author.clone(),
        state: issue.state,
        labels: issue.labels.clone(),
        created_at: issue.created_at.clone(),
        updated_at: issue.updated_at.clone(),
        pull_request,
        head_commit: head_commit.clone(),
        proposal_path: proposal_path.clone(),
        text_hash: text.as_deref().map(hash_str),
        included: exclusion_reason.is_none(),
        exclusion_reason,
    };
    // Fetched before writing anything, so a failure leaves no partial update.
    let threads = if meta.included && issue.state == PullState::Open {
        forges
            .for_repo(&config.mscs.source.repo)
            .open_review_threads(&config.mscs.source.repo, issue.number)?
            .iter()
            .map(|t| thread(&checkout, &meta, text.as_deref(), t))
            .collect()
    } else {
        Vec::new()
    };

    let mut changed = store.write_toml(&meta_path(number), &meta)?;
    if let Some(text) = &text {
        changed |= store.write_text(&text_path(number), text)?;
    }
    let threads_path = format!("{}/threads.toml", dir(number));
    changed |= if threads.is_empty() {
        store.remove(&threads_path)?
    } else {
        store.write_toml(&threads_path, &Threads { thread: threads })?
    };
    Ok(changed.then_some(number))
}

/// Whether a pull request introduces an MSC. An MSC's number is by definition
/// that of the pull request introducing it, but not every pull request is an
/// MSC: amendments and spec changes name one in their title without being it.
fn introduces_msc(pull_request: u32, title: &str, proposal_path: Option<&str>) -> bool {
    proposal_path.is_some() || msc_number(title) == Some(pull_request)
}

/// MSC `number`'s proposal file among `files`: `proposals/{number}-*.md`,
/// occasionally with an `msc` prefix.
fn proposal_file(number: u32, files: &[&str]) -> Option<String> {
    if number == 0 {
        return None;
    }
    files
        .iter()
        .find(|f| {
            let Some(name) = f.strip_prefix("proposals/") else {
                return false;
            };
            let name = match name.get(..3) {
                Some(prefix) if prefix.eq_ignore_ascii_case("msc") => &name[3..],
                _ => name,
            };
            !name.contains('/') && name.ends_with(".md") && leading_number(name) == Some(number)
        })
        .map(|f| (*f).to_owned())
}

/// The number in a title like `MSC4186: Simplified Sliding Sync`.
pub fn msc_number(title: &str) -> Option<u32> {
    let upper = title.to_ascii_uppercase();
    let mut search = upper.as_str();
    while let Some(i) = search.find("MSC") {
        let rest = search[i + 3..].trim_start_matches([' ', '-', '#']);
        if let Some(n) = leading_number(rest) {
            return Some(n);
        }
        search = &search[i + 3..];
    }
    None
}

fn leading_number(text: &str) -> Option<u32> {
    let digits: String = text.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

fn thread(
    checkout: &std::path::Path,
    meta: &MscMeta,
    text: Option<&str>,
    thread: &ReviewThread,
) -> Thread {
    Thread {
        id: thread.id.clone(),
        url: thread.url.clone(),
        author: thread.author.clone(),
        created_at: thread.created_at.clone(),
        comment_count: thread.comment_count,
        excerpt: truncate(&thread.body, 280),
        outdated: thread.outdated,
        anchor: text.and_then(|text| thread_anchor(checkout, meta, text, thread)),
    }
}

/// Turns a thread's diff line into a quote selector on the MSC text.
fn thread_anchor(
    checkout: &std::path::Path,
    meta: &MscMeta,
    text: &str,
    thread: &ReviewThread,
) -> Option<TextAnchor> {
    if meta.proposal_path.as_deref() != Some(thread.path.as_str()) {
        return None;
    }
    let document = text_path(meta.number);
    if let Some(line) = thread.line {
        let (start, end) = line_range(text, line)?;
        return Some(with_heading(
            text,
            anchor::quote(&document, text, start, end),
        ));
    }
    // Outdated: quote the line as it was, then find it in today's text.
    let original = show_file(checkout, thread.original_commit.as_deref()?, &thread.path)?;
    let (start, end) = line_range(&original, thread.original_line?)?;
    let mut quoted = anchor::quote(&document, &original, start, end);
    anchor::reattach(text, &mut quoted);
    Some(with_heading(text, quoted))
}

fn with_heading(text: &str, mut anchor: TextAnchor) -> TextAnchor {
    if !anchor.orphaned {
        anchor.heading = markdown::heading_at(text, anchor.start);
    }
    anchor
}

/// Byte range of 1-based `line`, without its newline; `None` if blank.
fn line_range(text: &str, line: u32) -> Option<(usize, usize)> {
    let mut start = 0;
    for _ in 1..line {
        start += text[start..].find('\n')? + 1;
    }
    let end = text[start..].find('\n').map_or(text.len(), |i| start + i);
    (!text[start..end].trim().is_empty()).then_some((start, end))
}

/// Why an MSC isn't processed further, if it isn't: closed without merging,
/// numbered too low, or already in the spec.
pub fn exclusion_reason(
    config: &MscConfig,
    number: u32,
    state: PullState,
    labels: &[String],
) -> Option<String> {
    let in_spec = if config.not_in_spec.contains(&number) {
        false
    } else {
        config.in_spec.contains(&number) || labels.contains(&config.in_spec_label)
    };
    if state == PullState::Closed {
        Some("closed without merging".to_owned())
    } else if number <= config.min_number {
        Some(format!("MSC number not above {}", config.min_number))
    } else if in_spec {
        Some("already in the spec (matrix-spec main)".to_owned())
    } else {
        None
    }
}

/// Re-applies the inclusion rules to every stored MSC, so that changes to
/// the configuration (overrides, `min_number`) take effect without waiting
/// for each MSC to be updated upstream. One commit for the lot.
fn reclassify(store: &mut Store, config: &Config) -> Result<()> {
    let mut changed = Vec::new();
    for name in store.list_dir("msc")? {
        let Ok(number) = name.parse::<u32>() else {
            continue;
        };
        let Some(mut meta) = store.read_toml::<MscMeta>(&meta_path(number))? else {
            continue;
        };
        let reason = exclusion_reason(&config.mscs, number, meta.state, &meta.labels);
        if reason == meta.exclusion_reason {
            continue;
        }
        meta.included = reason.is_none();
        meta.exclusion_reason = reason;
        store.write_toml(&meta_path(number), &meta)?;
        if !meta.included {
            store.remove(&format!("{}/threads.toml", dir(number)))?;
        }
        changed.push(dir(number));
    }
    if !changed.is_empty() {
        let paths: Vec<&str> = changed.iter().map(String::as_str).collect();
        store.commit(
            &paths,
            &format!("msc: re-apply inclusion rules to {} MSC(s)", changed.len()),
        )?;
    }
    Ok(())
}

/// The included MSCs, by number.
pub fn included(store: &Store) -> Result<Vec<MscMeta>> {
    let mut out = Vec::new();
    for name in store.list_dir("msc")? {
        let Ok(number) = name.parse::<u32>() else {
            continue;
        };
        let meta: MscMeta = store
            .read_toml(&meta_path(number))?
            .with_context(|| format!("msc/{number} has no meta.toml"))?;
        if meta.included {
            out.push(meta);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_msc_numbers_in_titles() {
        assert_eq!(msc_number("MSC4186: Simplified Sliding Sync"), Some(4186));
        assert_eq!(msc_number("[WIP] msc 2716 - Images"), Some(2716));
        assert_eq!(msc_number("MSC-3061: thing"), Some(3061));
        assert_eq!(msc_number("Update the MSC process"), None);
    }

    #[test]
    fn finds_the_proposal_file_numbered_after_the_pull_request() {
        let files = [
            "proposals/0000-proposal-template.md",
            "proposals/1543-qr_code_key_verification.md",
            "proposals/36670-not-this-one.md",
            "proposals/3667-enforce-integer-power-levels.md",
        ];
        assert_eq!(
            proposal_file(3667, &files).as_deref(),
            Some("proposals/3667-enforce-integer-power-levels.md")
        );
        assert_eq!(
            proposal_file(3667, &["proposals/msc3667-enforce-integer-power-levels.md"]).as_deref(),
            Some("proposals/msc3667-enforce-integer-power-levels.md")
        );
        // Only the MSC's own file, never another proposal or the template.
        assert_eq!(proposal_file(3365, &files), None);
        assert_eq!(proposal_file(0, &files), None);
        assert_eq!(proposal_file(4000, &["proposals/4000-images.png"]), None);
    }

    #[test]
    fn only_the_pull_request_numbered_after_an_msc_introduces_it() {
        let proposal = Some("proposals/4186-simplified-sliding-sync.md");
        assert!(introduces_msc(
            4186,
            "MSC4186: Simplified Sliding Sync",
            proposal
        ));
        assert!(introduces_msc(4186, "Simplified Sliding Sync", proposal));
        assert!(introduces_msc(
            4186,
            "MSC4186: Simplified Sliding Sync",
            None
        ));
        // Amendments and spec PRs name an MSC without being it.
        assert!(!introduces_msc(3299, "Update MSC3083 with a note", None));
        assert!(!introduces_msc(2546, "Spec soft-logout per MSC1466", None));
        assert!(!introduces_msc(
            3365,
            "Fix two links on the CS API page",
            None
        ));
    }

    #[test]
    fn line_ranges() {
        let text = "one\ntwo\n\nfour";
        assert_eq!(line_range(text, 2).map(|(s, e)| &text[s..e]), Some("two"));
        assert_eq!(line_range(text, 3), None);
        assert_eq!(line_range(text, 4).map(|(s, e)| &text[s..e]), Some("four"));
        assert_eq!(line_range(text, 9), None);
    }

    fn msc_config(in_spec: Vec<u32>, not_in_spec: Vec<u32>) -> MscConfig {
        let mut config = Config::load(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../msd.toml"
        )))
        .unwrap()
        .mscs;
        config.in_spec = in_spec;
        config.not_in_spec = not_in_spec;
        config
    }

    fn labels(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn exclusion_rules() {
        let config = msc_config(vec![4001], vec![4002]);
        let open = PullState::Open;
        let merged = PullState::Merged;
        assert_eq!(
            exclusion_reason(&config, 4000, open, &labels(&["proposal"])),
            None
        );
        // The MSC's own PR merging (after FCP) isn't being in the spec.
        assert_eq!(
            exclusion_reason(&config, 4000, merged, &labels(&["spec-pr-missing"])),
            None
        );
        assert!(exclusion_reason(&config, 4000, PullState::Closed, &[]).is_some());
        assert!(exclusion_reason(&config, 1999, open, &[]).is_some());

        let in_spec = exclusion_reason(&config, 4000, merged, &labels(&["merged"])).unwrap();
        assert!(in_spec.contains("in the spec"), "{in_spec}");
        // Overrides win over the label, either way.
        assert!(exclusion_reason(&config, 4001, merged, &labels(&["spec-pr-in-review"])).is_some());
        assert_eq!(
            exclusion_reason(&config, 4002, merged, &labels(&["merged"])),
            None
        );
    }
}
