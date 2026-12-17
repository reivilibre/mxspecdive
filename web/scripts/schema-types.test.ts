import assert from "node:assert/strict";
import { test } from "node:test";

import { generate } from "./schema-types.ts";

const schema = {
  $defs: {
    Meta: {
      description: "An MSC.",
      type: "object",
      additionalProperties: false,
      properties: {
        number: { type: "integer", format: "uint32", minimum: 0 },
        title: { type: "string", description: "Plain text." },
        labels: { type: "array", items: { type: "string" } },
        reason: { type: ["string", "null"] },
        state: { $ref: "#/$defs/State" },
        anchor: { anyOf: [{ $ref: "#/$defs/Anchor" }, { type: "null" }] },
        included: { type: "boolean" },
      },
      required: ["number", "title", "labels", "state"],
    },
    State: { type: "string", enum: ["open", "closed"] },
    Inputs: { type: "object", additionalProperties: { type: "string" } },
    Anchor: {
      oneOf: [
        {
          type: "object",
          properties: {
            kind: { type: "string", const: "text" },
            exact: { type: "string" },
          },
          required: ["kind", "exact"],
        },
        {
          type: "object",
          properties: {
            kind: { type: "string", const: "schema" },
            pointer: { type: "string" },
          },
          required: ["kind", "pointer"],
        },
      ],
    },
  },
};

test("generates interfaces, unions and aliases", () => {
  const out = generate(schema);
  assert.match(out, /\/\*\* An MSC\. \*\/\nexport interface Meta \{/);
  assert.match(out, /\n  number: number;\n/);
  assert.match(out, /\n  \/\*\* Plain text\. \*\/\n  title: string;\n/);
  assert.match(out, /\n  labels: string\[\];\n/);
  // Absent in TOML rather than null.
  assert.match(out, /\n  reason\?: string;\n/);
  assert.match(out, /\n  anchor\?: Anchor;\n/);
  assert.match(out, /\n  included\?: boolean;\n/);
  assert.match(out, /export type State = "open" \| "closed";/);
  assert.match(out, /export type Inputs = Record<string, string>;/);
  assert.match(
    out,
    /export type Anchor =\n {2}\| \{\n {4}kind: "text";\n {4}exact: string;\n {2}\}\n {2}\| \{\n {4}kind: "schema";/,
  );
});

test("output is sorted and stable", () => {
  assert.equal(generate(schema), generate(schema));
  const out = generate(schema);
  assert.ok(out.indexOf("type Anchor") < out.indexOf("type Inputs"));
});
