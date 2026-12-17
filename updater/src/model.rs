//! The data repo's schema: one type per file kind. Everything is serialised
//! deterministically (struct field order, `BTreeMap`s, sorted lists).
//!
//! Layout:
//!
//! - `sources.toml`: the pinned source repositories; `sources/`: their
//!   submodules.
//! - `spec/meta.toml`, `spec/endpoints.toml`, `spec/events.toml`,
//!   `spec/areas.toml`: index of the base spec; `spec/operations/<api>/<operationId>.json` and
//!   `spec/events/<name>.json` hold resolved schemas (JSON, as TOML has no
//!   null).
//! - `msc/<n>/meta.toml`, `text.md`, `threads.toml`: ingested MSC data.
//! - `msc/<n>/conversion.patch` + `conversion.toml`: the MSC as a patch
//!   against matrix-spec; `overlay.toml`: its semantic diff.
//! - `msc/<n>/ambiguities.toml`: ambiguity review, with advice.
//! - `msc/<n>/support/<implementation>.toml`: implementation support.
//! - `spec-review/<area>/ambiguities.toml` and
//!   `spec-review/<area>/support/<implementation>.toml`: the same for areas of
//!   the base spec.
//! - `divergence/<implementation>/<id>.toml`: divergence notes, never deleted.
//! - `tickets/<forge>/<owner>/<repo>/<n>.toml`: tickets and correlations.
//! - `gaps.toml`: what is still missing, to work through.
//! - `state/`: API cursors and job failure counts.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::anchor::{Anchor, TextAnchor};
use crate::spec::diff::Change;

/// What a derived file was made from. A file is stale when the hashes of its
/// current inputs differ from these.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    pub profile: String,
    /// Input name to content hash (or commit).
    pub inputs: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub generated_at: String,
}

/// LLM-generated advice. Always rendered in the same distinct style with the
/// same standard disclaimer, which the LLM never writes itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Advice {
    pub text: String,
}

// --- sources.toml -----------------------------------------------------------

