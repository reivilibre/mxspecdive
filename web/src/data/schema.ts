// Generated from schema/data.schema.json by scripts/schema-types.ts.
// Do not edit: run `npm run schema-types`.

/**
 * LLM-generated advice. Always rendered in the same distinct style with the
 * same standard disclaimer, which the LLM never writes itself.
 */
export interface Advice {
  /** Markdown. */
  text: string;
}

export interface Ambiguities {
  /** LLM output: gaps and ambiguities found. */
  ambiguity?: Ambiguity[];
  provenance: Provenance;
}

export interface Ambiguity {
  /**
   * What implementations should do meanwhile. No longer asked for: only
   * older reviews have it.
   */
  advice?: Advice;
  /** Where it applies, if it could be placed. */
  anchor?: Anchor;
  category: AmbiguityCategory;
  /** What is unclear or missing (markdown). */
  description: string;
  /** Stable slug, kept across reviews. */
  id: string;
  /** The MSC now answers this; kept so the history is visible. */
  resolved?: boolean;
  severity: Severity;
  /** Plain text. */
  title: string;
}

/** What kind of gap an ambiguity is. */
export type AmbiguityCategory = "missing-limit" | "undefined-behaviour" | "missing-error" | "contradiction" | "unclear-wording" | "missing-schema" | "other";

/** Where an annotation applies. */
export type Anchor =
  | {
    /**
     * The document quoted: a data repo path such as `msc/4186/text.md`, or
     * `spec:<path>` for a file in the matrix-spec checkout.
     */
    document: string;
    /** The quoted text, verbatim from the document's source (markdown). */
    exact: string;
    /** ID of the heading the quote sits under, if any. */
    heading?: string;
    kind: "text";
    /** Set when the anchor could not be re-attached to the current document. */
    orphaned?: boolean;
    /** Up to 32 characters before the quote. */
    prefix: string;
    /** Byte offset of `exact` when the anchor was last attached. */
    start: number;
    /** Up to 32 characters after the quote. */
    suffix: string;
  }
  | {
    /**
     * For endpoints: the API (`client-server`, `server-server`, ...) and
     * operation ID. For events: the event schema name (`m.room.member`,
     * `m.room.message$m.text`).
     */
    api?: string;
    /** See `api`. */
    event?: string;
    kind: "schema";
    /** See `api`. */
    operation_id?: string;
    /** JSON Pointer into the resolved operation or event schema. */
    pointer: string;
  };

/** A spec area: the unit the base spec is reviewed and audited in. */
export interface AreaEntry {
  /** Where its review files are: `spec-review/<document>/<heading>`. */
  dir: string;
  /** The markdown file, relative to the matrix-spec checkout. */
  document: string;
  end: number;
  /** `api/operationId` of each endpoint it places. */
  endpoints?: string[];
  /** Names of the event schemas it places. */
  events?: string[];
  /** ID of the heading the area starts at. */
  heading?: string;
  /**
   * `client-server-api/modules/room_upgrades#room-upgrades`: the
   * document, then the heading ID (or `intro` for text before the first).
   */
  id: string;
  /**
   * Byte range of the area's prose in `document` (in the matrix-spec
   * checkout at `spec/meta.toml`'s commit).
   */
  start: number;
  /** Plain text. */
  title: string;
}

export interface AreaIndex {
  area: AreaEntry[];
}

/**
 * One semantic change an MSC makes to the base spec. Schemas and
 * operations are JSON strings, since TOML has no null.
 */
export type Change =
  | {
    api: string;
    change: "endpoint-added";
    /** The OpenAPI file it is in, relative to the matrix-spec checkout. */
    file: string;
    method: string;
    operation_id: string;
    /** The resolved operation, as JSON (TOML has no null). */
    operation_json: string;
    path: string;
    /** Its canonical site route, as for base spec endpoints. */
    route: string;
  }
  | {
    api: string;
    change: "endpoint-removed";
    method: string;
    operation_id: string;
    path: string;
  }
  | {
    change: "event-added";
    /** The event schema name, as in `spec/events.toml`. */
    event: string;
    /** The schema file, relative to the matrix-spec checkout. */
    file: string;
    /** The resolved event schema, as JSON. */
    schema_json: string;
  }
  | {
    change: "event-removed";
    event: string;
  }
  | {
    anchor: SchemaAnchor;
    change: "schema-added";
    /** The added value, as JSON. */
    new_json: string;
  }
  | {
    anchor: SchemaAnchor;
    change: "schema-removed";
    /** The removed value, as JSON. */
    old_json: string;
  }
  | {
    anchor: SchemaAnchor;
    change: "schema-changed";
    new_json: string;
    old_json: string;
  }
  | {
    /** The block the new text follows in the base document, if any. */
    after?: TextAnchor;
    change: "text-inserted";
    /** `spec:<path>` of the matrix-spec document. */
    document: string;
    /** ID of the heading the new text sits under in the patched document. */
    heading?: string;
    /** The inserted markdown. */
    text: string;
  }
  | {
    anchor: TextAnchor;
    change: "text-removed";
  }
  | {
    /** The block as it is in the base document. */
    anchor: TextAnchor;
    change: "text-changed";
    /** Its markdown in the patched document. */
    text: string;
  };

