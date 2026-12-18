//! Source repositories, tracked as submodules of the data repo so that every
//! run is pinned to exact commits.
//!
//! TODO: make these `--filter=blob:none` submodules once the playpen no longer
//! needs full history offline (see TODO.md).

use anyhow::Result;

use crate::config::{Config, SourceRepo};
use crate::forge::Forges;
use crate::git::{git, git_ok, head_commit};
use crate::model::{SourceEntry, SourceIndex};
use crate::store::Store;

/// Brings every source up to date with its branch, one commit per source.
pub fn bump_all(store: &mut Store, config: &Config, forges: &mut Forges) -> Result<()> {
    bump(store, "matrix-spec", &config.spec)?;
    bump(store, "matrix-spec-proposals", &config.mscs.source)?;
    fetch_pull_requests(store, &config.mscs.source, forges)?;
    for implementation in &config.implementations {
        bump(store, &implementation.id, &implementation.source)?;
    }
    write_index(store, config)
}

pub const INDEX: &str = "sources.toml";

fn write_index(store: &mut Store, config: &Config) -> Result<()> {
    let mut entries = vec![
        (
            "matrix-spec",
            "Matrix specification",
            "spec",
            &config.spec,
            false,
        ),
        (
            "matrix-spec-proposals",
            "Matrix spec proposals",
            "proposals",
            &config.mscs.source,
            false,
        ),
    ];
    for implementation in &config.implementations {
        entries.push((
            &implementation.id,
            &implementation.name,
            &implementation.kind,
            &implementation.source,
            true,
        ));
    }
    let mut index = SourceIndex { source: Vec::new() };
    for (id, name, kind, source, implementation) in entries {
        let checkout = store.path(&source.path);
        let commit = head_commit(&checkout)?;
        let mentioned_mscs = implementation.then(|| {
            crate::jobs::divergence::mentioned_mscs(&checkout, &commit)
                .into_iter()
                .collect()
        });
        index.source.push(SourceEntry {
            mentioned_mscs,
            id: id.to_owned(),
            name: name.to_owned(),
            kind: kind.to_owned(),
            repository: source.repo.clone_url(),
            branch: source.branch.clone(),
            version: describe(store, source, &commit),
            commit,
        });
    }
    store.write_toml(INDEX, &index)?;
    store.commit(&[INDEX], "sources: refresh index")?;
    Ok(())
}

/// Adds the submodule if needed, then updates it to the tip of its branch.
pub fn bump(store: &mut Store, name: &str, source: &SourceRepo) -> Result<()> {
    let root = store.root().to_owned();
    let registered = git_ok(
        &root,
        &[
            "config",
            "-f",
            ".gitmodules",
            &format!("submodule.{}.path", source.path),
        ],
    )
    .is_some();
    if registered {
        git(
            &root,
            &["submodule", "update", "--init", "--", &source.path],
        )?;
        git(
            &root,
            &["submodule", "update", "--remote", "--", &source.path],
        )?;
    } else {
        log::info!("adding submodule {} at {}", source.repo.slug, source.path);
        git(
            &root,
            &[
                "submodule",
                "add",
                "-b",
                &source.branch,
                "--name",
                &source.path,
                &source.repo.clone_url(),
                &source.path,
            ],
        )?;
    }
    let commit = head_commit(&store.path(&source.path))?;
    store.commit(
        &[&source.path, ".gitmodules"],
        &format!("sources: bump {name} to {}", &commit[..12]),
    )?;
    Ok(())
}

/// Fetches every pull request's head, which gets every MSC's text without
/// touching the API rate limit.
fn fetch_pull_requests(store: &Store, source: &SourceRepo, forges: &mut Forges) -> Result<()> {
    let refspec = forges.for_repo(&source.repo).pull_request_refspec();
    git(
        &store.path(&source.path),
        &["fetch", "-q", "origin", refspec],
    )?;
    Ok(())
}

/// A human-readable version for `commit`, e.g. `v1.120.0-12-gabcdef0`.
pub fn describe(store: &Store, source: &SourceRepo, commit: &str) -> Option<String> {
    git_ok(&store.path(&source.path), &["describe", "--tags", commit]).map(|s| s.trim().to_owned())
}

/// The git directory of a submodule (under the data repo's `.git/modules`).
pub fn git_dir(store: &Store, source: &SourceRepo) -> Result<std::path::PathBuf> {
    Ok(git(
        &store.path(&source.path),
        &["rev-parse", "--absolute-git-dir"],
    )?
    .trim()
    .into())
}