/// The pinned source repositories, for the site to show.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceIndex {
    pub source: Vec<SourceEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceEntry {
    pub id: String,
    pub name: String,
    /// `spec`, `proposals`, or the implementation's kind (`homeserver`,
    /// `client`, `client-sdk`, ...).
    pub kind: String,
    pub repository: String,
    pub branch: String,
    pub commit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

// --- spec/ ---------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SpecMeta {
    pub commit: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EndpointIndex {
    pub endpoint: Vec<EndpointEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EndpointEntry {
    pub api: String,
    pub operation_id: String,
    pub method: String,
    pub path: String,
    pub section: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub route: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_name: Option<String>,
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deprecated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_in: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_in: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AreaIndex {
    pub area: Vec<AreaEntry>,
}

/// A spec area: the unit the base spec is reviewed and audited in.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AreaEntry {
    pub id: String,
    pub document: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    pub title: String,
    /// Byte range of the area's prose in `document` (in the matrix-spec
    /// checkout at `spec/meta.toml`'s commit).
    pub start: usize,
    pub end: usize,
    /// Where its review files are: `spec-review/<document>/<heading>`.
    pub dir: String,
    /// `api/operationId` of each endpoint it places.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub endpoints: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventIndex {
    pub event: Vec<EventEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventEntry {
    pub name: String,
    pub event_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
    pub file: String,
}

// --- msc/<n>/ -----------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PullState {
    Open,
    Closed,
    Merged,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MscMeta {
    pub number: u32,
    pub title: String,
    pub url: String,
    pub author: String,
    pub state: PullState,
    pub labels: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
    /// The pull request's number, which is usually also the MSC number.
    pub pull_request: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_commit: Option<String>,
    /// The proposal file in matrix-spec-proposals, if one was found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_hash: Option<String>,
    /// Whether the MSC meets the inclusion conditions (its text is kept
    /// either way).
    pub included: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exclusion_reason: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Threads {
    #[serde(default)]
    pub thread: Vec<Thread>,
}

/// An unresolved review thread on the MSC's pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Thread {
    pub id: String,
    pub url: String,
    pub author: String,
    pub created_at: String,
    pub comment_count: u32,
    pub excerpt: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outdated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<TextAnchor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Conversion {
    pub provenance: Provenance,
    /// The matrix-spec commit `conversion.patch` applies to.
    pub base_commit: String,
    pub patch_hash: String,
    /// Unstable paths for endpoints the MSC proposes, which also resolve to
    /// the endpoint's page.
    #[serde(default)]
    pub alias: Vec<EndpointAlias>,
    /// Notes from the conversion about what didn't fit the spec's format.
    #[serde(default)]
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EndpointAlias {
    pub method: String,
    pub stable_path: String,
    pub unstable_path: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Overlay {
    pub msc: u32,
    pub base_commit: String,
    pub patch_hash: String,
    #[serde(default)]
    pub change: Vec<Change>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ambiguities {
    pub provenance: Provenance,
    #[serde(default)]
    pub ambiguity: Vec<Ambiguity>,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum AmbiguityCategory {
    MissingLimit,
    UndefinedBehaviour,
    MissingError,
    Contradiction,
    UnclearWording,
    MissingSchema,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ambiguity {
    /// Stable slug, kept across reviews.
    pub id: String,
    pub title: String,
    pub category: AmbiguityCategory,
    pub severity: Severity,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
    pub advice: Advice,
    /// The MSC now answers this; kept so the history is visible.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resolved: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SupportStatus {
    Unknown,
    None,
    Partial,
    Full,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
/// Only written for implementations whose code mentions the MSC; no file
/// means no mention.
pub struct Support {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<Provenance>,
    pub implementation: String,
    pub commit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub status: SupportStatus,
    /// Implemented, but only behind the unstable prefix or a feature flag.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unstable_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default)]
    pub evidence: Vec<CodeReference>,
    /// IDs of divergence notes under `divergence/<implementation>/`.
    #[serde(default)]
    pub divergences: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CodeReference {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

// --- divergence/<implementation>/<id>.toml --------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImplementationVersion {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub commit: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Divergence {
    pub id: String,
    pub implementation: String,
    pub title: String,
    pub description: String,
    pub severity: Severity,
    /// What the divergence is from: an MSC, or an area of the base spec.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msc: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
    #[serde(default)]
    pub code: Vec<CodeReference>,
    pub found_in: ImplementationVersion,
    /// Divergences are never deleted; they are marked fixed instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed_in: Option<ImplementationVersion>,
    pub provenance: Provenance,
}

// --- tickets/ --------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ticket {
    pub repository: String,
    pub number: u64,
    pub title: String,
    pub url: String,
    pub state: PullState,
    pub labels: Vec<String>,
    pub author: String,
    pub created_at: String,
    pub updated_at: String,
    /// Possibly truncated.
    pub body: String,
    pub mentions: Mentions,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correlation: Option<Correlation>,
}

/// What a ticket mentions, found deterministically. Only tickets that
/// mention something go to the ticket correlation profile.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Mentions {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mscs: Vec<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub endpoints: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<String>,
}

impl Mentions {
    pub fn is_empty(&self) -> bool {
        self.mscs.is_empty() && self.endpoints.is_empty() && self.events.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Correlation {
    pub provenance: Provenance,
    pub relevant: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
    #[serde(default)]
    pub link: Vec<TicketLink>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TicketLink {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msc: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
    pub reason: String,
}

// --- gaps.toml ---------------------------------------------------------------

/// Everything still missing, generated deterministically each run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Gaps {
    #[serde(default)]
    pub gap: Vec<Gap>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Gap {
    /// The file or entity concerned.
    pub subject: String,
    pub kind: String,
    pub detail: String,
}

// --- state/ ------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cursors {
    #[serde(default)]
    pub repository: BTreeMap<String, RepositoryCursor>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RepositoryCursor {
    /// `updated_at` of the last issue (or pull request) seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issues_since: Option<String>,
    /// ETag of the first page of the last listing; a 304 means nothing has
    /// changed, and costs no rate limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Failures {
    #[serde(default)]
    pub job: BTreeMap<String, Failure>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Failure {
    /// Hash of the inputs that failed; a change of inputs resets the count.
    pub inputs_hash: String,
    pub count: u32,
    pub last_error: String,
}
