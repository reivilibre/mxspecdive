//! The data repo: deterministic file writes, one commit per completed job.
//!
//! Jobs run in parallel share one store. They write disjoint files, so file
//! writes need no lock (and are atomic renames anyway), but git keeps one
//! index for the checkout: every git command that touches it runs under the
//! store's lock, so a commit only ever holds the paths it was given.
//!
//! Every file is written from a typed value with a stable field order (struct
//! order, `BTreeMap` for maps, and callers sort their lists), so a run that
//! changes nothing produces no diff.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::git::{git, git_ok};

pub struct Store {
    root: PathBuf,
    push: bool,
    push_every_commits: u32,
    /// Commits not pushed yet. Held for every git command that touches
    /// the index.
    unpushed_commits: Mutex<u32>,
}

impl Store {
    pub fn open(root: &Path, push: bool, push_every_commits: u32) -> Result<Store> {
        let root = root
            .canonicalize()
            .with_context(|| format!("opening data repo {}", root.display()))?;
        Ok(Store {
            root,
            push,
            push_every_commits,
            unpushed_commits: Mutex::new(0),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    pub fn exists(&self, rel: &str) -> bool {
        self.path(rel).exists()
    }

    pub fn read_text(&self, rel: &str) -> Result<Option<String>> {
        match std::fs::read_to_string(self.path(rel)) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).with_context(|| format!("reading {rel}")),
        }
    }

    pub fn read_toml<T: DeserializeOwned>(&self, rel: &str) -> Result<Option<T>> {
        match self.read_text(rel)? {
            Some(text) => Ok(Some(
                toml::from_str(&text).with_context(|| format!("parsing {rel}"))?,
            )),
            None => Ok(None),
        }
    }

    /// Writes `text` to `rel` if it differs. Returns whether it changed.
    pub fn write_text(&self, rel: &str, text: &str) -> Result<bool> {
        if self.read_text(rel)?.as_deref() == Some(text) {
            return Ok(false);
        }
        let path = self.path(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let temporary = path.with_extension("msd-tmp");
        std::fs::write(&temporary, text).with_context(|| format!("writing {rel}"))?;
        std::fs::rename(&temporary, &path)?;
        Ok(true)
    }

    pub fn write_toml<T: Serialize>(&self, rel: &str, value: &T) -> Result<bool> {
        self.write_text(rel, &to_toml(value)?)
    }

    pub fn write_json<T: Serialize>(&self, rel: &str, value: &T) -> Result<bool> {
        let mut text = serde_json::to_string_pretty(value)?;
        text.push('\n');
        self.write_text(rel, &text)
    }

    pub fn remove(&self, rel: &str) -> Result<bool> {
        match std::fs::remove_file(self.path(rel)) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e).with_context(|| format!("removing {rel}")),
        }
    }

    /// Names of the entries in directory `rel`, sorted; empty if it doesn't
    /// exist.
    pub fn list_dir(&self, rel: &str) -> Result<Vec<String>> {
        let mut names = Vec::new();
        match std::fs::read_dir(self.path(rel)) {
            Ok(entries) => {
                for entry in entries {
                    names.push(entry?.file_name().to_string_lossy().into_owned());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("listing {rel}")),
        }
        names.sort();
        Ok(names)
    }

    /// Commits whatever changed under `paths` as one commit. Returns whether
    /// there was anything to commit.
    pub fn commit(&self, paths: &[&str], message: &str) -> Result<bool> {
        let mut unpushed = self.lock();
        // `git add` rejects paths that match nothing: skip those that neither
        // exist nor are tracked.
        let mut add = vec!["add", "-A", "--"];
        for path in paths {
            if self.path(path).exists()
                || !git(&self.root, &["ls-files", "--", path])?
                    .trim()
                    .is_empty()
            {
                add.push(path);
            }
        }
        if add.len() == 3 {
            return Ok(false);
        }
        git(&self.root, &add)?;
        if git(&self.root, &["diff", "--cached", "--name-only"])?
            .trim()
            .is_empty()
        {
            return Ok(false);
        }
        git(&self.root, &["commit", "-q", "-m", message])?;
        log::info!("committed: {message}");
        *unpushed += 1;
        if *unpushed >= self.push_every_commits {
            self.push_locked(&mut unpushed)?;
        }
        Ok(true)
    }

    /// Throws away uncommitted changes under `rel`.
    pub fn discard(&self, rel: &str) {
        let _unpushed = self.lock();
        let _ = git_ok(&self.root, &["checkout", "HEAD", "--", rel]);
        let _ = git_ok(&self.root, &["clean", "-fdq", "--", rel]);
    }

    pub fn push(&self) -> Result<()> {
        self.push_locked(&mut self.lock())
    }

    fn push_locked(&self, unpushed: &mut u32) -> Result<()> {
        if !self.push || *unpushed == 0 {
            return Ok(());
        }
        git(&self.root, &["push", "-q", "origin", "HEAD"])?;
        log::info!("pushed {unpushed} commit(s)");
        *unpushed = 0;
        Ok(())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, u32> {
        // A panic mid-commit leaves nothing a later commit can't cope with.
        self.unpushed_commits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Serialises `value` as TOML, always ending in exactly one newline.
pub fn to_toml<T: Serialize>(value: &T) -> Result<String> {
    let mut text = toml::to_string_pretty(value)?;
    while text.ends_with("\n\n") {
        text.pop();
    }
    if !text.ends_with('\n') {
        text.push('\n');
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn temporary_repo() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q"]).unwrap();
        git(dir.path(), &["config", "user.name", "Test"]).unwrap();
        git(dir.path(), &["config", "user.email", "test@example.org"]).unwrap();
        let store = Store::open(dir.path(), false, 10).unwrap();
        (dir, store)
    }

    #[test]
    fn rewriting_the_same_value_is_a_no_op() {
        let (_dir, store) = temporary_repo();
        let value: BTreeMap<&str, u32> = [("b", 2), ("a", 1)].into();
        assert!(store.write_toml("x/y.toml", &value).unwrap());
        assert!(store.commit(&["x"], "first").unwrap());
        assert!(!store.write_toml("x/y.toml", &value).unwrap());
        assert!(!store.commit(&["x"], "second").unwrap());
        assert_eq!(
            store.read_text("x/y.toml").unwrap().unwrap(),
            "a = 1\nb = 2\n"
        );
    }

    #[test]
    fn parallel_commits_hold_only_their_own_paths() {
        let (dir, store) = temporary_repo();
        std::thread::scope(|scope| {
            for i in 0..8 {
                let store = &store;
                scope.spawn(move || {
                    store.write_text(&format!("job{i}/out.txt"), "x").unwrap();
                    assert!(
                        store
                            .commit(&[&format!("job{i}")], &format!("job {i}"))
                            .unwrap()
                    );
                });
            }
        });
        for i in 0..8 {
            let files = git(
                dir.path(),
                &[
                    "log",
                    "--format=",
                    "--name-only",
                    "--grep",
                    &format!("^job {i}$"),
                ],
            )
            .unwrap();
            assert_eq!(files.trim(), format!("job{i}/out.txt"));
        }
    }

    #[test]
    fn commit_tolerates_missing_paths() {
        let (_dir, store) = temporary_repo();
        store.write_text("a.txt", "a").unwrap();
        assert!(store.commit(&["a.txt", "missing"], "add").unwrap());
        store.remove("a.txt").unwrap();
        assert!(store.commit(&["a.txt", "missing"], "remove").unwrap());
        assert!(!store.commit(&["missing"], "nothing").unwrap());
    }
}
