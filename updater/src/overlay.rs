//! MSC overlays: each MSC's conversion is a patch against matrix-spec; its
//! overlay is the semantic diff between the base spec and the base spec with
//! the patch applied. Both steps are deterministic.
//!
//! When the base spec moves, patches are re-applied with `git apply --3way`;
//! only a conflict sends the MSC back to the LLM (by leaving its conversion
//! stale).
//!
//! An MSC that builds on others has its patch and overlay against the base
//! spec with their conversions applied (see `stack`), so that both hold only
//! its own changes. It is refreshed after them, likewise.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::config::Config;
use crate::git::{git, git_with_input};
use crate::hashing::hash_str;
use crate::model::{Conversion, Overlay};
use crate::msc;
use crate::spec::{Spec, diff};
use crate::stack::{self, Stack};
use crate::store::Store;

pub fn conversion_path(number: u32) -> String {
    format!("{}/conversion.toml", msc::dir(number))
}

pub fn patch_path(number: u32) -> String {
    format!("{}/conversion.patch", msc::dir(number))
}

pub fn overlay_path(number: u32) -> String {
    format!("{}/overlay.toml", msc::dir(number))
}

/// A throwaway checkout of matrix-spec at some commit, sharing the
/// submodule's objects (so `git apply --3way` can find the preimages).
pub struct Checkout {
    _dir: tempfile::TempDir,
    pub path: PathBuf,
}

impl Checkout {
    pub fn new(source: &Path, commit: &str) -> Result<Checkout> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("matrix-spec");
        git(
            dir.path(),
            &[
                "clone",
                "-q",
                "--shared",
                "--no-checkout",
                &source.to_string_lossy(),
                "matrix-spec",
            ],
        )?;
        git(&path, &["checkout", "-q", "--detach", commit])?;
        Ok(Checkout { _dir: dir, path })
    }

    /// Applies `patch`, falling back to a three-way merge.
    pub fn apply(&self, patch: &str) -> Result<()> {
        if patch.trim().is_empty() {
            return Ok(());
        }
        git_with_input(
            &self.path,
            &["apply", "--3way", "--whitespace=nowarn", "-"],
            patch.as_bytes(),
        )
        .map(|_| ())
        .context("patch does not apply")?;
        let conflicted = git(&self.path, &["diff", "--name-only", "--diff-filter=U"])?;
        if !conflicted.trim().is_empty() {
            bail!(
                "patch conflicts in {}",
                conflicted.trim().replace('\n', ", ")
            );
        }
        Ok(())
    }

    /// Applies the patches of `stack` and commits them, so that they are
    /// part of the base.
    pub fn stack(&self, stack: &Stack) -> Result<()> {
        if stack.patches.is_empty() {
            return Ok(());
        }
        for patch in &stack.patches {
            self.apply(patch)?;
        }
        git(&self.path, &["add", "-A"])?;
        git(
            &self.path,
            &[
                "-c",
                "user.name=msd",
                "-c",
                "user.email=msd@localhost",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "stack",
            ],
        )?;
        Ok(())
    }

    /// The working tree's changes against its commit, as a patch.
    pub fn diff(&self) -> Result<String> {
        git(&self.path, &["add", "-A"])?;
        git(&self.path, &["diff", "--cached", "--binary", "HEAD"])
    }
}

/// Re-applies conversions whose base is out of date, and recomputes overlays
/// whose patch changed. One commit for the lot: neither needs the LLM.
pub fn refresh_all(
    store: &mut Store,
    config: &Config,
    base: &Spec,
    base_commit: &str,
) -> Result<()> {
    let source = store.path(&config.spec.path);
    let short = &base_commit[..12];
    let mut changed = Vec::new();
    let (mut rebases, mut recomputes) = (0, 0);
    let requires = stack::load(store)?;
    // Conversions up to date by now, which the ones after them can build on.
    let mut current = BTreeMap::new();
    for number in stack::topological(&requires) {
        let Some(mut conversion) = store.read_toml::<Conversion>(&conversion_path(number))? else {
            continue;
        };
        if conversion.blocked {
            continue;
        }
        let stack = match stack::of(&current, &requires, number) {
            Ok(Some(stack)) => Stack::read(store, &stack)?,
            Ok(None) => {
                log::info!("msc/{number}: waiting for the conversions it builds on");
                continue;
            }
            Err(e) => {
                log::error!("msc/{number}: {e:#}");
                continue;
            }
        };
        let patch = store.read_text(&patch_path(number))?.unwrap_or_default();

        let mut dirty = false;
        if conversion.base_commit != base_commit
            || conversion.provenance.inputs.get(stack::INPUT) != stack.hash.as_ref()
        {
            match rebase(&source, &stack, &patch, base_commit) {
                Ok(rebased) => {
                    conversion.base_commit = base_commit.to_owned();
                    conversion.patch_hash = hash_str(&rebased);
                    let inputs = &mut conversion.provenance.inputs;
                    inputs.insert("base".into(), base_commit.to_owned());
                    match &stack.hash {
                        Some(hash) => inputs.insert(stack::INPUT.into(), hash.clone()),
                        None => inputs.remove(stack::INPUT),
                    };
                    store.write_text(&patch_path(number), &rebased)?;
                    store.write_toml(&conversion_path(number), &conversion)?;
                    rebases += 1;
                    dirty = true;
                }
                Err(e) => {
                    // Left stale: the conversion profile will redo it.
                    log::info!("msc/{number}: conversion needs the LLM after a base change: {e:#}");
                    continue;
                }
            }
        }
        current.insert(number, conversion.patch_hash.clone());

        let existing: Option<Overlay> = store.read_toml(&overlay_path(number))?;
        let up_to_date = existing.as_ref().is_some_and(|o| {
            o.patch_hash == conversion.patch_hash
                && o.base_commit == conversion.base_commit
                && o.requires_hash == stack.hash
        });
        if !up_to_date {
            let patch = store.read_text(&patch_path(number))?.unwrap_or_default();
            match compute(&source, base, base_commit, number, &stack, &patch) {
                Ok(overlay) => {
                    store.write_toml(&overlay_path(number), &overlay)?;
                    recomputes += 1;
                    dirty = true;
                }
                Err(e) => log::error!("msc/{number}: computing overlay: {e:#}"),
            }
        }
        if dirty {
            changed.push(msc::dir(number));
        }
    }
    let paths: Vec<&str> = changed.iter().map(String::as_str).collect();
    store.commit(
        &paths,
        &format!(
            "msc: rebase {rebases} conversion(s) onto {short}, recompute {recomputes} overlay(s)"
        ),
    )?;
    Ok(())
}