/** A place in an implementation's code, at the commit given alongside. */
export interface CodeReference {
  /** 1-based. */
  line?: number;
  note?: string;
  /** Relative to the implementation's repository. */
  path: string;
}

export interface Conversion {
  /**
   * Unstable paths for endpoints the MSC proposes, which also resolve to
   * the endpoint's page.
   */
  alias?: EndpointAlias[];
  /**
   * The matrix-spec commit `conversion.patch` applies to, once the
   * conversions of `requires` have been applied.
   */
  base_commit: string;
  /** What the MSC changes, in words, at the places it changes them. */
  block?: MscBlock[];
  /**
   * The agent needs MSCs in `requires` that weren't applied yet, so
   * `conversion.patch` (if any) is left over from an earlier conversion.
   */
  blocked?: boolean;
  /** The kind of each event the MSC adds. */
  event_kind?: EventKindEntry[];
  /** Notes from the conversion about what didn't fit the spec's format. */
  notes?: string[];
  /** Hash of `conversion.patch`. */
  patch_hash: string;
  provenance: Provenance;
  /**
   * MSCs this one builds on: their conversions are applied first, and
   * `conversion.patch` holds only this MSC's own changes.
   */
  requires?: number[];
  /** Unstable names for the events and fields the MSC adds. */
  unstable?: UnstableName[];
}

/** LLM output: whether a ticket matters, and where. */
export interface Correlation {
  /** Where to show it. */
  link?: TicketLink[];
  provenance: Provenance;
  /** Worth showing at all; irrelevant tickets have no links. */
  relevant: boolean;
  /** One or two sentences (markdown). */
  summary?: string;
}

export interface Cursors {
  repository?: Record<string, RepositoryCursor>;
}

export interface Divergence {
  /** Where in the MSC or spec it applies, if it could be placed. */
  anchor?: Anchor;
  /** A spec area's `id`. */
  area?: string;
  /** Where it is in the implementation's code (at `found_in`). */
  code?: CodeReference[];
  /** How the implementation differs (markdown). */
  description: string;
  /** Divergences are never deleted; they are marked fixed instead. */
  fixed_in?: ImplementationVersion;
  /** When it was first found. */
  found_in: ImplementationVersion;
  /** Stable slug, unique per implementation: `msc4186-missing-timeout`. */
  id: string;
  /** The implementation's ID, as in `sources.toml`. */
  implementation: string;
  /** What the divergence is from: an MSC, or an area of the base spec. */
  msc?: number;
  provenance: Provenance;
  severity: Severity;
  /** Plain text. */
  title: string;
}

export interface EndpointAlias {
  /** Upper case: `POST`. */
  method: string;
  /** The full path the MSC proposes: `/_matrix/client/v5/sync`. */
  stable_path: string;
  /**
   * The full path implementations use meanwhile:
   * `/_matrix/client/unstable/org.matrix.msc4186/sync`.
   */
  unstable_path: string;
}

export interface EndpointEntry {
  /** The spec version that added it: `1.1`. */
  added_in?: string;
  /**
   * The API directory in matrix-spec: `client-server`, `server-server`,
   * `application-service`, ...
   */
  api: string;
  /** The spec versions that changed it. */
  changed_in?: string[];
  deprecated?: boolean;
  /** The OpenAPI file, relative to the matrix-spec checkout. */
  file: string;
  /** Upper case: `GET`. */
  method: string;
  /**
   * Unique within `api`. Resolved operations are at
   * `spec/operations/{api}/{operation_id}.json`.
   */
  operation_id: string;
  /** The full path template: `/_matrix/client/v3/rooms/{roomId}/join`. */
  path: string;
  /**
   * The canonical site route: `/api/client/v3/rooms/_roomId_/join`,
   * with `unversioned` standing in for a missing version. Endpoints that
   * differ only by method share a route.
   */
  route: string;
  /**
   * The path component after `/_matrix/`: `client`, `federation`,
   * `media`, `key`, ...; `well-known` for `/.well-known/` paths.
   */
  section: string;
  /** The last non-variable path component: `join`. */
  short_name?: string;
  summary?: string;
  /** `v3`, `unstable`, ...; absent if the path has none. */
  version?: string;
}

export interface EndpointIndex {
  endpoint: EndpointEntry[];
}

