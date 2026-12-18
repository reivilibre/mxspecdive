// Reads the data repo (at `MSD_DATA`), checking every structured file
// against the schema the updater publishes (`schema/data.schema.json`), so
// that a mismatch between the two fails the build rather than the pages.

import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";

import { Ajv2020 } from "ajv/dist/2020.js";
import { parse as parseToml } from "smol-toml";

import schemaDocument from "../../../schema/data.schema.json" with { type: "json" };
import type { JsonSchema, OpenApiOperation } from "./openapi.ts";
import type * as S from "./schema.ts";

export interface Msc {
  meta: S.MscMeta;
  text: string | undefined;
  threads: S.Thread[];
  conversion: S.Conversion | undefined;
  overlay: S.Overlay | undefined;
  ambiguities: S.Ambiguities | undefined;
  support: S.Support[];
}

export interface AreaReview {
  ambiguities: S.Ambiguities | undefined;
  support: S.Support[];
}

export interface Data {
  root: string;
  sources: S.SourceEntry[];
  specCommit: string;
  endpoints: S.EndpointEntry[];
  events: S.EventEntry[];
  areas: S.AreaEntry[];
  /** By number. */
  mscs: Map<number, Msc>;
  /** By area ID. */
  areaReviews: Map<string, AreaReview>;
  divergences: S.Divergence[];
  tickets: S.Ticket[];
  progress: S.Progress[];
  gaps: S.Gap[];
  operation(api: string, operationId: string): OpenApiOperation;
  eventSchema(name: string): JsonSchema;
  /** A schema the spec's prose includes, by path under matrix-spec's `data/`. */
  definition(path: string): JsonSchema | undefined;
  /** A markdown file in the matrix-spec checkout. */
  specDocument(path: string): string | undefined;
}

const SPEC_CHECKOUT = "sources/matrix-spec";

const ajv = new Ajv2020({ validateFormats: false, allowUnionTypes: true });
{
  // `files` describes the data repo's layout; it isn't a schema keyword.
  const { files: _files, ...schema } = schemaDocument;
  ajv.addSchema({ ...schema, $id: "msd" });
}

function check<T>(rel: string, definition: string, value: unknown): T {
  const validate = ajv.getSchema(`msd#/$defs/${definition}`);
  if (validate === undefined) {
    throw new Error(`no schema for ${definition}`);
  }
  if (!validate(value)) {
    throw new Error(`${rel} doesn't match ${definition}: ${ajv.errorsText(validate.errors)}`);
  }
  return value as T;
}

function readText(root: string, rel: string): string | undefined {
  const path = join(root, rel);
  return existsSync(path) ? readFileSync(path, "utf8") : undefined;
}

function readToml<T>(root: string, rel: string, definition: string): T | undefined {
  const text = readText(root, rel);
  if (text === undefined) {
    return undefined;
  }
  return check<T>(rel, definition, parseToml(text));
}

function requireToml<T>(root: string, rel: string, definition: string): T {
  const value = readToml<T>(root, rel, definition);
  if (value === undefined) {
    throw new Error(`${rel} is missing from the data repo at ${root}`);
  }
  return value;
}

function list(root: string, rel: string): string[] {
  const path = join(root, rel);
  return existsSync(path) ? readdirSync(path).sort() : [];
}

/** Every `.toml` file under `rel`, recursively. */
function walkToml(root: string, rel: string): string[] {
  return list(root, rel).flatMap((name) => {
    const child = `${rel}/${name}`;
    if (statSync(join(root, child)).isDirectory()) {
      return walkToml(root, child);
    }
    return name.endsWith(".toml") ? [child] : [];
  });
}

function supportIn(root: string, dir: string): S.Support[] {
  return list(root, `${dir}/support`)
    .filter((name) => name.endsWith(".toml"))
    .map((name) => requireToml<S.Support>(root, `${dir}/support/${name}`, "Support"));
}

function loadMsc(root: string, number: string): Msc | undefined {
  const dir = `msc/${number}`;
  const meta = readToml<S.MscMeta>(root, `${dir}/meta.toml`, "MscMeta");
  if (meta === undefined) {
    return undefined;
  }
  return {
    meta,
    text: readText(root, `${dir}/text.md`),
    threads: readToml<S.Threads>(root, `${dir}/threads.toml`, "Threads")?.thread ?? [],
    conversion: readToml(root, `${dir}/conversion.toml`, "Conversion"),
    overlay: readToml(root, `${dir}/overlay.toml`, "Overlay"),
    ambiguities: readToml(root, `${dir}/ambiguities.toml`, "Ambiguities"),
    support: supportIn(root, dir),
  };
}

