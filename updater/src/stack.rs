//! MSCs that build on others: a conversion's `requires` are converted first,
//! and its patch applies on top of theirs (each on top of its own
//! requirements' in turn).

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, bail};

use crate::hashing::hash_str;
use crate::model::Conversion;
use crate::msc;
use crate::overlay::{conversion_path, patch_path};
use crate::store::Store;

/// The provenance input recording which conversions a patch applies on top
/// of.
pub const INPUT: &str = "requires";

/// Every included MSC's direct requirements.
pub type Requires = BTreeMap<u32, Vec<u32>>;

/// Every included MSC's requirements, as its conversion records them, less
/// MSCs that are no longer included (merged into the spec, or closed): the
/// base spec stands in for those.
pub fn load(store: &Store) -> Result<Requires> {
    let included: Vec<u32> = msc::included(store)?.iter().map(|m| m.number).collect();
    let mut requires = Requires::new();
    for &number in &included {
        let direct = store
            .read_toml::<Conversion>(&conversion_path(number))?
            .map(|c| c.requires)
            .unwrap_or_default()
            .into_iter()
            .filter(|r| *r != number && included.contains(r))
            .collect();
        requires.insert(number, direct);
    }
    Ok(requires)
}

/// The MSCs `number` builds on, directly or not, each after the ones it
/// builds on: the order their patches apply in.
pub fn order(requires: &Requires, number: u32) -> Result<Vec<u32>> {
    fn visit(
        requires: &Requires,
        number: u32,
        path: &mut Vec<u32>,
        out: &mut Vec<u32>,
    ) -> Result<()> {
        for &r in requires.get(&number).into_iter().flatten() {
            if path.contains(&r) {
                bail!("MSC{r} ends up building on itself");
            }
            if out.contains(&r) {
                continue;
            }
            path.push(r);
            visit(requires, r, path, out)?;
            path.pop();
            out.push(r);
        }
        Ok(())
    }
    let mut out = Vec::new();
    visit(requires, number, &mut vec![number], &mut out)?;
    Ok(out)
}

/// Every MSC in `requires`, each after the ones it builds on. MSCs in a cycle
/// come in no particular order.
pub fn topological(requires: &Requires) -> Vec<u32> {
    fn visit(requires: &Requires, number: u32, seen: &mut BTreeSet<u32>, out: &mut Vec<u32>) {
        if !seen.insert(number) {
            return;
        }
        for &r in requires.get(&number).into_iter().flatten() {
            visit(requires, r, seen, out);
        }
        out.push(number);
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for &number in requires.keys() {
        visit(requires, number, &mut seen, &mut out);
    }
    out
}

/// What a stack of conversions (number and patch hash, in order) is recorded
/// as: `None` for no stack at all.
pub fn hash(stack: &[(u32, String)]) -> Option<String> {
    (!stack.is_empty()).then(|| {
        hash_str(
            &stack
                .iter()
                .map(|(number, patch_hash)| format!("{number} {patch_hash}\n"))
                .collect::<String>(),
        )
    })
}

/// The conversions that are up to date with `base_commit` and with the
/// conversions they build on, by MSC, with their patch hashes.
pub fn current(
    store: &Store,
    requires: &Requires,
    base_commit: &str,
) -> Result<BTreeMap<u32, String>> {
    let mut current = BTreeMap::new();
    for number in topological(requires) {
        let Some(conversion) = store.read_toml::<Conversion>(&conversion_path(number))? else {
            continue;
        };
        if conversion.blocked || conversion.base_commit != base_commit {
            continue;
        }
        let Some(stack) = of(&current, requires, number)? else {
            continue;
        };
        if conversion.provenance.inputs.get(INPUT) == hash(&stack).as_ref() {
            current.insert(number, conversion.patch_hash);
        }
    }
    Ok(current)
}

/// `number`'s stack (number and patch hash, in order), if every conversion
/// in it is in `current`.
pub fn of(
    current: &BTreeMap<u32, String>,
    requires: &Requires,
    number: u32,
) -> Result<Option<Vec<(u32, String)>>> {
    Ok(order(requires, number)?
        .into_iter()
        .map(|r| current.get(&r).map(|h| (r, h.clone())))
        .collect())
}

/// The conversions a patch applies on top of.
#[derive(Debug, Default)]
pub struct Stack {
    /// As recorded in provenance; `None` for no stack at all.
    pub hash: Option<String>,
    /// Their patches, in order.
    pub patches: Vec<String>,
}

impl Stack {
    /// Reads the patches of `stack` (as from [`of`]).
    pub fn read(store: &Store, stack: &[(u32, String)]) -> Result<Stack> {
        let mut patches = Vec::new();
        for (number, _) in stack {
            patches.push(store.read_text(&patch_path(*number))?.unwrap_or_default());
        }
        Ok(Stack {
            hash: hash(stack),
            patches,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn requires(pairs: &[(u32, &[u32])]) -> Requires {
        pairs.iter().map(|(n, r)| (*n, r.to_vec())).collect()
    }

    #[test]
    fn orders_requirements_before_their_dependents() {
        let r = requires(&[(1, &[]), (2, &[1]), (3, &[2, 1]), (4, &[3, 5]), (5, &[1])]);
        assert_eq!(order(&r, 1).unwrap(), Vec::<u32>::new());
        assert_eq!(order(&r, 2).unwrap(), vec![1]);
        assert_eq!(order(&r, 3).unwrap(), vec![1, 2]);
        assert_eq!(order(&r, 4).unwrap(), vec![1, 2, 3, 5]);
    }

    #[test]
    fn order_refuses_cycles() {
        let r = requires(&[(1, &[2]), (2, &[3]), (3, &[1]), (4, &[1])]);
        assert!(order(&r, 1).is_err());
        assert!(order(&r, 4).is_err());
        assert!(order(&requires(&[(1, &[1])]), 1).is_err());
    }

    #[test]
    fn topological_puts_everything_after_its_requirements() {
        let r = requires(&[(1, &[3]), (2, &[]), (3, &[2]), (4, &[1, 2])]);
        assert_eq!(topological(&r), vec![2, 3, 1, 4]);
        // Cycles still come out, once each.
        let mut cyclic = topological(&requires(&[(1, &[2]), (2, &[1]), (3, &[])]));
        cyclic.sort();
        assert_eq!(cyclic, vec![1, 2, 3]);
    }

    #[test]
    fn hashes_stacks() {
        assert_eq!(hash(&[]), None);
        let a = hash(&[(1, "x".into())]).unwrap();
        assert_ne!(Some(a.clone()), hash(&[(1, "y".into())]));
        assert_ne!(Some(a.clone()), hash(&[(2, "x".into())]));
        assert_ne!(Some(a), hash(&[(1, "x".into()), (2, "x".into())]));
    }

    #[test]
    fn stacks_need_every_requirement_current() {
        let r = requires(&[(1, &[]), (2, &[1]), (3, &[2])]);
        let current = BTreeMap::from([(1, "a".to_owned())]);
        assert_eq!(of(&current, &r, 1).unwrap(), Some(vec![]));
        assert_eq!(of(&current, &r, 2).unwrap(), Some(vec![(1, "a".into())]));
        assert_eq!(of(&current, &r, 3).unwrap(), None);
    }
}
