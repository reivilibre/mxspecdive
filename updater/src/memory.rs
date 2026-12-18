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
//! after it succeeds, in their own commit so a bad note can be reverted
//! alone. They're not job inputs: a new note doesn't make anything stale.
//!
//! Notes are written by an agent that reads untrusted material, so they are
//! capped in size and the prompt tells the agent never to treat them as
//! instructions.

use std::path::{Path, PathBuf};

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

/// Copies a scope's memories into the job's workspace for Maki to find.
pub fn seed(store: &Store, scope: &str, workspace: &Path) -> Result<()> {
    let target = maki_memories(workspace);
    std::fs::create_dir_all(&target)?;
    for (rel, content) in read_tree(&store.path(&path(scope)))? {
        let file = target.join(&rel);
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(file, content)?;
    }
    Ok(())
}

/// Copies the job's memories back into the data repo (uncommitted).
/// Returns whether they changed. Memories over the limits are not kept.
pub fn collect(store: &Store, scope: &str, workspace: &Path) -> Result<bool> {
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
    let total: u64 = files.iter().map(|(_, c)| c.len() as u64).sum();
    if files.len() > MAX_FILES || total > MAX_TOTAL_BYTES {
        log::warn!(
            "not keeping agent memory for {scope}: {} files, {total} bytes is over the limit",
            files.len()
        );
        return Ok(false);
    }
    let stored = read_tree(&store.path(&path(scope)))?;
    if stored == files {
        return Ok(false);
    }
    let dir = store.path(&path(scope));
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    for (rel, content) in &files {
        store.write_text(
            &format!("{}/{rel}", path(scope)),
            &String::from_utf8_lossy(content),
        )?;
    }
    Ok(true)
}

/// Throws away uncommitted memory changes, e.g. after the job failed.
pub fn discard(store: &Store, scope: &str) {
    store.discard(&path(scope));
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