/** The pinned spec must be the one `spec/` was exported from: areas are
 * byte ranges into its files. */
function checkSpecCheckout(root: string, commit: string): void {
  const checkout = join(root, SPEC_CHECKOUT);
  if (!existsSync(join(checkout, "content"))) {
    throw new Error(`${SPEC_CHECKOUT} isn't checked out in the data repo at ${root}`);
  }
  const head = execFileSync("git", ["-C", checkout, "rev-parse", "HEAD"], {
    encoding: "utf8",
  }).trim();
  if (head !== commit) {
    throw new Error(`${SPEC_CHECKOUT} is at ${head}, but spec/ was exported from ${commit}`);
  }
}

function load(root: string): Data {
  const specCommit = requireToml<S.SpecMeta>(root, "spec/meta.toml", "SpecMeta").commit;
  checkSpecCheckout(root, specCommit);

  const mscs = new Map<number, Msc>();
  for (const name of list(root, "msc")) {
    const msc = loadMsc(root, name);
    if (msc !== undefined) {
      mscs.set(msc.meta.number, msc);
    }
  }

  const areas = requireToml<S.AreaIndex>(root, "spec/areas.toml", "AreaIndex").area;
  const areaReviews = new Map<string, AreaReview>();
  for (const area of areas) {
    const ambiguities = readToml<S.Ambiguities>(root, `${area.dir}/ambiguities.toml`, "Ambiguities");
    const support = supportIn(root, area.dir);
    if (ambiguities !== undefined || support.length > 0) {
      areaReviews.set(area.id, { ambiguities, support });
    }
  }

  const gaps = readToml<S.Gaps>(root, "gaps.toml", "Gaps");
  const operations = new Map<string, OpenApiOperation>();
  const eventSchemas = new Map<string, JsonSchema>();
  const documents = new Map<string, string | undefined>();

  return {
    root,
    sources: requireToml<S.SourceIndex>(root, "sources.toml", "SourceIndex").source,
    specCommit,
    endpoints: requireToml<S.EndpointIndex>(root, "spec/endpoints.toml", "EndpointIndex").endpoint,
    events: requireToml<S.EventIndex>(root, "spec/events.toml", "EventIndex").event,
    areas,
    mscs,
    areaReviews,
    divergences: walkToml(root, "divergence").map((rel) =>
      requireToml<S.Divergence>(root, rel, "Divergence"),
    ),
    tickets: walkToml(root, "tickets").map((rel) => requireToml<S.Ticket>(root, rel, "Ticket")),
    progress: gaps?.progress ?? [],
    gaps: gaps?.gap ?? [],
    operation(api, operationId) {
      const key = `${api}/${operationId}`;
      let operation = operations.get(key);
      if (operation === undefined) {
        operation = JSON.parse(
          readFileSync(join(root, `spec/operations/${key}.json`), "utf8"),
        ) as OpenApiOperation;
        operations.set(key, operation);
      }
      return operation;
    },
    eventSchema(name) {
      let schema = eventSchemas.get(name);
      if (schema === undefined) {
        schema = JSON.parse(readFileSync(join(root, `spec/events/${name}.json`), "utf8")) as JsonSchema;
        eventSchemas.set(name, schema);
      }
      return schema;
    },
    definition(path) {
      const text = readText(root, `spec/definitions/${path}.json`);
      return text === undefined ? undefined : (JSON.parse(text) as JsonSchema);
    },
    specDocument(path) {
      if (!documents.has(path)) {
        documents.set(path, readText(root, `${SPEC_CHECKOUT}/${path}`));
      }
      return documents.get(path);
    },
  };
}

let cached: Data | undefined;

/** The data repo, loaded once per build. */
export function data(): Data {
  if (cached === undefined) {
    const root = process.env["MSD_DATA"];
    if (root === undefined || root === "") {
      throw new Error("set MSD_DATA to a checkout of the data repo");
    }
    cached = load(root);
  }
  return cached;
}
