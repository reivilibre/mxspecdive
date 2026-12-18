//! Re-attaches every stored text anchor to the current text of its document,
//! deterministically. Anchors that can't be found are marked orphaned, for
//! the anchor relocation profile.

use std::collections::BTreeMap;

use anyhow::Result;

use crate::anchor::{self, Anchor, TextAnchor};
use crate::config::Config;
use crate::model::{Ambiguities, Conversion, Divergence, Ticket};
use crate::spec::diff::SPEC_DOCUMENT_PREFIX;
use crate::store::Store;

/// Current document texts, loaded on demand.
pub struct Documents<'a> {
    store: &'a Store,
    spec_path: String,
    cache: BTreeMap<String, Option<String>>,
}

impl<'a> Documents<'a> {
    pub fn new(store: &'a Store, config: &Config) -> Documents<'a> {
        Documents {
            store,
            spec_path: config.spec.path.clone(),
            cache: BTreeMap::new(),
        }
    }

    pub fn get(&mut self, document: &str) -> Option<&str> {
        if !self.cache.contains_key(document) {
            let text = match document.strip_prefix(SPEC_DOCUMENT_PREFIX) {
                Some(path) => {
                    std::fs::read_to_string(self.store.path(&self.spec_path).join(path)).ok()
                }
                None => self.store.read_text(document).ok().flatten(),
            };
            self.cache.insert(document.to_owned(), text);
        }
        self.cache[document].as_deref()
    }
}

/// Re-attaches `anchor`; returns whether it changed.
fn reattach(documents: &mut Documents, anchor: &mut TextAnchor) -> bool {
    match documents.get(&anchor.document) {
        Some(text) => anchor::reattach(text, anchor),
        None => {
            let changed = !anchor.orphaned;
            anchor.orphaned = true;
            changed
        }
    }
}

/// Every file holding text anchors, as data repo paths.
pub fn anchored_files(store: &Store) -> Result<Vec<String>> {
    let mut files = Vec::new();
    for name in store.list_dir("msc")? {
        for file in ["ambiguities.toml", "conversion.toml"] {
            let rel = format!("msc/{name}/{file}");
            if store.exists(&rel) {
                files.push(rel);
            }
        }
    }
    collect_named(store, "spec-review", "ambiguities.toml", &mut files)?;
    for implementation in store.list_dir("divergence")? {
        for name in store.list_dir(&format!("divergence/{implementation}"))? {
            files.push(format!("divergence/{implementation}/{name}"));
        }
    }
    collect_tomls(store, "tickets", &mut files)?;
    Ok(files)
}

/// Files called `name` anywhere under `dir`.
fn collect_named(store: &Store, dir: &str, name: &str, out: &mut Vec<String>) -> Result<()> {
    for entry in store.list_dir(dir)? {
        let rel = format!("{dir}/{entry}");
        if entry == name {
            out.push(rel);
        } else if store.path(&rel).is_dir() {
            collect_named(store, &rel, name, out)?;
        }
    }
    Ok(())
}

fn collect_tomls(store: &Store, dir: &str, out: &mut Vec<String>) -> Result<()> {
    for name in store.list_dir(dir)? {
        let rel = format!("{dir}/{name}");
        if name.ends_with(".toml") {
            out.push(rel);
        } else if store.path(&rel).is_dir() {
            collect_tomls(store, &rel, out)?;
        }
    }
    Ok(())
}

/// Applies `f` to every text anchor in the file at `rel`, rewriting it if
/// any changed. Returns whether it did.
pub fn for_each_anchor(
    store: &Store,
    rel: &str,
    mut f: impl FnMut(&mut TextAnchor) -> bool,
) -> Result<bool> {
    let mut changed = false;
    if rel.ends_with("/ambiguities.toml") {
        let Some(mut file) = store.read_toml::<Ambiguities>(rel)? else {
            return Ok(false);
        };
        for ambiguity in &mut file.ambiguity {
            if let Some(Anchor::Text(anchor)) = &mut ambiguity.anchor {
                changed |= f(anchor);
            }
        }
        if changed {
            store.write_toml(rel, &file)?;
        }
    } else if rel.ends_with("/conversion.toml") {
        let Some(mut file) = store.read_toml::<Conversion>(rel)? else {
            return Ok(false);
        };
        for block in &mut file.block {
            if let Anchor::Text(anchor) = &mut block.anchor {
                changed |= f(anchor);
            }
        }
        if changed {
            store.write_toml(rel, &file)?;
        }
    } else if rel.starts_with("divergence/") {
        let Some(mut file) = store.read_toml::<Divergence>(rel)? else {
            return Ok(false);
        };
        if let Some(Anchor::Text(anchor)) = &mut file.anchor {
            changed |= f(anchor);
        }
        if changed {
            store.write_toml(rel, &file)?;
        }
    } else if rel.starts_with("tickets/") {
        let Some(mut file) = store.read_toml::<Ticket>(rel)? else {
            return Ok(false);
        };
        for link in file.correlation.iter_mut().flat_map(|c| &mut c.link) {
            if let Some(Anchor::Text(anchor)) = &mut link.anchor {
                changed |= f(anchor);
            }
        }
        if changed {
            store.write_toml(rel, &file)?;
        }
    }
    Ok(changed)
}

pub fn reanchor_all(store: &mut Store, config: &Config) -> Result<()> {
    let files = anchored_files(store)?;
    let mut changed_files = Vec::new();
    {
        let mut documents = Documents::new(store, config);
        for rel in &files {
            if for_each_anchor(store, rel, |anchor| reattach(&mut documents, anchor))? {
                changed_files.push(rel.as_str());
            }
        }
    }
    if !changed_files.is_empty() {
        store.commit(
            &changed_files,
            &format!(
                "anchors: re-attach {} file(s) to current text",
                changed_files.len()
            ),
        )?;
    }
    Ok(())
}
