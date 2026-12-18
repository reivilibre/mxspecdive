import assert from "node:assert/strict";
import { test } from "node:test";

import { headingId, headings, headingSource, inlineHtml, plainText, renderMarkdown } from "./markdown.ts";

test("heading IDs follow Hugo's", () => {
  assert.equal(headingId("`m.room.member` & friends"), "mroommember--friends");
  assert.equal(headingId("Room Versions 1.2"), "room-versions-12");
});

test("heading titles and IDs from Markdown source", () => {
  assert.deepEqual(headingSource('Login {id="legacy-login"}'), { title: "Login", id: "legacy-login" });
  assert.deepEqual(headingSource("Homeserver -&gt; AS "), {
    title: "Homeserver -> AS",
    id: "homeserver---as",
  });
  assert.deepEqual(headingSource("Sets {1, 2}"), { title: "Sets {1, 2}", id: "sets-1-2" });
});

test("renders headings with explicit and automatic IDs", async () => {
  const html = await renderMarkdown("## Room names {#names}\n\n### Room `topic`\n");
  assert.match(html, /<h2 id="names">Room names<\/h2>/);
  assert.match(html, /<h3 id="room-topic">Room <code>topic<\/code><\/h3>/);
});

test("renders headings with id attributes and entities", async () => {
  const html = await renderMarkdown(
    '#### Login {id="legacy-login"}\n\n## Hooks {#hooks .wide}\n\n### Homeserver -&gt; AS\n',
  );
  assert.match(html, /<h4 id="legacy-login">Login<\/h4>/);
  assert.match(html, /<h2 id="hooks">Hooks<\/h2>/);
  assert.match(html, /<h3 id="homeserver---as">Homeserver -> AS<\/h3>/);
});

test("marks the spec's boxes so that they can be styled", async () => {
  const html = await renderMarkdown("> **Warning**\n>\n> Careful.\n\n> **Not a box**\n");
  assert.match(html, /<blockquote class="box" data-box="warning">\n<p><strong>Warning<\/strong><\/p>/);
  assert.match(html, /<blockquote>\n<p><strong>Not a box/);
});

test("turns GitHub's alerts into boxes", async () => {
  const html = await renderMarkdown("> [!NOTE]\n> Read this.\n\n> [!Warning] Careful.\n");
  assert.match(html, /<blockquote class="box" data-box="note">\n<p><strong>Note<\/strong><\/p>\n<p>Read this.<\/p>/);
  assert.match(html, /<blockquote class="box" data-box="warning">\n<p><strong>Warning<\/strong><\/p>\n<p>Careful.<\/p>/);
});

test("sanitises HTML and URLs", async () => {
  const html = await renderMarkdown(
    'Hi <script>alert(1)</script><b onclick="x()">bold</b> [x](javascript:alert(1))\n',
  );
  assert.doesNotMatch(html, /script|onclick|javascript/);
  assert.match(html, /<b>bold<\/b>/);
});

test("keeps GFM tables and placeholder tokens", async () => {
  const html = await renderMarkdown("| a |\n|---|\n| b |\n\nText \uE0000\uE001\n");
  assert.match(html, /<table>/);
  assert.match(html, /Text \uE0000\uE001/);
});

test("rewrites links", async () => {
  const html = await renderMarkdown("[a](/rooms/#v9) [b](https://example.org)\n", {
    rewriteHref: (href) => (href.startsWith("/") ? `/spec${href}` : href),
  });
  assert.match(html, /href="\/spec\/rooms\/#v9"/);
  assert.match(html, /href="https:\/\/example.org"/);
});

test("renders code spans in short text, escaping the rest", () => {
  assert.equal(inlineHtml("`m.change_password` capability"), "<code>m.change_password</code> capability");
  assert.equal(inlineHtml("a <b> & `<c>`"), "a &lt;b&gt; &amp; <code>&lt;c&gt;</code>");
  assert.equal(inlineHtml("unpaired ` tick"), "unpaired ` tick");
  assert.equal(plainText("`relType` and `eventType`"), "relType and eventType");
});

test("lists headings outside code blocks", () => {
  const text = "Intro.\n\n## Room `names` {#names}\n\n```\n## Not a heading\n```\n\n### Limits\n\n##### Too deep\n";
  assert.deepEqual(headings(text), [
    { depth: 2, title: "Room `names`", id: "names" },
    { depth: 3, title: "Limits", id: "limits" },
  ]);
});