/// Re-applies `patch` onto `commit` with `stack` applied, returning the
/// patch against that.
pub fn rebase(source: &Path, stack: &Stack, patch: &str, commit: &str) -> Result<String> {
    let checkout = Checkout::new(source, commit)?;
    checkout.stack(stack)?;
    checkout.apply(patch)?;
    checkout.diff()
}

/// The overlay for `patch` against the base spec at `base_commit` (`base`)
/// with `stack` applied.
pub fn compute(
    source: &Path,
    base: &Spec,
    base_commit: &str,
    number: u32,
    stack: &Stack,
    patch: &str,
) -> Result<Overlay> {
    let checkout = Checkout::new(source, base_commit)?;
    checkout.stack(stack)?;
    let stacked = if stack.patches.is_empty() {
        None
    } else {
        Some(Spec::load(&checkout.path).context("loading the spec with the MSCs it builds on")?)
    };
    checkout.apply(patch)?;
    let patched = Spec::load(&checkout.path).context("loading the patched spec")?;
    Ok(Overlay {
        msc: number,
        base_commit: base_commit.to_owned(),
        patch_hash: hash_str(patch),
        requires_hash: stack.hash.clone(),
        change: diff::diff(stacked.as_ref().unwrap_or(base), &patched),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a real matrix-spec checkout in `MSD_TEST_SPEC`.
    #[test]
    fn overlay_of_a_real_patch() {
        let Ok(root) = std::env::var("MSD_TEST_SPEC") else {
            return;
        };
        let root = Path::new(&root);
        let commit = crate::git::head_commit(root).unwrap();
        let base = Spec::load(root).unwrap();

        let checkout = Checkout::new(root, &commit).unwrap();
        let file = checkout.path.join("data/api/client-server/joining.yaml");
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(
            &file,
            text.replacen(
                "                  example: Looking for support\n",
                "                  example: Looking for support\n                  maxLength: 512\n",
                1,
            ),
        )
        .unwrap();
        let patch = checkout.diff().unwrap();
        assert!(patch.contains("maxLength: 512"));

        let overlay = compute(root, &base, &commit, 9999, &Stack::default(), &patch).unwrap();
        assert!(
            overlay.change.iter().any(|c| matches!(c,
            diff::Change::SchemaAdded { anchor, new_json }
                if anchor.operation_id.as_deref() == Some("joinRoomById")
                    && anchor.pointer.ends_with("/properties/reason/maxLength")
                    && new_json == "512")),
            "{:#?}",
            overlay.change
        );

        // Rebasing onto the same commit is a no-op.
        assert_eq!(
            rebase(root, &Stack::default(), &patch, &commit).unwrap(),
            patch
        );

        // A patch on top of it holds, and overlays, only its own changes.
        let stack = Stack {
            hash: Some("a".into()),
            patches: vec![patch],
        };
        let checkout = Checkout::new(root, &commit).unwrap();
        checkout.stack(&stack).unwrap();
        let file = checkout.path.join("data/api/client-server/joining.yaml");
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(
            &file,
            text.replacen("maxLength: 512\n", "maxLength: 1024\n", 1),
        )
        .unwrap();
        let on_top = checkout.diff().unwrap();
        assert!(on_top.contains("-                  maxLength: 512"));

        let overlay = compute(root, &base, &commit, 9998, &stack, &on_top).unwrap();
        assert_eq!(overlay.requires_hash.as_deref(), Some("a"));
        assert!(
            matches!(&overlay.change[..], [diff::Change::SchemaChanged { anchor, old_json, new_json }]
                if anchor.pointer.ends_with("/properties/reason/maxLength")
                    && old_json == "512"
                    && new_json == "1024"),
            "{:#?}",
            overlay.change
        );
        assert_eq!(rebase(root, &stack, &on_top, &commit).unwrap(), on_top);
    }
}
