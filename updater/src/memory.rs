//! Persistent agent memory, using Maki's own built-in memory (its `memory`
//! tool and plugin) rather than anything of ours.
//!
//! Maki keeps a project's memories in
//! `$XDG_STATE_HOME/maki/projects/<name>-<fnv1a64(root)>/memories/`, where
//! the root is the nearest ancestor of the working directory with a `.git`,
//! else the working directory itself. The agent always works in `/work`
//! (which has no `.git`), so that directory is the same for every job.
//!
//! Memories persist in the data repo under `agent-memory/<scope>/`, one
//! scope per kind of task (and per implementation for audits). They are
//! seeded into each job's workspace before the agent runs and collected
//! after the job succeeds, in their own commit so a bad note can be reverted
//! alone. They're not job inputs: a new note doesn't make anything stale.
//!
//! Jobs of the same scope can run at the same time, so what a job keeps is
//! what it changed since it was seeded, merged into the scope as it is by
//! then (a note both changed ends up as the last one left it).
//!
//! Notes are written by an agent that reads untrusted material, so they are
//! capped in size and the prompt tells the agent never to treat them as
//! instructions.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context as _, Result};

use crate::playpen::{AGENT_STATE_DIR, WORKSPACE};
use crate::store::Store;

pub const DIR: &str = "agent-memory";

/// Maki refuses notes bigger than this itself.
const MAX_FILE_BYTES: u64 = 20 * 1024;
const MAX_FILES: usize = 100;
const MAX_TOTAL_BYTES: u64 = 512 * 1024;

/// Where a scope's memories live in the data repo.
pub fn path(scope: &str) -> String {
    format!("{DIR}/{scope}")
}

/// Maki's project ID for a root directory.
fn project_id(root: &str) -> String {
    let name = Path::new(root)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("root");
    let hash = root.bytes().fold(0xcbf29ce484222325u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
    });
    format!("{name}-{hash:016x}")
}

/// Maki's memory directory for a job, as this process sees it.
fn maki_memories(workspace: &Path) -> PathBuf {
    workspace
        .join(AGENT_STATE_DIR)
        .join("state/maki/projects")
        .join(project_id(WORKSPACE))
        .join("memories")
}

/// A scope's notes, by path within it.
pub type Notes = Vec<(String, Vec<u8>)>;

/// What a job seeded, to collect from once it succeeds.
#[derive(Debug, Clone)]
pub struct Seeded {
    pub scope: String,
    pub workspace: PathBuf,
    pub notes: Notes,
}

/// Held while merging a job's notes and committing them, so that jobs
/// finishing together don't lose each other's.
static KEEPING: Mutex<()> = Mutex::new(());

/// Copies a scope's memories into the job's workspace for Maki to find.
/// Returns what it copied.
pub fn seed(store: &Store, scope: &str, workspace: &Path) -> Result<Notes> {
    let target = maki_memories(workspace);
    std::fs::create_dir_all(&target)?;
    let notes = read_tree(&store.path(&path(scope)))?;
    for (rel, content) in &notes {
        let file = target.join(rel);
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(file, content)?;
    }
    Ok(notes)
}

/// Merges what the job changed in its memories since `seeded` into the data
/// repo (uncommitted). Returns whether that changed anything. Memories over
/// the limits are not kept.
pub fn collect(store: &Store, scope: &str, workspace: &Path, seeded: &Notes) -> Result<bool> {
    let source = maki_memories(workspace);
    if !source.exists() {
        log::warn!(
            "no Maki memory directory at {}; has Maki moved it?",
            source.display()
        );
        return Ok(false);
    }
    let files = match read_tree(&source) {
        Ok(files) => files,
        Err(e) => {
            log::warn!("not keeping agent memory for {scope}: {e:#}");
            return Ok(false);
        }
    };
    let stored = read_tree(&store.path(&path(scope)))?;
    let before: BTreeMap<&String, &Vec<u8>> = seeded.iter().map(|(k, v)| (k, v)).collect();
    let after: BTreeMap<&String, &Vec<u8>> = files.iter().map(|(k, v)| (k, v)).collect();
    let mut merged: BTreeMap<&String, &Vec<u8>> = stored.iter().map(|(k, v)| (k, v)).collect();
    for rel in before.keys().chain(after.keys()) {
        match (before.get(rel), after.get(rel)) {
            (old, new) if old == new => {}
            (_, Some(new)) => {
                merged.insert(rel, new);
            }
            (_, None) => {
                merged.remove(rel);
            }
        }
    }
    let total: u64 = merged.values().map(|c| c.len() as u64).sum();
    if merged.len() > MAX_FILES || total > MAX_TOTAL_BYTES {
        log::warn!(
            "not keeping agent memory for {scope}: {} files, {total} bytes is over the limit",
            merged.len()
        );
        return Ok(false);
    }
    let merged: Notes = merged
        .into_iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if stored == merged {
        return Ok(false);
    }
    let dir = store.path(&path(scope));
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    for (rel, content) in &merged {
        store.write_text(
            &format!("{}/{rel}", path(scope)),
            &String::from_utf8_lossy(content),
        )?;
    }
    Ok(true)
}

