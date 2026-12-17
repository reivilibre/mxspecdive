//! Anchors that tie annotations to places in documents and schemas.
//!
//! Text anchors follow the W3C Web Annotation / Hypothesis approach: a quote
//! selector (prefix, exact, suffix) plus a position hint. When the document
//! changes, they are re-attached by exact then fuzzy matching; only anchors
//! that can't be re-attached ("orphans") need an LLM. Schema anchors are an
//! operation (or event) plus a JSON Pointer, which are stable on their own.

use serde::{Deserialize, Serialize};

/// Characters of context kept either side of a quote.
pub const CONTEXT_CHARS: usize = 32;

/// Lowest score at which a fuzzy match is accepted.
const FUZZY_THRESHOLD: f64 = 0.75;

/// Quotes shorter than this are only ever matched exactly.
const MIN_FUZZY_CHARS: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextAnchor {
    /// The document quoted: a data repo path such as `msc/4186/text.md`, or
    /// `spec:<path>` for a file in the matrix-spec checkout.
    pub document: String,
    /// ID of the heading the quote sits under, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    pub prefix: String,
    pub exact: String,
    pub suffix: String,
    /// Byte offset of `exact` when the anchor was last attached.
    pub start: usize,
    /// Set when the anchor could not be re-attached to the current document.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub orphaned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemaAnchor {
    /// For endpoints: the API (`client-server`, `server-server`, ...) and
    /// operation ID. For events: the event schema name (`m.room.member`,
    /// `m.room.message$m.text`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    /// JSON Pointer into the resolved operation or event schema.
    pub pointer: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    todo!()
}

/// Finds an anchor's quote in `text`, exactly if possible, else fuzzily.
pub fn locate(text: &str, anchor: &TextAnchor) -> Option<Match> {
    todo!()
}

/// Re-attaches `anchor` to `text`, refreshing its context and position.
/// Returns whether anything changed; marks it orphaned if it can't be found.
pub fn reattach(text: &str, anchor: &mut TextAnchor) -> bool {
    todo!()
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
        assert_eq!((found.start, found.end, found.score), (start, start + 14, 1.0));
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
        let changed = reattach("Something else entirely, with no overlap at all.", &mut anchor);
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
        assert_eq!(locate(&edited, &anchor).unwrap().start, find(&edited, "«this»"));
    }
}
