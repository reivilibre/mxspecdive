//! Anchors that tie annotations to places in documents and schemas.
//!
//! Text anchors follow the W3C Web Annotation / Hypothesis approach: a quote
//! selector (prefix, exact, suffix) plus a position hint. When the document
//! changes, they are re-attached by exact then fuzzy matching; only anchors
//! that can't be re-attached ("orphans") need an LLM. Schema anchors are an
//! operation (or event) plus a JSON Pointer, which are stable on their own.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Characters of context kept either side of a quote.
pub const CONTEXT_CHARS: usize = 32;

/// Lowest score at which a fuzzy match is accepted.
const FUZZY_THRESHOLD: f64 = 0.75;

/// Quotes shorter than this are only ever matched exactly.
const MIN_FUZZY_CHARS: usize = 12;

/// A quote from a document (a W3C Web Annotation quote selector plus a
/// position hint).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TextAnchor {
    /// The document quoted: a data repo path such as `msc/4186/text.md`, or
    /// `spec:<path>` for a file in the matrix-spec checkout.
    pub document: String,
    /// ID of the heading the quote sits under, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    /// Up to 32 characters before the quote.
    pub prefix: String,
    /// The quoted text, verbatim from the document's source (markdown).
    pub exact: String,
    /// Up to 32 characters after the quote.
    pub suffix: String,
    /// Byte offset of `exact` when the anchor was last attached.
    pub start: usize,
    /// Set when the anchor could not be re-attached to the current document.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub orphaned: bool,
}

/// A place in an endpoint's or event's schema.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SchemaAnchor {
    /// For endpoints: the API (`client-server`, `server-server`, ...) and
    /// operation ID. For events: the event schema name (`m.room.member`,
    /// `m.room.message$m.text`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api: Option<String>,
    /// See `api`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation_id: Option<String>,
    /// See `api`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    /// JSON Pointer into the resolved operation or event schema.
    pub pointer: String,
}

/// Where an annotation applies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Anchor {
    Text(TextAnchor),
    Schema(SchemaAnchor),
}

/// Where a quote was found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Match {
    pub start: usize,
    pub end: usize,
    /// 1.0 for an exact match.
    pub score: f64,
}

/// Builds an anchor quoting `text[start..end]`.
pub fn quote(document: &str, text: &str, start: usize, end: usize) -> TextAnchor {
    TextAnchor {
        document: document.to_owned(),
        heading: None,
        prefix: tail_chars(&text[..start], CONTEXT_CHARS).to_owned(),
        exact: text[start..end].to_owned(),
        suffix: head_chars(&text[end..], CONTEXT_CHARS).to_owned(),
        start,
        orphaned: false,
    }
}

/// Finds an anchor's quote in `text`, exactly if possible, else fuzzily.
pub fn locate(text: &str, anchor: &TextAnchor) -> Option<Match> {
    if anchor.exact.is_empty() {
        return None;
    }
    let exact_hits: Vec<usize> = text.match_indices(&anchor.exact).map(|(i, _)| i).collect();
    if !exact_hits.is_empty() {
        let len = anchor.exact.len();
        let best = exact_hits
            .into_iter()
            .map(|start| (start, rank(text, anchor, start, start + len, 1.0)))
            .max_by(|a, b| a.1.total_cmp(&b.1))?;
        return Some(Match {
            start: best.0,
            end: best.0 + len,
            score: 1.0,
        });
    }
    locate_fuzzy(text, anchor)
}

fn locate_fuzzy(text: &str, anchor: &TextAnchor) -> Option<Match> {
    let exact_chars = anchor.exact.chars().count();
    if exact_chars < MIN_FUZZY_CHARS {
        return None;
    }
    let mut words = anchor.exact.split_whitespace();
    let first = words.next()?;
    let last = words.next_back().unwrap_or(first);

    // Candidate windows run from an occurrence of the first word to the end
    // of an occurrence of the last, at a plausible length; failing that, from
    // the first word at the original length.
    let starts: Vec<usize> = text.match_indices(first).map(|(i, _)| i).collect();
    let ends: Vec<usize> = text
        .match_indices(last)
        .map(|(i, _)| i + last.len())
        .collect();
    let min_len = anchor.exact.len() * 7 / 10;
    let max_len = anchor.exact.len() * 14 / 10;
    let mut windows = Vec::new();
    for &start in &starts {
        let before = windows.len();
        for &end in &ends {
            if end > start && (min_len..=max_len).contains(&(end - start)) {
                windows.push((start, end));
            }
        }
        if windows.len() == before {
            windows.push((start, floor_char_boundary(text, start + anchor.exact.len())));
        }
    }
    for &end in &ends {
        if !starts.iter().any(|&s| s < end && end - s <= max_len) {
            let start = ceil_char_boundary(text, end.saturating_sub(anchor.exact.len()));
            windows.push((start, end));
        }
    }

    windows
        .into_iter()
        .take(2000)
        .filter_map(|(start, end)| {
            let similarity = strsim::normalized_levenshtein(&anchor.exact, &text[start..end]);
            (similarity >= FUZZY_THRESHOLD).then_some(Match {
                start,
                end,
                score: similarity,
            })
        })
        .max_by(|a, b| {
            rank(text, anchor, a.start, a.end, a.score)
                .total_cmp(&rank(text, anchor, b.start, b.end, b.score))
        })
}

