// The site's view of the data: what goes on each page. Base spec entities
// are joined with what included MSCs propose for them (from overlays) and
// with every annotation (ambiguities, divergences, tickets, threads) that
// points at them.

import { EVENT_KINDS, eventKind, type EventKind } from "../lib/eventkinds.ts";
import { includes, parseShortcode, stripFrontMatter } from "../lib/hugo.ts";
import { headingId, headingSource } from "../lib/markdown.ts";
import { documentTree, type DocumentNode } from "../lib/spectree.ts";
import { compareMethods, routeTable, type Routable } from "../lib/routes.ts";
import { data, type Data, type Msc } from "./load.ts";
import type { JsonSchema, OpenApiOperation } from "./openapi.ts";
import type * as S from "./schema.ts";

export type SchemaChange = Extract<
  S.Change,
  { change: "schema-added" | "schema-removed" | "schema-changed" }
>;
/** What an MSC changes at a place, in words. */
export type BlockView = Proposed<S.MscBlock> & {
  /** The MSC added the endpoint or event, so the block is part of its
   * description rather than a change to it. */
  own?: boolean;
};

/** The name implementations use meanwhile for an event type or field an
 * MSC adds. */
export interface UnstableView {
  msc: number;
  /** In the event's or endpoint's schema; `""` for the event type. */
  pointer: string;
  name: string;
}

/** Something an MSC proposes. */
export interface Proposed<T> {
  msc: number;
  change: T;
}

export type Note =
  | {
      kind: "ambiguity";
      ambiguity: S.Ambiguity;
      /** Whose review found it. */
      from: { msc: number } | { area: S.AreaEntry };
    }
  | { kind: "divergence"; divergence: S.Divergence; implementation: string }
  | { kind: "ticket"; ticket: S.Ticket; link: S.TicketLink }
  | { kind: "thread"; thread: S.Thread };

export function noteAnchor(note: Note): S.Anchor | undefined {
  switch (note.kind) {
    case "ambiguity":
      return note.ambiguity.anchor;
    case "divergence":
      return note.divergence.anchor;
    case "ticket":
      return note.link.anchor;
    case "thread":
      return note.thread.anchor && { kind: "text", ...note.thread.anchor };
  }
}

export interface OperationView {
  api: string;
  operationId: string;
  method: string;
  /** The full path template. */
  path: string;
  route: string;
  operation: OpenApiOperation;
  /** Absent for endpoints only an MSC proposes. */
  entry: S.EndpointEntry | undefined;
  addedBy: number | undefined;
  removedBy: number[];
  changes: Proposed<SchemaChange>[];
  blocks: BlockView[];
  unstable: UnstableView[];
  notes: Note[];
}

export interface EndpointPage {
  route: string;
  section: string;
  version: string | undefined;
  /** The full path template. */
  path: string;
  operations: OperationView[];
  /** Unstable paths that also lead here. */
  aliases: { path: string; msc: number }[];
  areas: S.AreaEntry[];
}

export interface EventView {
  /** Schema name: `m.room.message$m.text`. */
  name: string;
  variant: string | undefined;
  schema: JsonSchema;
  entry: S.EventEntry | undefined;
  addedBy: number | undefined;
  removedBy: number[];
  changes: Proposed<SchemaChange>[];
  blocks: BlockView[];
  unstable: UnstableView[];
  /** As the MSC adding it says, if one does. */
  kind: EventKind | undefined;
  notes: Note[];
}

export interface EventPage {
  eventType: string;
  variants: EventView[];
  /** Notes about the event type as a whole. */
  notes: Note[];
  areas: S.AreaEntry[];
}

