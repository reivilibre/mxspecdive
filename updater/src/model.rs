//! The data repo's schema: one type per file kind. Everything is serialised
//! deterministically (struct field order, `BTreeMap`s, sorted lists).
//!
//! Field docs here become the descriptions in `schema/data.schema.json`;
//! the files they are stored in are listed in `crate::schema`.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::anchor::{Anchor, SchemaAnchor, TextAnchor};
use crate::spec::diff::Change;

/// What a derived file was made from. A file is stale when the hashes of its
/// current inputs differ from these.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    /// The LLM profile (or deterministic step) that made it.
    pub profile: String,
    /// Input name to content hash (or commit).
    pub inputs: BTreeMap<String, String>,
    /// The LLM's model ID, for LLM output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// RFC 3339 timestamp.
    pub generated_at: String,
}

/// LLM-generated advice. Always rendered in the same distinct style with the
/// same standard disclaimer, which the LLM never writes itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Advice {
    /// Markdown.
    pub text: String,
}

// --- sources.toml -----------------------------------------------------------

/// The pinned source repositories, for the site to show.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceIndex {
    pub source: Vec<SourceEntry>,
}

/// A source repository, pinned to a commit.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceEntry {
    /// `matrix-spec`, `matrix-spec-proposals`, or an implementation's ID
    /// (as used in `msc/{number}/support/` and `divergence/`).
    pub id: String,
    /// Human-readable: `Synapse`.
    pub name: String,
    /// `spec`, `proposals`, or the implementation's kind (`homeserver`,
    /// `client`, `client-sdk`, ...).
    pub kind: String,
    /// Clone URL.
    pub repository: String,
    pub branch: String,
    /// The commit the data was derived from.
    pub commit: String,
    /// The latest release tag at or before `commit`, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// For implementations: the MSCs its code mentions at `commit`, which
    /// are the ones it gets audited against.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mentioned_mscs: Option<Vec<u32>>,
}

// --- spec/ ---------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SpecMeta {
    /// The matrix-spec commit.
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
    /// The API directory in matrix-spec: `client-server`, `server-server`,
    /// `application-service`, ...
    pub api: String,
    /// Unique within `api`. Resolved operations are at
    /// `spec/operations/{api}/{operation_id}.json`.
    pub operation_id: String,
    /// Upper case: `GET`.
    pub method: String,
    /// The full path template: `/_matrix/client/v3/rooms/{roomId}/join`.
    pub path: String,
    /// The path component after `/_matrix/`: `client`, `federation`,
    /// `media`, `key`, ...; `well-known` for `/.well-known/` paths.
    pub section: String,
    /// `v3`, `unstable`, ...; absent if the path has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The canonical site route: `/api/client/v3/rooms/_roomId_/join`,
    /// with `unversioned` standing in for a missing version. Endpoints that
    /// differ only by method share a route.
    pub route: String,
    /// The last non-variable path component: `join`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_name: Option<String>,
    /// The OpenAPI file, relative to the matrix-spec checkout.
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deprecated: bool,
    /// The spec version that added it: `1.1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_in: Option<String>,
    /// The spec versions that changed it.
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
    /// `client-server-api/modules/room_upgrades#room-upgrades`: the
    /// document, then the heading ID (or `intro` for text before the first).
    pub id: String,
    /// The markdown file, relative to the matrix-spec checkout.
    pub document: String,
    /// ID of the heading the area starts at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    /// Plain text.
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
    /// Names of the event schemas it places.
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
    /// The schema's name: `m.room.member`, `m.room.message$m.text`. Its
    /// resolved schema is at `spec/events/{name}.json`.
    pub name: String,
    /// `m.room.message`.
    pub event_type: String,
    /// The `msgtype` (or similar) after the `$`: `m.text`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
    /// The schema file, relative to the matrix-spec checkout.
    pub file: String,
}

// --- msc/<n>/ -----------------------------------------------------------

