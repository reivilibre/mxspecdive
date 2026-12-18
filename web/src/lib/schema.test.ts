import assert from "node:assert/strict";
import { test } from "node:test";

import { appliesTo, escapePointer, mapTypes, rows, typeLabel } from "./schema.ts";

const EVENT = {
  allOf: [{ properties: { type: { type: "string" }, sender: { type: "string" } }, required: ["type"] }],
  properties: {
    content: {
      type: "object",
      properties: {
        name: { type: "string", description: "The name." },
        tags: { type: "array", items: { type: "object", properties: { tag: { type: "string" } } } },
      },
      required: ["name"],
    },
  },
  type: "object",
};

test("rows flatten nested objects, arrays and allOf, keeping pointers", () => {
  const out = rows(EVENT, "").map((r) => [r.path, r.pointer, r.required]);
  assert.deepEqual(out, [
    ["type", "/allOf/0/properties/type", true],
    ["sender", "/allOf/0/properties/sender", false],
    ["content", "/properties/content", false],
    ["content.name", "/properties/content/properties/name", true],
    ["content.tags", "/properties/content/properties/tags", false],
    ["content.tags[].tag", "/properties/content/properties/tags/items/properties/tag", false],
  ]);
});

test("proposed properties become rows", () => {
  const out = rows(EVENT, "", [
    {
      msc: 1234,
      change: {
        change: "schema-added",
        anchor: { pointer: "/properties/content/properties/topic" },
        new_json: '{"type": "string"}',
      },
    },
  ]);
  const topic = out.find((r) => r.path === "content.topic");
  assert.equal(topic?.addedBy, 1234);
  assert.equal(topic?.pointer, "/properties/content/properties/topic");
});

test("changes apply to the property they're about, not its children", () => {
  const row = "/properties/content/properties/name";
  assert.ok(appliesTo(row, row));
  assert.ok(appliesTo(`${row}/maxLength`, row));
  assert.ok(appliesTo(`${row}/enum/0`, row));
  assert.ok(!appliesTo(`${row}/properties/x`, row));
  assert.ok(!appliesTo(`${row}/items/properties/x`, row));
  assert.ok(!appliesTo("/properties/content/properties/names", row));
});

test("type labels", () => {
  assert.equal(typeLabel({ type: "string" }), "string");
  assert.equal(typeLabel({ type: ["string", "null"] }), "string | null");
  assert.equal(typeLabel({ type: "array", items: { type: "string" } }), "[string]");
  assert.equal(typeLabel({ type: "object", title: "Event" }), "Event");
  assert.equal(
    typeLabel({ type: "object", additionalProperties: { type: "integer" } }),
    "{string: integer}",
  );
  assert.equal(typeLabel({ oneOf: [{ type: "string" }, { type: "integer" }] }), "string | integer");
});

const ROOMS = {
  type: "object",
  properties: {
    join: {
      title: "Joined Rooms",
      type: "object",
      patternProperties: {
        "^!": {
          title: "Joined Room",
          type: "object",
          "x-pattern-format": "mx-room-id",
          properties: {
            summary: { type: "object", properties: { heroes: { type: "array", items: { type: "string" } } } },
            receipts: {
              type: "object",
              additionalProperties: { type: "object", properties: { ts: { type: "integer" } } },
            },
          },
        },
      },
    },
    counts: { type: "object", additionalProperties: { type: "integer" } },
  },
};

test("maps are labelled by their keys and values, even when titled", () => {
  assert.equal(typeLabel(ROOMS.properties.join), "{Room ID: Joined Room}");
  assert.equal(typeLabel(ROOMS.properties.counts), "{string: integer}");
});

test("maps of objects become types of their own, not rows", () => {
  assert.deepEqual(
    rows(ROOMS, "").map((r) => r.path),
    ["join", "counts"],
  );
  assert.deepEqual(
    mapTypes(ROOMS, "").map((t) => [t.title, t.pointer, t.from]),
    [
      ["Joined Room", "/properties/join/patternProperties/^!", "/properties/join"],
      [
        "receipts value",
        "/properties/join/patternProperties/^!/properties/receipts/additionalProperties",
        "/properties/join/patternProperties/^!/properties/receipts",
      ],
    ],
  );
  assert.deepEqual(
    rows(mapTypes(ROOMS, "")[0]!.schema, "").map((r) => r.path),
    ["summary", "summary.heroes", "receipts"],
  );
});

test("escapes pointer tokens", () => {
  assert.equal(escapePointer("application/json"), "application~1json");
  assert.equal(escapePointer("a~b"), "a~0b");
});