export interface Site {
  data: Data;
  /** Included MSCs, newest first, then excluded ones. */
  mscs: Msc[];
  endpointPages: Map<string, EndpointPage>;
  /** Abbreviation route to the endpoint pages it could mean. */
  disambiguation: Map<string, EndpointPage[]>;
  eventPages: Map<string, EventPage>;
  areaRoute(area: S.AreaEntry): string;
  areaById(id: string): S.AreaEntry | undefined;
  /** The areas of a document, in order. */
  documentAreas(document: string): S.AreaEntry[];
  /** The spec's documents (those with areas), as a tree. */
  specTree: DocumentNode[];
  /** A document by its key (`documentKey`). */
  documentNode(key: string): DocumentNode | undefined;
  /** Every document in the tree. */
  documentNodes(): Iterable<DocumentNode>;
  /** A document and the documents above it, outermost first. */
  documentAncestors(key: string): DocumentNode[];
  /** The areas of a document, by its key. */
  keyAreas(key: string): S.AreaEntry[];
  /** Every area, in the order of the tree. */
  areaSequence: S.AreaEntry[];
  /** Blocks placed in an area's prose. */
  areaBlocks(area: S.AreaEntry): BlockView[];
  /** Every block an MSC gives, with where it is shown. */
  mscBlocks(msc: Msc): { block: S.MscBlock; href: string | undefined; label: string }[];
  areaNotes(area: S.AreaEntry): Note[];
  mscNotes(msc: Msc): Note[];
  /** Low-severity ambiguities, which only the nitpicking pages show. */
  nitpicks: Extract<Note, { kind: "ambiguity" }>[];
  implementationName(id: string): string;
  endpointHref(api: string, operationId: string): string | undefined;
  eventHref(event: string): string | undefined;
  /** Where a link in the spec's prose should go on this site. */
  specHref(href: string, document: string): string;
  /** Where a link in an MSC's text should go. */
  mscHref(href: string, msc: Msc): string;
}

const SPEC_SITE = "https://spec.matrix.org/unstable";

/** A link to a route's page: pages are directories, so links end in `/`. */
const API_SECTIONS: Record<string, string> = {
  app: "Application service",
  client: "Client-server",
  federation: "Server-server",
  identity: "Identity service",
  key: "Server keys",
  media: "Media",
  policy: "Policy server",
  push: "Push gateway",
  "well-known": "Well-known URIs",
};

/** What an API section (`client`, `federation`) is called. */
export function apiSectionLabel(section: string): string {
  return API_SECTIONS[section] ?? section;
}

/** Event pages by kind, in order, leaving out kinds without any. */
export function eventKindGroups(): ((typeof EVENT_KINDS)[number] & { pages: EventPage[] })[] {
  const byKind = new Map<EventKind, EventPage[]>();
  for (const page of [...site().eventPages.values()].sort((a, b) => a.eventType.localeCompare(b.eventType))) {
    const first = page.variants[0]!;
    const kind = first.kind ?? eventKind(page.eventType, first.schema);
    const list = byKind.get(kind) ?? [];
    list.push(page);
    byKind.set(kind, list);
  }
  return EVENT_KINDS.filter(({ kind }) => byKind.has(kind)).map((k) => ({ ...k, pages: byKind.get(k.kind)! }));
}

