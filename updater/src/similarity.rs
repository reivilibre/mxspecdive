//! Grouping similar texts: each is a bag of words weighted by TF-IDF, and
//! texts are compared by the cosine of their weights.

use std::collections::BTreeMap;

/// The words of `text` worth comparing: lowercased, and at least three
/// letters or digits long.
pub fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .map(str::to_lowercase)
        .collect()
}

/// Splits items, given by their terms, into groups of at most `size`. Each
/// group is led by the first item left over and filled with those most
/// similar to it, the earliest first on a tie. Members are in order.
pub fn group(items: &[Vec<String>], size: usize) -> Vec<Vec<usize>> {
    let vectors = weigh(items);
    let mut left: Vec<usize> = (0..items.len()).collect();
    let mut groups = Vec::new();
    while !left.is_empty() {
        let lead = left.remove(0);
        let mut nearest: Vec<(f64, usize)> = left
            .iter()
            .map(|&i| (dot(&vectors[lead], &vectors[i]), i))
            .collect();
        // Stable, so ties keep their order.
        nearest.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut members = vec![lead];
        members.extend(nearest.iter().take(size.saturating_sub(1)).map(|&(_, i)| i));
        members.sort();
        left.retain(|i| !members.contains(i));
        groups.push(members);
    }
    groups
}

/// A unit vector of term weights, sorted by term.
type Vector = Vec<(usize, f64)>;

/// Each item's terms as a unit vector of TF-IDF weights: sublinear term
/// frequency, and smoothed inverse document frequency.
fn weigh(items: &[Vec<String>]) -> Vec<Vector> {
    let mut ids = BTreeMap::new();
    let counts: Vec<BTreeMap<usize, u32>> = items
        .iter()
        .map(|terms| {
            let mut counts = BTreeMap::new();
            for term in terms {
                let next = ids.len();
                *counts
                    .entry(*ids.entry(term.as_str()).or_insert(next))
                    .or_default() += 1;
            }
            counts
        })
        .collect();
    let mut documents = vec![0u32; ids.len()];
    for counts in &counts {
        for &id in counts.keys() {
            documents[id] += 1;
        }
    }
    let n = items.len() as f64;
    counts
        .into_iter()
        .map(|counts| {
            let mut vector: Vector = counts
                .into_iter()
                .map(|(id, count)| {
                    let idf = ((1.0 + n) / (1.0 + f64::from(documents[id]))).ln() + 1.0;
                    (id, (1.0 + f64::from(count).ln()) * idf)
                })
                .collect();
            let norm = vector.iter().map(|(_, w)| w * w).sum::<f64>().sqrt();
            if norm > 0.0 {
                for (_, w) in &mut vector {
                    *w /= norm;
                }
            }
            vector
        })
        .collect()
}

/// The cosine similarity of two unit vectors.
fn dot(a: &Vector, b: &Vector) -> f64 {
    let (mut i, mut j, mut sum) = (0, 0, 0.0);
    while i < a.len() && j < b.len() {
        match a[i].0.cmp(&b[j].0) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                sum += a[i].1 * b[j].1;
                i += 1;
                j += 1;
            }
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terms(texts: &[&str]) -> Vec<Vec<String>> {
        texts.iter().map(|t| words(t)).collect()
    }

    #[test]
    fn words_are_lowercase_and_skip_short_ones() {
        assert_eq!(
            words("Sliding-sync: the m.room.member ID is OK"),
            ["sliding", "sync", "the", "room", "member"]
        );
    }

    #[test]
    fn similar_texts_go_together() {
        let texts = terms(&[
            "Sliding sync drops timeline events when the limit is hit",
            "Push rules ignore encrypted rooms",
            "Timeline events go missing over sliding sync",
            "Encrypted rooms never match push rules for mentions",
        ]);
        assert_eq!(group(&texts, 2), [vec![0, 2], vec![1, 3]]);
    }

    #[test]
    fn unrelated_texts_are_grouped_in_order() {
        let texts = terms(&["alpha", "bravo", "charlie", "delta", "echo"]);
        assert_eq!(group(&texts, 2), [vec![0, 1], vec![2, 3], vec![4]]);
    }
}