/// Collects and commits what job `key` changed in its memories.
pub fn keep(store: &Store, seeded: &Seeded, key: &str) -> Result<()> {
    let _keeping = KEEPING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let rel = path(&seeded.scope);
    if let Err(e) = collect(store, &seeded.scope, &seeded.workspace, &seeded.notes) {
        log::warn!("not keeping agent memory for {}: {e:#}", seeded.scope);
        // Leave nothing half-written for the next job's commit.
        store.discard(&rel);
        return Ok(());
    }
    store.commit(&[&rel], &format!("{rel}: update from {key}"))?;
    Ok(())
}

/// Every regular file under `dir`, by relative path, sorted. Fails on
/// anything else (symbolic links, oversized files), as Maki only writes
/// plain notes.
fn read_tree(dir: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    let mut out = Vec::new();
    if dir.exists() {
        walk(dir, dir, &mut out)?;
    }
    out.sort();
    Ok(out)
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) -> Result<()> {
    for entry in std::fs::read_dir(dir).with_context(|| format!("listing {}", dir.display()))? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            walk(root, &path, out)?;
        } else if kind.is_file() {
            let len = entry.metadata()?.len();
            anyhow::ensure!(len <= MAX_FILE_BYTES, "{} is {len} bytes", path.display());
            let rel = path
                .strip_prefix(root)
                .expect("walked from the root")
                .to_string_lossy()
                .into_owned();
            out.push((rel, std::fs::read(&path)?));
        } else {
            anyhow::bail!("{} is not a plain file", path.display());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::git;

    #[test]
    fn project_ids_match_maki() {
        // Maki's own test vectors (maki-storage/src/paths.rs).
        assert_eq!(project_id("/home/user/maki"), "maki-87a295246017c748");
        assert_eq!(project_id("/"), "root-af63a24c860189fe");
    }

    #[test]
    fn round_trip() {
        let data = tempfile::tempdir().unwrap();
        git(data.path(), &["init", "-q"]).unwrap();
        let store = Store::open(data.path(), false, 10).unwrap();
        store
            .write_text(
                "agent-memory/divergence-audit/synapse/layout.md",
                "Servlets: synapse/rest/\n",
            )
            .unwrap();

        let workspace = tempfile::tempdir().unwrap();
        let seeded = seed(&store, "divergence-audit/synapse", workspace.path()).unwrap();
        let memories = maki_memories(workspace.path());
        assert_eq!(
            std::fs::read_to_string(memories.join("layout.md")).unwrap(),
            "Servlets: synapse/rest/\n"
        );

        // Nothing new: nothing to keep.
        assert!(
            !collect(
                &store,
                "divergence-audit/synapse",
                workspace.path(),
                &seeded
            )
            .unwrap()
        );

        std::fs::write(
            memories.join("gotchas.md"),
            "Federation handlers live elsewhere.\n",
        )
        .unwrap();
        std::fs::remove_file(memories.join("layout.md")).unwrap();
        assert!(
            collect(
                &store,
                "divergence-audit/synapse",
                workspace.path(),
                &seeded
            )
            .unwrap()
        );
        assert!(store.exists("agent-memory/divergence-audit/synapse/gotchas.md"));
        assert!(!store.exists("agent-memory/divergence-audit/synapse/layout.md"));

        // Oversized notes are not kept.
        std::fs::write(memories.join("huge.md"), vec![b'x'; 30 * 1024]).unwrap();
        assert!(
            !collect(
                &store,
                "divergence-audit/synapse",
                workspace.path(),
                &seeded
            )
            .unwrap()
        );
        assert!(!store.exists("agent-memory/divergence-audit/synapse/huge.md"));
    }

    #[test]
    fn merges_the_notes_of_jobs_run_together() {
        let data = tempfile::tempdir().unwrap();
        git(data.path(), &["init", "-q"]).unwrap();
        let store = Store::open(data.path(), false, 10).unwrap();
        store.write_text("agent-memory/review/a.md", "A\n").unwrap();

        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let first_seeded = seed(&store, "review", first.path()).unwrap();
        let second_seeded = seed(&store, "review", second.path()).unwrap();
        std::fs::write(maki_memories(first.path()).join("one.md"), "1\n").unwrap();
        std::fs::write(maki_memories(second.path()).join("two.md"), "2\n").unwrap();
        std::fs::remove_file(maki_memories(second.path()).join("a.md")).unwrap();

        assert!(collect(&store, "review", first.path(), &first_seeded).unwrap());
        assert!(collect(&store, "review", second.path(), &second_seeded).unwrap());
        assert!(!store.exists("agent-memory/review/a.md"));
        assert_eq!(
            store
                .read_text("agent-memory/review/one.md")
                .unwrap()
                .as_deref(),
            Some("1\n")
        );
        assert_eq!(
            store
                .read_text("agent-memory/review/two.md")
                .unwrap()
                .as_deref(),
            Some("2\n")
        );
    }
}