/** Where an area's nitpicks are listed on the nitpicking page. */
export function nitpickGroup(area: S.AreaEntry): string {
  return area.id.replace(/[#/]/g, "-");
}

/** The part of the site a page is in, if that part has a sidebar. */
export function sidebarPart(path: string): "spec" | "api" | "event" | "msc" | undefined {
  return /^\/(spec|api|event|msc)\//.exec(path)?.[1] as "spec" | "api" | "event" | "msc" | undefined;
}

/** A spec document's page. */
export function documentRoute(key: string): string {
  return `/spec/${key}/`;
}

export function pageHref(route: string): string {
  return route.endsWith("/") ? route : `${route}/`;
}

/** Whether a document is only ever included in others: `rooms/fragments/…`. */
export function isFragment(document: string): boolean {
  return /\/fragments\//.test(document);
}

/** `client-server-api/modules/receipts` for its markdown file. */
export function documentKey(document: string): string {
  const key = document
    .replace(/^content\//, "")
    .replace(/\.md$/, "")
    .replace(/\/_index$/, "");
  return key === "_index" ? "index" : key;
}

/** The anchor Hugo gives an endpoint: `get_matrixclientv3sync`. */
function endpointAnchor(method: string, path: string): string {
  return method.toLowerCase() + path.toLowerCase().replace(/[^a-z0-9_]/g, "");
}

function push<K, V>(map: Map<K, V[]>, key: K, value: V): void {
  const list = map.get(key);
  if (list === undefined) {
    map.set(key, [value]);
  } else {
    list.push(value);
  }
}

function headingOffsets(text: string): { id: string; start: number }[] {
  const out: { id: string; start: number }[] = [];
  let fenced = false;
  let offset = 0;
  for (const line of text.split("\n")) {
    const trimmed = line.trimStart();
    if (/^(```|~~~)/.test(trimmed)) {
      fenced = !fenced;
    } else if (!fenced) {
      const match = /^#{1,6} +(.*)$/.exec(trimmed);
      if (match !== null) {
        const { id } = headingSource(match[1]!);
        out.push({ id, start: Buffer.byteLength(text.slice(0, offset)) });
      }
    }
    offset += line.length + 1;
  }
  return out;
}

function build(d: Data): Site {
  const included = [...d.mscs.values()].filter((m) => m.meta.included);
  const mscs = [...d.mscs.values()].sort(
    (a, b) => Number(b.meta.included) - Number(a.meta.included) || b.meta.number - a.meta.number,
  );
  const overlays = included.flatMap((msc) =>
    (msc.overlay?.change ?? []).map((change) => ({ msc: msc.meta.number, change })),
  );

  /** Marks the blocks of the MSC that added an endpoint or event. */
  const ownBlocks = (blocks: BlockView[], msc: number) =>
    blocks.map((b) => (b.msc === msc ? { ...b, own: true } : b));

  // What included MSCs' conversions give beyond their overlays.
  const blocksByOperation = new Map<string, BlockView[]>();
  const blocksByEvent = new Map<string, BlockView[]>();
  const textBlocks: BlockView[] = [];
  const unstableByOperation = new Map<string, UnstableView[]>();
  const unstableByEvent = new Map<string, UnstableView[]>();
  const eventKinds = new Map<string, EventKind>();
  for (const msc of included) {
    const number = msc.meta.number;
    for (const block of msc.conversion?.block ?? []) {
      const { anchor } = block;
      if (anchor.kind === "text") {
        textBlocks.push({ msc: number, change: block });
      } else if (anchor.api !== undefined && anchor.operation_id !== undefined) {
        push(blocksByOperation, `${anchor.api}/${anchor.operation_id}`, { msc: number, change: block });
      } else if (anchor.event !== undefined) {
        push(blocksByEvent, anchor.event, { msc: number, change: block });
      }
    }
    for (const { anchor, unstable } of msc.conversion?.unstable ?? []) {
      const view = { msc: number, pointer: anchor.pointer, name: unstable };
      if (anchor.api !== undefined && anchor.operation_id !== undefined) {
        push(unstableByOperation, `${anchor.api}/${anchor.operation_id}`, view);
      } else if (anchor.event !== undefined) {
        push(unstableByEvent, anchor.event, view);
      }
    }
    for (const { event, kind } of msc.conversion?.event_kind ?? []) {
      eventKinds.set(event, kind);
    }
  }

  const implementationNames = new Map(d.sources.map((s) => [s.id, s.name]));
  const implementationName = (id: string) => implementationNames.get(id) ?? id;

  // Areas.
  const areaById = new Map(d.areas.map((a) => [a.id, a]));
  const areasByDocument = new Map<string, S.AreaEntry[]>();
  for (const area of d.areas) {
    push(areasByDocument, area.document, area);
  }
  const areaRoute = (area: S.AreaEntry) => `/spec/${area.id.replace("#", "/")}/`;
  const areasByKey = new Map([...areasByDocument].map(([document, areas]) => [documentKey(document), areas]));
  // Room version fragments only make sense where room versions include
  // them, so they're left out of the tree (and so of the pager).
  const specTree = documentTree(
    [...areasByDocument].filter(([document]) => !isFragment(document)).map(([document, areas]) => {
      const { title, weight } = stripFrontMatter(d.specDocument(document) ?? "");
      return { key: documentKey(document), title: title ?? areas[0]!.title, weight };
    }),
  );
  const documentNodes = new Map<string, DocumentNode>();
  const areaSequence: S.AreaEntry[] = [];
  const walk = (nodes: DocumentNode[]) => {
    for (const node of nodes) {
      documentNodes.set(node.key, node);
      areaSequence.push(...(areasByKey.get(node.key) ?? []));
      walk(node.children);
    }
  };
  walk(specTree);
  const areaAt = (document: string, offset: number) =>
    areasByDocument.get(document)?.find((a) => a.start <= offset && offset < a.end);
  const areasOfEndpoint = new Map<string, S.AreaEntry[]>();
  const areasOfEvent = new Map<string, S.AreaEntry[]>();
  for (const area of d.areas) {
    for (const key of area.endpoints ?? []) {
      push(areasOfEndpoint, key, area);
    }
    for (const event of area.events ?? []) {
      push(areasOfEvent, event, area);
    }
  }

  // Annotations, by what they're about.
  const notesByOperation = new Map<string, Note[]>();
  const notesByEvent = new Map<string, Note[]>();
  const notesByEventType = new Map<string, Note[]>();
  const notesByArea = new Map<string, Note[]>();
  const notesByMsc = new Map<number, Note[]>();
  const placeBySchemaAnchor = (note: Note): boolean => {
    const anchor = noteAnchor(note);
    if (anchor?.kind !== "schema") {
      return false;
    }
    if (anchor.api !== undefined && anchor.operation_id !== undefined) {
      push(notesByOperation, `${anchor.api}/${anchor.operation_id}`, note);
      return true;
    }
    if (anchor.event !== undefined) {
      push(notesByEvent, anchor.event, note);
      return true;
    }
    return false;
  };
  const nitpicks: Extract<Note, { kind: "ambiguity" }>[] = [];
  for (const msc of d.mscs.values()) {
    for (const ambiguity of msc.ambiguities?.ambiguity ?? []) {
      const note: Note = { kind: "ambiguity", ambiguity, from: { msc: msc.meta.number } };
      if (ambiguity.severity === "low") {
        nitpicks.push(note);
        continue;
      }
      push(notesByMsc, msc.meta.number, note);
      placeBySchemaAnchor(note);
    }
    for (const thread of msc.threads) {
      push(notesByMsc, msc.meta.number, { kind: "thread", thread });
    }
  }
  for (const area of d.areas) {
    for (const ambiguity of d.areaReviews.get(area.id)?.ambiguities?.ambiguity ?? []) {
      const note: Note = { kind: "ambiguity", ambiguity, from: { area } };
      if (ambiguity.severity === "low") {
        nitpicks.push(note);
        continue;
      }
      push(notesByArea, area.id, note);
      placeBySchemaAnchor(note);
    }
  }
  for (const divergence of d.divergences) {
    const note: Note = {
      kind: "divergence",
      divergence,
      implementation: implementationName(divergence.implementation),
    };
    if (divergence.msc !== undefined) {
      push(notesByMsc, divergence.msc, note);
    }
    if (divergence.area !== undefined) {
      push(notesByArea, divergence.area, note);
    }
    placeBySchemaAnchor(note);
  }
  for (const ticket of d.tickets) {
    if (ticket.correlation?.relevant !== true) {
      continue;
    }
    for (const link of ticket.correlation.link ?? []) {
      const note: Note = { kind: "ticket", ticket, link };
      if (link.msc !== undefined) {
        push(notesByMsc, link.msc, note);
      }
      if (link.api !== undefined && link.operation_id !== undefined) {
        push(notesByOperation, `${link.api}/${link.operation_id}`, note);
      } else if (link.event !== undefined) {
        push(notesByEventType, link.event, note);
      }
    }
  }

  // Endpoints: the base spec's, then those MSCs propose.
  const changesByOperation = new Map<string, Proposed<SchemaChange>[]>();
  const changesByEvent = new Map<string, Proposed<SchemaChange>[]>();
  const removedOperations = new Map<string, number[]>();
  const removedEvents = new Map<string, number[]>();
  for (const { msc, change } of overlays) {
    switch (change.change) {
      case "schema-added":
      case "schema-removed":
      case "schema-changed": {
        const { api, operation_id, event } = change.anchor;
        if (api !== undefined && operation_id !== undefined) {
          push(changesByOperation, `${api}/${operation_id}`, { msc, change });
        } else if (event !== undefined) {
          push(changesByEvent, event, { msc, change });
        }
        break;
      }
      case "endpoint-removed":
        push(removedOperations, `${change.api}/${change.operation_id}`, msc);
        break;
      case "event-removed":
        push(removedEvents, change.event, msc);
        break;
    }
  }

  const endpointPages = new Map<string, EndpointPage>();
  const routables: Routable[] = [];
  const operationRoutes = new Map<string, string>();
  const anchorRoutes = new Map<string, string>();
  const addOperation = (view: OperationView, section: string, version: string | undefined) => {
    let page = endpointPages.get(view.route);
    if (page === undefined) {
      page = {
        route: view.route,
        section,
        version,
        path: view.path,
        operations: [],
        aliases: [],
        areas: [],
      };
      endpointPages.set(view.route, page);
      routables.push({ path: view.path, target: view.route });
    }
    page.operations.push(view);
    const key = `${view.api}/${view.operationId}`;
    for (const area of areasOfEndpoint.get(key) ?? []) {
      if (!page.areas.includes(area)) {
        page.areas.push(area);
      }
    }
    if (!operationRoutes.has(key)) {
      operationRoutes.set(key, pageHref(view.route));
    }
    anchorRoutes.set(endpointAnchor(view.method, view.path), pageHref(view.route));
  };
  for (const entry of d.endpoints) {
    const key = `${entry.api}/${entry.operation_id}`;
    addOperation(
      {
        api: entry.api,
        operationId: entry.operation_id,
        method: entry.method,
        path: entry.path,
        route: entry.route,
        operation: d.operation(entry.api, entry.operation_id),
        entry,
        addedBy: undefined,
        removedBy: removedOperations.get(key) ?? [],
        changes: changesByOperation.get(key) ?? [],
        blocks: blocksByOperation.get(key) ?? [],
        unstable: unstableByOperation.get(key) ?? [],
        notes: notesByOperation.get(key) ?? [],
      },
      entry.section,
      entry.version,
    );
  }
  for (const { msc, change } of overlays) {
    if (change.change !== "endpoint-added") {
      continue;
    }
    const [, section, version] = /^\/api\/([^/]+)\/([^/]+)/.exec(change.route) ?? [];
    addOperation(
      {
        api: change.api,
        operationId: change.operation_id,
        method: change.method,
        path: change.path,
        route: change.route,
        operation: JSON.parse(change.operation_json) as OpenApiOperation,
        entry: undefined,
        addedBy: msc,
        removedBy: [],
        changes: [],
        blocks: ownBlocks(blocksByOperation.get(`${change.api}/${change.operation_id}`) ?? [], msc),
        unstable: unstableByOperation.get(`${change.api}/${change.operation_id}`) ?? [],
        notes: notesByOperation.get(`${change.api}/${change.operation_id}`) ?? [],
      },
      section ?? "other",
      version,
    );
  }
  for (const msc of included) {
    for (const alias of msc.conversion?.alias ?? []) {
      // Older conversions alias some paths to themselves.
      if (alias.unstable_path === alias.stable_path) {
        continue;
      }
      const target = [...endpointPages.values()].find((p) => p.path === alias.stable_path);
      // Aliases are per method, but methods share a page (and their path).
      const known = target?.aliases.some((a) => a.path === alias.unstable_path && a.msc === msc.meta.number);
      if (target !== undefined && !known) {
        target.aliases.push({ path: alias.unstable_path, msc: msc.meta.number });
        routables.push({ path: alias.unstable_path, target: target.route, alias: true });
      }
    }
  }
  for (const page of endpointPages.values()) {
    page.operations.sort(
      (a, b) =>
        Number(a.addedBy !== undefined) - Number(b.addedBy !== undefined) ||
        compareMethods(a.method, b.method) ||
        (a.addedBy ?? 0) - (b.addedBy ?? 0),
    );
  }

  const disambiguation = new Map<string, EndpointPage[]>();
  for (const [route, targets] of routeTable(routables)) {
    disambiguation.set(
      route,
      [...targets].sort().map((t) => endpointPages.get(t)!),
    );
  }

  // Events.
  const eventPages = new Map<string, EventPage>();
  const eventPage = (eventType: string) => {
    let page = eventPages.get(eventType);
    if (page === undefined) {
      page = {
        eventType,
        variants: [],
        notes: notesByEventType.get(eventType) ?? [],
        areas: [],
      };
      eventPages.set(eventType, page);
    }
    return page;
  };
  const addEvent = (page: EventPage, view: EventView) => {
    page.variants.push(view);
    for (const area of areasOfEvent.get(view.name) ?? []) {
      if (!page.areas.includes(area)) {
        page.areas.push(area);
      }
    }
  };
  for (const entry of d.events) {
    addEvent(eventPage(entry.event_type), {
      name: entry.name,
      variant: entry.variant,
      schema: d.eventSchema(entry.name),
      entry,
      addedBy: undefined,
      removedBy: removedEvents.get(entry.name) ?? [],
      changes: changesByEvent.get(entry.name) ?? [],
      blocks: blocksByEvent.get(entry.name) ?? [],
      unstable: unstableByEvent.get(entry.name) ?? [],
      kind: undefined,
      notes: notesByEvent.get(entry.name) ?? [],
    });
  }
  for (const { msc, change } of overlays) {
    if (change.change !== "event-added") {
      continue;
    }
    const [eventType, variant] = change.event.split("$");
    addEvent(eventPage(eventType!), {
      name: change.event,
      variant,
      schema: JSON.parse(change.schema_json) as JsonSchema,
      entry: undefined,
      addedBy: msc,
      removedBy: [],
      changes: [],
      blocks: ownBlocks(blocksByEvent.get(change.event) ?? [], msc),
      unstable: unstableByEvent.get(change.event) ?? [],
      kind: eventKinds.get(change.event),
      notes: notesByEvent.get(change.event) ?? [],
    });
  }
  for (const page of eventPages.values()) {
    page.variants.sort(
      (a, b) =>
        Number(a.addedBy !== undefined) - Number(b.addedBy !== undefined) ||
        (a.variant ?? "").localeCompare(b.variant ?? ""),
    );
  }

  // Blocks in prose, by area.
  const blocksByArea = new Map<string, BlockView[]>();
  const blockArea = new Map<S.MscBlock, S.AreaEntry>();
  for (const view of textBlocks) {
    const { anchor } = view.change;
    if (anchor.kind !== "text") {
      continue;
    }
    const path = anchor.document.replace(/^spec:/, "");
    const area =
      areaAt(path, anchor.start) ??
      areasByDocument.get(path)?.find((a) => a.heading === anchor.heading) ??
      areasByDocument.get(path)?.[0];
    if (area !== undefined) {
      push(blocksByArea, area.id, view);
      blockArea.set(view.change, area);
    }
  }

  // Links in spec prose.
  const headingRoutes = new Map<string, string>();
  for (const [document, areas] of areasByDocument) {
    const text = d.specDocument(document);
    const key = documentKey(document);
    for (const { id, start } of text === undefined ? [] : headingOffsets(text)) {
      const area = areas.find((a) => a.start <= start && start < a.end);
      if (area !== undefined) {
        headingRoutes.set(`${key}#${id}`, `${areaRoute(area)}#${id}`);
      }
    }
  }
  // Hugo renders included documents (modules, room version fragments) as
  // part of the document including them, so links go to their headings
  // through it.
  for (const document of areasByDocument.keys()) {
    const key = documentKey(document);
    for (const included of includes(d.specDocument(document) ?? "")) {
      const prefix = `${documentKey(included)}#`;
      for (const [heading, route] of headingRoutes) {
        const at = `${key}#${heading.slice(prefix.length)}`;
        if (heading.startsWith(prefix) && !headingRoutes.has(at)) {
          headingRoutes.set(at, route);
        }
      }
    }
  }
  // Schemas included in prose have Hugo's anchors: `definition-clientevent`.
  const definitionRoutes = new Map<string, string>();
  for (const [document, areas] of areasByDocument) {
    const text = d.specDocument(document) ?? "";
    for (const match of text.matchAll(/\{\{%\s*(definition|event-fields)\s([^%]*)%\}\}/g)) {
      const code = parseShortcode(match[0]);
      const title = code?.kind === "definition" ? d.definition(code.path)?.title : undefined;
      const start = Buffer.byteLength(text.slice(0, match.index));
      const area = areas.find((a) => a.start <= start && start < a.end);
      if (title !== undefined && area !== undefined) {
        const id = `definition-${headingId(title)}`;
        definitionRoutes.set(id, `${areaRoute(area)}#${id}`);
      }
    }
  }
  const eventAnchors = new Map<string, string>();
  for (const eventType of eventPages.keys()) {
    eventAnchors.set(eventType.replace(/[^a-z0-9_-]/gi, "").toLowerCase(), `/event/${eventType}/`);
  }

  // Hugo's anchors for an endpoint's schemas start with the endpoint's:
  // `post_matrixclientv3useruseridfilter_request_roomfilter`.
  const endpointPartRoute = (fragment: string): string | undefined => {
    for (let end = fragment.lastIndexOf("_"); end > 0; end = fragment.lastIndexOf("_", end - 1)) {
      const route = anchorRoutes.get(fragment.slice(0, end));
      if (route !== undefined) {
        return route;
      }
    }
    return undefined;
  };
  const specHref = (href: string, document: string): string => {
    if (/^[a-z]+:/i.test(href)) {
      return href;
    }
    const hash = href.indexOf("#");
    const path = hash === -1 ? href : href.slice(0, hash);
    const fragment = hash === -1 ? "" : href.slice(hash + 1);
    const key = path === "" ? documentKey(document) : path.replace(/^\/|\/$/g, "") || "index";
    if (fragment !== "") {
      const target =
        anchorRoutes.get(fragment) ??
        endpointPartRoute(fragment) ??
        definitionRoutes.get(fragment) ??
        eventAnchors.get(fragment) ??
        headingRoutes.get(`${key}#${fragment}`);
      if (target !== undefined) {
        return target;
      }
    } else {
      if (documentNodes.has(key)) {
        return documentRoute(key);
      }
    }
    return `${SPEC_SITE}/${key === "index" ? "" : `${key}/`}${fragment === "" ? "" : `#${fragment}`}`;
  };

  const mscHref = (href: string, msc: Msc): string => {
    if (/^[a-z]+:/i.test(href) || href.startsWith("#")) {
      return href;
    }
    const proposals = d.sources.find((s) => s.kind === "proposals");
    const base = (proposals?.repository ?? "").replace(/\.git$/, "");
    const dir = (msc.meta.proposal_path ?? "proposals/x").replace(/[^/]*$/, "");
    const commit = msc.meta.head_commit ?? "main";
    return new URL(href, `${base}/blob/${commit}/${dir}`).toString();
  };

  return {
    data: d,
    mscs,
    endpointPages,
    disambiguation,
    eventPages,
    areaRoute,
    areaById: (id) => areaById.get(id),
    documentAreas: (document) => areasByDocument.get(document) ?? [],
    specTree,
    documentNode: (key) => documentNodes.get(key),
    documentNodes: () => documentNodes.values(),
    documentAncestors: (key) => {
      const out: DocumentNode[] = [];
      const visit = (nodes: DocumentNode[]): boolean =>
        nodes.some((n) => {
          out.push(n);
          if (n.key === key || visit(n.children)) {
            return true;
          }
          out.pop();
          return false;
        });
      visit(specTree);
      return out;
    },
    keyAreas: (key) => areasByKey.get(key) ?? [],
    areaSequence,
    areaBlocks: (area) => blocksByArea.get(area.id) ?? [],
    mscBlocks: (msc) =>
      (msc.conversion?.block ?? []).map((block) => {
        const { anchor } = block;
        if (anchor.kind === "text") {
          const area = blockArea.get(block);
          return {
            block,
            href: area && areaRoute(area),
            label: area?.title ?? anchor.document.replace(/^spec:/, ""),
          };
        }
        if (anchor.event !== undefined) {
          const eventType = anchor.event.split("$")[0]!;
          return {
            block,
            href: eventPages.has(eventType) ? `/event/${eventType}/#${anchor.event}` : undefined,
            label: `\`${anchor.event}\``,
          };
        }
        const key = `${anchor.api}/${anchor.operation_id}`;
        const view = [...endpointPages.values()]
          .flatMap((p) => p.operations)
          .find((o) => `${o.api}/${o.operationId}` === key);
        return {
          block,
          href: operationRoutes.get(key),
          label: view === undefined ? `\`${key}\`` : `${view.method} \`${view.path}\``,
        };
      }),
    areaNotes: (area) => notesByArea.get(area.id) ?? [],
    mscNotes: (msc) => notesByMsc.get(msc.meta.number) ?? [],
    nitpicks,
    implementationName,
    endpointHref: (api, operationId) => operationRoutes.get(`${api}/${operationId}`),
    eventHref: (event) => {
      const eventType = event.split("$")[0]!;
      return eventPages.has(eventType) ? `/event/${eventType}/` : undefined;
    },
    specHref,
    mscHref,
  };
}

let cached: Site | undefined;

export function site(): Site {
  cached ??= build(data());
  return cached;
}

/** A note as listed on a page, with the ID its markers link to. */
export interface NumberedNote {
  note: Note;
  id: string;
}

export function numbered(notes: Note[], prefix: string): NumberedNote[] {
  return notes.map((note, i) => ({ note, id: `${prefix}note-${i + 1}` }));
}

/** A short label and title, for markers and lists. */
export function noteSummary(note: Note): { label: string; title: string } {
  switch (note.kind) {
    case "ambiguity":
      return {
        label: note.ambiguity.resolved === true ? "Resolved ambiguity" : "Ambiguity",
        title: note.ambiguity.title,
      };
    case "divergence":
      return {
        label: `${note.divergence.fixed_in ? "Fixed divergence" : "Divergence"} in ${note.implementation}`,
        title: note.divergence.title,
      };
    case "ticket":
      return {
        label: `Ticket ${note.ticket.repository}#${note.ticket.number}`,
        title: note.ticket.title,
      };
    case "thread": {
      const line = note.thread.excerpt.trim().split("\n")[0] ?? "";
      return {
        label: `Review thread by ${note.thread.author}`,
        title: line.length > 120 ? `${line.slice(0, 119)}…` : line,
      };
    }
  }
}
