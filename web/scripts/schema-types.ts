// Generates TypeScript types from the data repo's JSON Schema (as written by
// `msd schema`). Handles just what schemars emits for our types.
//
// Usage: node scripts/schema-types.ts <schema.json> <out.ts>

import { readFileSync, writeFileSync } from "node:fs";

interface JsonSchema {
  $ref?: string;
  type?: string | string[];
  const?: string;
  enum?: string[];
  description?: string;
  properties?: Record<string, JsonSchema>;
  required?: string[];
  additionalProperties?: boolean | JsonSchema;
  items?: JsonSchema;
  oneOf?: JsonSchema[];
  anyOf?: JsonSchema[];
}

const PRIMITIVES: Record<string, string> = {
  string: "string",
  integer: "number",
  number: "number",
  boolean: "boolean",
  null: "null",
};

function comment(description: string | undefined, indent: string): string {
  if (description === undefined) {
    return "";
  }
  const lines = description.split("\n");
  if (lines.length === 1) {
    return `${indent}/** ${description} */\n`;
  }
  return `${indent}/**\n${lines.map((l) => `${indent} *${l ? ` ${l}` : ""}`).join("\n")}\n${indent} */\n`;
}

/** The schema minus a `null` alternative: absent fields stand for null. */
function withoutNull(schema: JsonSchema): JsonSchema {
  if (Array.isArray(schema.type)) {
    const types = schema.type.filter((t) => t !== "null");
    return { ...schema, type: types.length === 1 ? types[0]! : types };
  }
  for (const key of ["anyOf", "oneOf"] as const) {
    const options = schema[key];
    if (options !== undefined) {
      const rest = options.filter((o) => o.type !== "null");
      if (rest.length === 1) {
        const description = schema.description ?? rest[0]!.description;
        return { ...rest[0], ...(description === undefined ? {} : { description }) };
      }
      return { ...schema, [key]: rest };
    }
  }
  return schema;
}

function typeOf(schema: JsonSchema, indent: string): string {
  if (schema.$ref !== undefined) {
    return schema.$ref.replace("#/$defs/", "");
  }
  if (schema.const !== undefined) {
    return JSON.stringify(schema.const);
  }
  if (schema.enum !== undefined) {
    return schema.enum.map((e) => JSON.stringify(e)).join(" | ");
  }
  const options = schema.oneOf ?? schema.anyOf;
  if (options !== undefined) {
    return options.map((o) => `\n${indent}  | ${typeOf(o, `${indent}  `)}`).join("");
  }
  if (Array.isArray(schema.type)) {
    return schema.type.map((t) => typeOf({ ...schema, type: t }, indent)).join(" | ");
  }
  switch (schema.type) {
    case "array":
      return `${wrap(typeOf(schema.items ?? {}, indent))}[]`;
    case "object":
      if (schema.properties === undefined) {
        const values = schema.additionalProperties;
        return `Record<string, ${typeof values === "object" ? typeOf(values, indent) : "unknown"}>`;
      }
      return objectBody(schema, indent);
    case undefined:
      return "unknown";
    default:
      return PRIMITIVES[schema.type] ?? "unknown";
  }
}

function wrap(type: string): string {
  return /^[\w.<>, "[\]]+$/.test(type) ? type : `(${type})`;
}

function objectBody(schema: JsonSchema, indent: string): string {
  const required = new Set(schema.required ?? []);
  let body = "{\n";
  for (const [name, property] of Object.entries(schema.properties ?? {})) {
    const optional = !required.has(name);
    const type = optional ? withoutNull(property) : property;
    body += comment(property.description, `${indent}  `);
    body += `${indent}  ${name}${optional ? "?" : ""}: ${typeOf(type, `${indent}  `)};\n`;
  }
  return `${body}${indent}}`;
}

export function generate(document: { $defs: Record<string, JsonSchema> }): string {
  let out =
    "// Generated from schema/data.schema.json by scripts/schema-types.ts.\n" +
    "// Do not edit: run `npm run schema-types`.\n";
  const names = Object.keys(document.$defs).sort();
  for (const name of names) {
    const schema = document.$defs[name]!;
    out += "\n" + comment(schema.description, "");
    if (schema.type === "object" && schema.properties !== undefined) {
      out += `export interface ${name} ${objectBody(schema, "")}\n`;
    } else {
      const type = typeOf(schema, "");
      out += `export type ${name} =${type.startsWith("\n") ? "" : " "}${type};\n`;
    }
  }
  return out;
}

if (import.meta.main) {
  const [input, output] = process.argv.slice(2);
  if (input === undefined || output === undefined) {
    throw new Error("usage: schema-types.ts <schema.json> <out.ts>");
  }
  writeFileSync(output, generate(JSON.parse(readFileSync(input, "utf8"))));
}