/// The state of a pull request or issue (`merged` only for pull requests).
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
    /// The pull request's title: `MSC4186: Simplified Sliding Sync`.
    pub title: String,
    /// The pull request's web page.
    pub url: String,
    /// The pull request author's forge username.
    pub author: String,
    pub state: PullState,
    /// Labels, such as `proposal`, `final-comment-period` or `merged`.
    pub labels: Vec<String>,
    /// RFC 3339 timestamp.
    pub created_at: String,
    /// RFC 3339 timestamp.
    pub updated_at: String,
    /// The pull request's number, which is usually also the MSC number.
    pub pull_request: u32,
    /// The pull request's head commit, which `text.md` is from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_commit: Option<String>,
    /// The proposal file in matrix-spec-proposals, if one was found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal_path: Option<String>,
    /// Hash of `text.md`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_hash: Option<String>,
    /// Whether the MSC meets the inclusion conditions (its text is kept
    /// either way).
    pub included: bool,
    /// Why it isn't included, for people.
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
    /// The forge's ID for the thread.
    pub id: String,
    /// Link to the thread's first comment.
    pub url: String,
    /// The first comment's author.
    pub author: String,
    /// RFC 3339 timestamp.
    pub created_at: String,
    pub comment_count: u32,
    /// The start of the first comment (markdown), possibly truncated.
    pub excerpt: String,
    /// The line it was on has since changed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outdated: bool,
    /// Where it is in `text.md`, if it could be placed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<TextAnchor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Conversion {
    pub provenance: Provenance,
    /// The matrix-spec commit `conversion.patch` applies to, once the
    /// conversions of `requires` have been applied.
    pub base_commit: String,
    /// Hash of `conversion.patch`.
    pub patch_hash: String,
    /// MSCs this one builds on: their conversions are applied first, and
    /// `conversion.patch` holds only this MSC's own changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<u32>,
    /// The agent needs MSCs in `requires` that weren't applied yet, so
    /// `conversion.patch` (if any) is left over from an earlier conversion.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub blocked: bool,
    /// Unstable paths for endpoints the MSC proposes, which also resolve to
    /// the endpoint's page.
    #[serde(default)]
    pub alias: Vec<EndpointAlias>,
    /// Unstable names for the events and fields the MSC adds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unstable: Vec<UnstableName>,
    /// The kind of each event the MSC adds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub event_kind: Vec<EventKindEntry>,
    /// What the MSC changes, in words, at the places it changes them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub block: Vec<MscBlock>,
    /// Notes from the conversion about what didn't fit the spec's format.
    #[serde(default)]
    pub notes: Vec<String>,
}

/// What an MSC changes at one place in the spec: its prose, or an endpoint's
/// or event's schema. Shown as a block there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MscBlock {
    /// A quote from the base spec's prose, or a place in a schema (as in the
    /// spec with the MSC applied; `""` for a whole endpoint or event).
    pub anchor: Anchor,
    /// Markdown.
    pub text: String,
}

/// What kind of event an event type is.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum EventKind {
    State,
    Message,
    Ephemeral,
    ToDevice,
    AccountData,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventKindEntry {
    /// The event schema name, as in `spec/events.toml`.
    pub event: String,
    pub kind: EventKind,
}

/// The name implementations use for an event type or field an MSC adds,
/// while the MSC is in review.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnstableName {
    /// The event (pointer `""` for its event type) or field, in the spec
    /// with the MSC applied.
    pub anchor: SchemaAnchor,
    /// `org.matrix.msc1234.example`.
    pub unstable: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EndpointAlias {
    /// Upper case: `POST`.
    pub method: String,
    /// The full path the MSC proposes: `/_matrix/client/v5/sync`.
    pub stable_path: String,
    /// The full path implementations use meanwhile:
    /// `/_matrix/client/unstable/org.matrix.msc4186/sync`.
    pub unstable_path: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Overlay {
    pub msc: u32,
    /// The matrix-spec commit the changes are against.
    pub base_commit: String,
    /// Hash of the `conversion.patch` the changes come from.
    pub patch_hash: String,
    /// Hash of the conversions of the MSCs this one builds on, which the
    /// changes are against too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_hash: Option<String>,
    #[serde(default)]
    pub change: Vec<Change>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ambiguities {
    pub provenance: Provenance,
    /// LLM output: gaps and ambiguities found.
    #[serde(default)]
    pub ambiguity: Vec<Ambiguity>,
}

/// How much something matters to interoperability.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Low,
    Medium,
    High,
}

/// What kind of gap an ambiguity is.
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
    /// Plain text.
    pub title: String,
    pub category: AmbiguityCategory,
    pub severity: Severity,
    /// What is unclear or missing (markdown).
    pub description: String,
    /// Where it applies, if it could be placed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
    /// What implementations should do meanwhile. No longer asked for: only
    /// older reviews have it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advice: Option<Advice>,
    /// The MSC now answers this; kept so the history is visible.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resolved: bool,
}