/// Orders candidate matches: quote similarity first, then how well the
/// surrounding context agrees, then closeness to the position hint.
fn rank(text: &str, anchor: &TextAnchor, start: usize, end: usize, similarity: f64) -> f64 {
    let prefix = tail_chars(&text[..start], CONTEXT_CHARS);
    let suffix = head_chars(&text[end..], CONTEXT_CHARS);
    let context = (strsim::normalized_levenshtein(prefix, &anchor.prefix)
        + strsim::normalized_levenshtein(suffix, &anchor.suffix))
        / 2.0;
    let distance = start.abs_diff(anchor.start) as f64;
    let closeness = 1.0 / (1.0 + distance / 1000.0);
    similarity * 10.0 + context + closeness * 0.01
}

/// Re-attaches `anchor` to `text`, refreshing its context and position.
/// Returns whether anything changed; marks it orphaned if it can't be found.
pub fn reattach(text: &str, anchor: &mut TextAnchor) -> bool {
    match locate(text, anchor) {
        Some(found) => {
            let mut fresh = quote(&anchor.document, text, found.start, found.end);
            fresh.heading = anchor.heading.clone();
            let changed = fresh != *anchor;
            *anchor = fresh;
            changed
        }
        None => {
            let changed = !anchor.orphaned;
            anchor.orphaned = true;
            changed
        }
    }
}

fn tail_chars(text: &str, count: usize) -> &str {
    match text.char_indices().rev().nth(count.saturating_sub(1)) {
        Some((i, _)) if count > 0 => &text[i..],
        _ if count == 0 => "",
        _ => text,
    }
}

fn head_chars(text: &str, count: usize) -> &str {
    match text.char_indices().nth(count) {
        Some((i, _)) => &text[..i],
        None => text,
    }
}

fn floor_char_boundary(text: &str, mut index: usize) -> usize {
    if index >= text.len() {
        return text.len();
    }
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn ceil_char_boundary(text: &str, mut index: usize) -> usize {
    while index < text.len() && !text.is_char_boundary(index) {
        index += 1;
    }
    index
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "# Intro\n\nThe server MUST reject names longer than 255 bytes.\n\n\
                        Clients SHOULD display the name.\n\nThe server MUST reject names \
                        longer than 255 bytes.\n";

    fn find(text: &str, needle: &str) -> usize {
        text.find(needle).unwrap()
    }

    #[test]
    fn quote_captures_context() {
        let start = find(TEXT, "Clients");
        let anchor = quote("doc.md", TEXT, start, start + "Clients SHOULD".len());
        assert_eq!(anchor.exact, "Clients SHOULD");
        assert!(anchor.prefix.ends_with("255 bytes.\n\n"));
        assert!(anchor.suffix.starts_with(" display the name."));
        assert_eq!(anchor.prefix.chars().count(), CONTEXT_CHARS);
        assert_eq!(anchor.start, start);
        assert!(!anchor.orphaned);
    }

    #[test]
    fn exact_match_at_hint() {
        let start = find(TEXT, "Clients");
        let anchor = quote("doc.md", TEXT, start, start + 14);
        let found = locate(TEXT, &anchor).unwrap();
        assert_eq!(
            (found.start, found.end, found.score),
            (start, start + 14, 1.0)
        );
    }

    #[test]
    fn repeated_quote_is_disambiguated_by_context_and_hint() {
        let second = TEXT.rfind("The server MUST").unwrap();
        let anchor = quote("doc.md", TEXT, second, second + 15);
        // Shift everything along: the hint is now wrong, context still right.
        let moved = format!("Preamble.\n\n{TEXT}");
        let found = locate(&moved, &anchor).unwrap();
        assert_eq!(found.start, second + "Preamble.\n\n".len());
    }

    #[test]
    fn fuzzy_match_survives_small_edits() {
        let start = find(TEXT, "Clients");
        let end = start + "Clients SHOULD display the name.".len();
        let anchor = quote("doc.md", TEXT, start, end);
        let edited = TEXT.replace(
            "Clients SHOULD display the name.",
            "Clients SHOULD display the room name.",
        );
        let found = locate(&edited, &anchor).unwrap();
        assert!(found.score < 1.0 && found.score >= FUZZY_THRESHOLD);
        assert_eq!(&edited[found.start..found.start + 7], "Clients");
        assert!(edited[found.start..found.end].ends_with("name."));
    }

    #[test]
    fn unrelated_text_orphans_the_anchor() {
        let start = find(TEXT, "Clients");
        let mut anchor = quote("doc.md", TEXT, start, start + 32);
        let changed = reattach(
            "Something else entirely, with no overlap at all.",
            &mut anchor,
        );
        assert!(changed);
        assert!(anchor.orphaned);
    }

    #[test]
    fn reattach_updates_position() {
        let start = find(TEXT, "Clients");
        let mut anchor = quote("doc.md", TEXT, start, start + 14);
        let moved = format!("New first paragraph.\n\n{TEXT}");
        assert!(reattach(&moved, &mut anchor));
        assert_eq!(anchor.start, start + "New first paragraph.\n\n".len());
        assert!(!reattach(&moved, &mut anchor));
    }

    #[test]
    fn multibyte_text_is_safe() {
        let text = "Émoji 🎉 names — like «this» — are allowed in room names here.";
        let start = find(text, "«this»");
        let anchor = quote("doc.md", text, start, start + "«this»".len());
        let edited = text.replace("allowed", "permitted");
        assert_eq!(
            locate(&edited, &anchor).unwrap().start,
            find(&edited, "«this»")
        );
    }
}
