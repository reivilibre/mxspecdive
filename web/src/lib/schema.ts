// Turns resolved JSON Schemas into rows of a property table. Rows keep the
// JSON Pointer of their schema in the resolved document, which is what
// overlays and schema anchors point at.

import type { JsonSchema } from "../data/openapi.ts";

/** Only what's needed of a proposed schema change. */
export interface ProposedSchemaChange {
  msc: number;
  change:
    | { change: "schema-added"; anchor: { pointer: string }; new_json: string }
    | { change: "schema-removed"; anchor: { pointer: string }; old_json: string }
    | { change: "schema-changed"; anchor: { pointer: string }; old_json: string; new_json: string };
}

export interface Row {
  /** Dotted path: `content.tags[].tag`. */
  path: string;
  pointer: string;
  schema: JsonSchema;
  required: boolean;
  depth: number;
  /** The MSC proposing this property, if it's new. */
  addedBy: number | undefined;
}

export function escapePointer(token: string): string {
  return token.replace(/~/g, "~0").replace(/\//g, "~1");
}

/** Keywords under a property that describe the property itself. */
const NESTING = new Set([
  "properties",
  "items",
  "allOf",
  "oneOf",
  "anyOf",
  "additionalProperties",
  "patternProperties",
]);

/** Whether a change at `pointer` is about the property at `row`. */
export function appliesTo(pointer: string, row: string): boolean {
  if (pointer === row) {
    return true;
  }
  if (!pointer.startsWith(`${row}/`)) {
    return false;
  }
  const next = pointer.slice(row.length + 1).split("/")[0]!;
  return !NESTING.has(next);
}

/** The properties of an object schema, including those from `allOf`. */
function ownProperties(
  schema: JsonSchema,
  pointer: string,
): { name: string; schema: JsonSchema; pointer: string; required: boolean }[] {
  const out: { name: string; schema: JsonSchema; pointer: string; required: boolean }[] = [];
  const required = new Set<string>();
  const collect = (s: JsonSchema, p: string) => {
    for (const name of s.required ?? []) {
      required.add(name);
    }
    (s.allOf ?? []).forEach((part, i) => collect(part, `${p}/allOf/${i}`));
    for (const [name, property] of Object.entries(s.properties ?? {})) {
      const existing = out.findIndex((o) => o.name === name);
      const entry = {
        name,
        schema: property,
        pointer: `${p}/properties/${escapePointer(name)}`,
        required: false,
      };
      if (existing === -1) {
        out.push(entry);
      } else {
        out[existing] = entry;
      }
    }
  };
  collect(schema, pointer);
  return out.map((o) => ({ ...o, required: required.has(o.name) }));
}

const MAX_DEPTH = 6;

/**
 * The rows of `schema` (at `pointer`), with properties that `changes`
 * propose added in their place.
 */
export function rows(
  schema: JsonSchema,
  pointer: string,
  changes: ProposedSchemaChange[] = [],
): Row[] {
  const out: Row[] = [];
  const visit = (s: JsonSchema, p: string, prefix: string, depth: number) => {
    if (depth > MAX_DEPTH) {
      return;
    }
    if (s.type === "array" && s.items !== undefined) {
      visit(s.items, `${p}/items`, `${prefix}[]`, depth);
      return;
    }
    const properties = ownProperties(s, p).map((o) => ({ ...o, addedBy: undefined as number | undefined }));
    for (const { msc, change } of changes) {
      const match = new RegExp(`^${p.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}/properties/([^/]+)$`).exec(
        change.anchor.pointer,
      );
      if (change.change === "schema-added" && match !== null) {
        const name = match[1]!.replace(/~1/g, "/").replace(/~0/g, "~");
        if (!properties.some((o) => o.name === name)) {
          properties.push({
            name,
            schema: JSON.parse(change.new_json) as JsonSchema,
            pointer: change.anchor.pointer,
            required: false,
            addedBy: msc,
          });
        }
      }
    }
    for (const property of properties) {
      const path = prefix === "" ? property.name : `${prefix}.${property.name}`;
      out.push({
        path,
        pointer: property.pointer,
        schema: property.schema,
        required: property.required,
        depth,
        addedBy: property.addedBy,
      });
      visit(property.schema, property.pointer, path, depth + 1);
    }
  };
  visit(schema, pointer, "", 0);
  return out;
}

export function typeLabel(schema: JsonSchema): string {
  const options = schema.oneOf ?? schema.anyOf;
  if (options !== undefined) {
    return options.map(typeLabel).join(" | ");
  }
  if (Array.isArray(schema.type)) {
    return schema.type.map((type) => typeLabel({ ...schema, type })).join(" | ");
  }
  switch (schema.type) {
    case "array":
      return `[${schema.items === undefined ? "any" : typeLabel(schema.items)}]`;
    case "object":
    case undefined:
      if (schema.title !== undefined) {
        return schema.title;
      }
      if (typeof schema.additionalProperties === "object") {
        return `{string: ${typeLabel(schema.additionalProperties)}}`;
      }
      if (schema.allOf !== undefined) {
        return schema.allOf.map(typeLabel).find((l) => l !== "any") ?? "object";
      }
      return schema.type ?? "any";
    default:
      return schema.type;
  }
}

/** Constraints worth showing next to a property. */
export function constraints(schema: JsonSchema): string[] {
  const out: string[] = [];
  if (schema.format !== undefined) {
    out.push(`format: ${schema.format}`);
  }
  for (const key of ["minLength", "maxLength", "minimum", "maximum"] as const) {
    if (schema[key] !== undefined) {
      out.push(`${key}: ${schema[key]}`);
    }
  }
  if (schema.pattern !== undefined) {
    out.push(`pattern: ${schema.pattern}`);
  }
  if (schema.enum !== undefined) {
    out.push(`one of: ${schema.enum.map((e) => JSON.stringify(e)).join(", ")}`);
  }
  if (schema.default !== undefined) {
    out.push(`default: ${JSON.stringify(schema.default)}`);
  }
  return out;
}