export interface EventEntry {
  /** `m.room.message`. */
  event_type: string;
  /** The schema file, relative to the matrix-spec checkout. */
  file: string;
  /**
   * The schema's name: `m.room.member`, `m.room.message$m.text`. Its
   * resolved schema is at `spec/events/{name}.json`.
   */
  name: string;
  /** The `msgtype` (or similar) after the `$`: `m.text`. */
  variant?: string;
}

export interface EventIndex {
  event: EventEntry[];
}

/** What kind of event an event type is. */
export type EventKind = "state" | "message" | "ephemeral" | "to-device" | "account-data" | "other";

export interface EventKindEntry {
  /** The event schema name, as in `spec/events.toml`. */
  event: string;
  kind: EventKind;
}

export interface Failure {
  count: number;
  /** Hash of the inputs that failed; a change of inputs resets the count. */
  inputs_hash: string;
  last_error: string;
}

export interface Failures {
  job?: Record<string, Failure>;
}

export interface Gap {
  /** For people. */
  detail: string;
  /** `not-converted`, `orphaned-anchors`, ... */
  kind: string;
  /** The file or entity concerned. */
  subject: string;
}

/** Everything still missing, generated deterministically each run. */
export interface Gaps {
  gap?: Gap[];
  progress?: Progress[];
}

/** A point in an implementation's history. */
export interface ImplementationVersion {
  commit: string;
  /** The latest release at or before `commit`. */
  version?: string;
}

/**
 * What a ticket mentions, found deterministically. Only tickets that
 * mention something go to the ticket correlation profile.
 */
export interface Mentions {
  /** `api/operationId`. */
  endpoints?: string[];
  /** Event types. */
  events?: string[];
  /** MSC numbers. */
  mscs?: number[];
}

/**
 * What an MSC changes at one place in the spec: its prose, or an endpoint's
 * or event's schema. Shown as a block there.
 */
export interface MscBlock {
  /**
   * A quote from the base spec's prose, or a place in a schema (as in the
   * spec with the MSC applied; `""` for a whole endpoint or event).
   */
  anchor: Anchor;
  /** Markdown. */
  text: string;
}

export interface MscMeta {
  /** The pull request author's forge username. */
  author: string;
  /** RFC 3339 timestamp. */
  created_at: string;
  /** Why it isn't included, for people. */
  exclusion_reason?: string;
  /** The pull request's head commit, which `text.md` is from. */
  head_commit?: string;
  /**
   * Whether the MSC meets the inclusion conditions (its text is kept
   * either way).
   */
  included: boolean;
  /** Labels, such as `proposal`, `final-comment-period` or `merged`. */
  labels: string[];
  number: number;
  /** The proposal file in matrix-spec-proposals, if one was found. */
  proposal_path?: string;
  /** The pull request's number, which is usually also the MSC number. */
  pull_request: number;
  state: PullState;
  /** Hash of `text.md`. */
  text_hash?: string;
  /** The pull request's title: `MSC4186: Simplified Sliding Sync`. */
  title: string;
  /** RFC 3339 timestamp. */
  updated_at: string;
  /** The pull request's web page. */
  url: string;
}

export interface Overlay {
  /** The matrix-spec commit the changes are against. */
  base_commit: string;
  change?: Change[];
  msc: number;
  /** Hash of the `conversion.patch` the changes come from. */
  patch_hash: string;
  /**
   * Hash of the conversions of the MSCs this one builds on, which the
   * changes are against too.
   */
  requires_hash?: string;
}

/** How far one kind of work has got. */
export interface Progress {
  done: number;
  /** The implementation it is for, if it is per implementation. */
  implementation?: string;
  /** `conversion`, `msc-review`, `ticket-correlation`, ... */
  kind: string;
  total: number;
}

/**
 * What a derived file was made from. A file is stale when the hashes of its
 * current inputs differ from these.
 */
export interface Provenance {
  /** RFC 3339 timestamp. */
  generated_at: string;
  /** Input name to content hash (or commit). */
  inputs: Record<string, string>;
  /** The LLM's model ID, for LLM output. */
  model?: string;
  /** The LLM profile (or deterministic step) that made it. */
  profile: string;
}

/** The state of a pull request or issue (`merged` only for pull requests). */
export type PullState = "open" | "closed" | "merged";

export interface RepositoryCursor {
  /**
   * ETag of the first page of the last listing; a 304 means nothing has
   * changed, and costs no rate limit.
   */
  etag?: string;
  /** `updated_at` of the last issue (or pull request) seen. */
  issues_since?: string;
}

/** A place in an endpoint's or event's schema. */
export interface SchemaAnchor {
  /**
   * For endpoints: the API (`client-server`, `server-server`, ...) and
   * operation ID. For events: the event schema name (`m.room.member`,
   * `m.room.message$m.text`).
   */
  api?: string;
  /** See `api`. */
  event?: string;
  /** See `api`. */
  operation_id?: string;
  /** JSON Pointer into the resolved operation or event schema. */
  pointer: string;
}