/// How much of an MSC (or spec area) an implementation supports.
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
    /// Absent until audited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<Provenance>,
    /// The implementation's ID, as in `sources.toml`.
    pub implementation: String,
    /// The implementation's commit this describes.
    pub commit: String,
    /// The latest release at or before `commit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub status: SupportStatus,
    /// Implemented, but only behind the unstable prefix or a feature flag.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unstable_only: bool,
    /// LLM output (markdown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Where in the implementation's code the support is.
    #[serde(default)]
    pub evidence: Vec<CodeReference>,
    /// IDs of divergence notes under `divergence/<implementation>/`.
    #[serde(default)]
    pub divergences: Vec<String>,
}

/// A place in an implementation's code, at the commit given alongside.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CodeReference {
    /// Relative to the implementation's repository.
    pub path: String,
    /// 1-based.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

// --- divergence/<implementation>/<id>.toml --------------------------------

/// A point in an implementation's history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImplementationVersion {
    /// The latest release at or before `commit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub commit: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Divergence {
    /// Stable slug, unique per implementation: `msc4186-missing-timeout`.
    pub id: String,
    /// The implementation's ID, as in `sources.toml`.
    pub implementation: String,
    /// Plain text.
    pub title: String,
    /// How the implementation differs (markdown).
    pub description: String,
    pub severity: Severity,
    /// What the divergence is from: an MSC, or an area of the base spec.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msc: Option<u32>,
    /// A spec area's `id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<String>,
    /// Where in the MSC or spec it applies, if it could be placed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
    /// Where it is in the implementation's code (at `found_in`).
    #[serde(default)]
    pub code: Vec<CodeReference>,
    /// When it was first found.
    pub found_in: ImplementationVersion,
    /// Divergences are never deleted; they are marked fixed instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed_in: Option<ImplementationVersion>,
    pub provenance: Provenance,
}

// --- tickets/ --------------------------------------------------------------

/// An issue on a spec or implementation repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ticket {
    /// `owner/name` on its forge.
    pub repository: String,
    pub number: u64,
    pub title: String,
    /// The issue's web page.
    pub url: String,
    pub state: PullState,
    pub labels: Vec<String>,
    /// The author's forge username.
    pub author: String,
    /// RFC 3339 timestamp.
    pub created_at: String,
    /// RFC 3339 timestamp.
    pub updated_at: String,
    /// Possibly truncated.
    pub body: String,
    pub mentions: Mentions,
    /// Absent until the ticket has been correlated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correlation: Option<Correlation>,
}

/// What a ticket mentions, found deterministically. Only tickets that
/// mention something go to the ticket correlation profile.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Mentions {
    /// MSC numbers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mscs: Vec<u32>,
    /// `api/operationId`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub endpoints: Vec<String>,
    /// Event types.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<String>,
}

impl Mentions {
    pub fn is_empty(&self) -> bool {
        self.mscs.is_empty() && self.endpoints.is_empty() && self.events.is_empty()
    }
}

/// LLM output: whether a ticket matters, and where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Correlation {
    pub provenance: Provenance,
    /// Worth showing at all; irrelevant tickets have no links.
    pub relevant: bool,
    /// One or two sentences (markdown).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
    /// Where to show it.
    #[serde(default)]
    pub link: Vec<TicketLink>,
}

/// A place a ticket is relevant to: an MSC, an endpoint (`api` and
/// `operation_id`) or an event type, optionally narrowed by an anchor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TicketLink {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msc: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation_id: Option<String>,
    /// An event type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
    /// Why it is relevant there (plain text).
    pub reason: String,
}

// --- gaps.toml ---------------------------------------------------------------

/// Everything still missing, generated deterministically each run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Gaps {
    #[serde(default)]
    pub progress: Vec<Progress>,
    #[serde(default)]
    pub gap: Vec<Gap>,
}

/// How far one kind of work has got.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Progress {
    /// `conversion`, `msc-review`, `ticket-correlation`, ...
    pub kind: String,
    /// The implementation it is for, if it is per implementation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub implementation: Option<String>,
    pub done: u32,
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Gap {
    /// The file or entity concerned.
    pub subject: String,
    /// `not-converted`, `orphaned-anchors`, ...
    pub kind: String,
    /// For people.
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
