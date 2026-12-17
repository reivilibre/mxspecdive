import assert from "node:assert/strict";
import { test } from "node:test";

import { placeMarkers, locate } from "./anchors.ts";

const TEXT =
  "# Intro\n\nThe server MUST reject names longer than 255 bytes.\n\n" +
  "Clients SHOULD display the name.\n\nThe server MUST reject names longer than 255 bytes.\n";

function quote(text: string, start: number, end: number) {
  return {
    prefix: text.slice(Math.max(0, start - 32), start),
    exact: text.slice(start, end),
    suffix: text.slice(end, end + 32),
    start: Buffer.byteLength(text.slice(0, start)),
  };
}

test("locates the occurrence that fits the context", () => {
  const second = TEXT.lastIndexOf("The server MUST");
  const anchor = quote(TEXT, second, second + 15);
  assert.equal(locate(TEXT, anchor)?.start, second);
  const first = TEXT.indexOf("The server MUST");
  assert.equal(locate(TEXT, quote(TEXT, first, first + 15))?.start, first);
});

test("byte offsets are converted for multi-byte text", () => {
  const text = "Émoji 🎉 «here» and «here».";
  const second = text.lastIndexOf("«here»");
  const anchor = { ...quote(text, second, second + 6), prefix: "", suffix: "" };
  assert.equal(locate(text, anchor)?.start, second);
});

test("locates within a slice, with a byte offset for the slice", () => {
  const offset = TEXT.indexOf("Clients");
  const slice = TEXT.slice(offset);
  const start = TEXT.lastIndexOf("The server");
  const anchor = quote(TEXT, start, start + 10);
  assert.equal(locate(slice, anchor, Buffer.byteLength(TEXT.slice(0, offset)))?.start, start - offset);
});

test("missing quotes are not placed", () => {
  const { text, unplaced } = placeMarkers(TEXT, [
    { quote: { exact: "nowhere", prefix: "", suffix: "", start: 0 }, token: "[x]" },
  ]);
  assert.equal(text, TEXT);
  assert.deepEqual(unplaced, ["[x]"]);
});

test("markers go at the end of the block, in order", () => {
  const start = TEXT.indexOf("Clients");
  const { text } = placeMarkers(TEXT, [
    { quote: quote(TEXT, start, start + 7), token: "[a]" },
    { quote: quote(TEXT, start + 8, start + 14), token: "[b]" },
  ]);
  assert.match(text, /Clients SHOULD display the name\. \[a\]\[b\]\n/);
});

test("markers after headings and code get a paragraph of their own", () => {
  const doc = "## Heading {#h}\n\n```json\n{\n\n  \"a\": 1\n}\n```\n\nAfter.\n";
  const code = doc.indexOf('"a"');
  const { text } = placeMarkers(doc, [
    { quote: quote(doc, 3, 10), token: "[h]" },
    { quote: quote(doc, code, code + 3), token: "[c]" },
  ]);
  assert.equal(text, "## Heading {#h}\n\n[h]\n\n```json\n{\n\n  \"a\": 1\n}\n```\n\n[c]\n\nAfter.\n");
});

test("block placements get paragraphs of their own after the block", () => {
  const start = TEXT.indexOf("Clients");
  const { text } = placeMarkers(TEXT, [
    { quote: quote(TEXT, start, start + 7), token: "[box]", block: true },
    { quote: quote(TEXT, start, start + 7), token: "[a]" },
  ]);
  assert.match(text, /Clients SHOULD display the name\. \[a\]\n\n\[box\]\n/);
});