/** How much something matters to interoperability. */
export type Severity = "low" | "medium" | "high";

/** A source repository, pinned to a commit. */
export interface SourceEntry {
  branch: string;
  /** The commit the data was derived from. */
  commit: string;
  /**
   * `matrix-spec`, `matrix-spec-proposals`, or an implementation's ID
   * (as used in `msc/{number}/support/` and `divergence/`).
   */
  id: string;
  /**
   * `spec`, `proposals`, or the implementation's kind (`homeserver`,
   * `client`, `client-sdk`, ...).
   */
  kind: string;
  /**
   * For implementations: the MSCs its code mentions at `commit`, which
   * are the ones it gets audited against.
   */
  mentioned_mscs?: number[];
  /** Human-readable: `Synapse`. */
  name: string;
  /** Clone URL. */
  repository: string;
  /** The latest release tag at or before `commit`, if any. */
  version?: string;
}

/** The pinned source repositories, for the site to show. */
export interface SourceIndex {
  source: SourceEntry[];
}

export interface SpecMeta {
  /** The matrix-spec commit. */
  commit: string;
}

/**
 * Only written for implementations whose code mentions the MSC; no file
 * means no mention.
 */
export interface Support {
  /** The implementation's commit this describes. */
  commit: string;
  /** IDs of divergence notes under `divergence/<implementation>/`. */
  divergences?: string[];
  /** Where in the implementation's code the support is. */
  evidence?: CodeReference[];
  /** The implementation's ID, as in `sources.toml`. */
  implementation: string;
  /** Absent until audited. */
  provenance?: Provenance;
  status: SupportStatus;
  /** LLM output (markdown). */
  summary?: string;
  /** Implemented, but only behind the unstable prefix or a feature flag. */
  unstable_only?: boolean;
  /** The latest release at or before `commit`. */
  version?: string;
}

/** How much of an MSC (or spec area) an implementation supports. */
export type SupportStatus = "unknown" | "none" | "partial" | "full";

/**
 * A quote from a document (a W3C Web Annotation quote selector plus a
 * position hint).
 */
export interface TextAnchor {
  /**
   * The document quoted: a data repo path such as `msc/4186/text.md`, or
   * `spec:<path>` for a file in the matrix-spec checkout.
   */
  document: string;
  /** The quoted text, verbatim from the document's source (markdown). */
  exact: string;
  /** ID of the heading the quote sits under, if any. */
  heading?: string;
  /** Set when the anchor could not be re-attached to the current document. */
  orphaned?: boolean;
  /** Up to 32 characters before the quote. */
  prefix: string;
  /** Byte offset of `exact` when the anchor was last attached. */
  start: number;
  /** Up to 32 characters after the quote. */
  suffix: string;
}

/** An unresolved review thread on the MSC's pull request. */
export interface Thread {
  /** Where it is in `text.md`, if it could be placed. */
  anchor?: TextAnchor;
  /** The first comment's author. */
  author: string;
  comment_count: number;
  /** RFC 3339 timestamp. */
  created_at: string;
  /** The start of the first comment (markdown), possibly truncated. */
  excerpt: string;
  /** The forge's ID for the thread. */
  id: string;
  /** The line it was on has since changed. */
  outdated?: boolean;
  /** Link to the thread's first comment. */
  url: string;
}

export interface Threads {
  thread?: Thread[];
}

/** An issue on a spec or implementation repository. */
export interface Ticket {
  /** The author's forge username. */
  author: string;
  /** Possibly truncated. */
  body: string;
  /** Absent until the ticket has been correlated. */
  correlation?: Correlation;
  /** RFC 3339 timestamp. */
  created_at: string;
  labels: string[];
  mentions: Mentions;
  number: number;
  /** `owner/name` on its forge. */
  repository: string;
  state: PullState;
  title: string;
  /** RFC 3339 timestamp. */
  updated_at: string;
  /** The issue's web page. */
  url: string;
}

/**
 * A place a ticket is relevant to: an MSC, an endpoint (`api` and
 * `operation_id`) or an event type, optionally narrowed by an anchor.
 */
export interface TicketLink {
  anchor?: Anchor;
  api?: string;
  /** An event type. */
  event?: string;
  msc?: number;
  operation_id?: string;
  /** Why it is relevant there (plain text). */
  reason: string;
}

/**
 * The name implementations use for an event type or field an MSC adds,
 * while the MSC is in review.
 */
export interface UnstableName {
  /**
   * The event (pointer `""` for its event type) or field, in the spec
   * with the MSC applied.
   */
  anchor: SchemaAnchor;
  /** `org.matrix.msc1234.example`. */
  unstable: string;
}
