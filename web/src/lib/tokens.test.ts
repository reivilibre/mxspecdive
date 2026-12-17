import assert from "node:assert/strict";
import { test } from "node:test";

import { Tokens } from "./tokens.ts";

test("splits HTML at tokens", () => {
  const tokens = new Tokens<string>();
  const a = tokens.token("A");
  const b = tokens.token("B");
  assert.deepEqual(tokens.split(`<p>One ${a} two</p>\n<p>${b}</p>`), [
    "<p>One ",
    "A",
    " two</p>\n",
    "B",
  ]);
});

test("keeps paragraph tags around tokens at a paragraph's edge", () => {
  const tokens = new Tokens<string>();
  const a = tokens.token("A");
  const b = tokens.token("B");
  assert.deepEqual(tokens.split(`<p>${a} starts</p><p>ends ${b}</p>`), [
    "<p>",
    "A",
    " starts</p><p>ends ",
    "B",
    "</p>",
  ]);
});
