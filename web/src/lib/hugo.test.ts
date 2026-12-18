import assert from "node:assert/strict";
import { test } from "node:test";

import { includes, shortcodes, stripFrontMatter, type Shortcode } from "./hugo.ts";

function run(text: string): { out: string; codes: Shortcode[] } {
  const codes: Shortcode[] = [];
  const out = shortcodes(text, (s) => {
    codes.push(s);
    return `<${codes.length - 1}>`;
  });
  return { out, codes };
}

test("strips front matter", () => {
  assert.deepEqual(stripFrontMatter('---\ntitle: "Rooms"\ntype: docs\nweight: 60\n---\n\nText.\n'), {
    title: "Rooms",
    weight: 60,
    body: "\nText.\n",
  });
  assert.deepEqual(stripFrontMatter("Text.\n"), { title: undefined, weight: undefined, body: "Text.\n" });
});

test("turns boxes into blockquotes", () => {
  const { out } = run("{{% boxes/note %}}\nFirst.\n\nSecond.\n{{% /boxes/note %}}\n");
  assert.equal(out, "> **Note**\n>\n> First.\n>\n> Second.\n");
});

test("tokenises inline and block shortcodes", () => {
  const { out, codes } = run(
    '{{% added-in v="1.2" %}} The field.\n\n{{% http-api spec="client-server" api="rooms" %}}\n\n' +
      '{{< changed-in v="1.4" >}}\n{{% event event="m.room.member" %}}\n{{% cs-module name="Receipts" filename="receipts" %}}\n',
  );
  assert.equal(out, "<0> The field.\n\n<1>\n\n<2>\n<3>\n<4>\n");
  assert.deepEqual(codes, [
    { kind: "added-in", version: "1.2" },
    { kind: "http-api", api: "client-server", file: "rooms" },
    { kind: "changed-in", version: "1.4" },
    { kind: "event", event: "m.room.member" },
    {
      kind: "include",
      document: "content/client-server-api/modules/receipts.md",
      title: "Receipts",
    },
  ]);
});

test("keeps unknown shortcodes as placeholders", () => {
  const { codes } = run('{{% diagram name="dag" alt="A DAG" %}}');
  assert.deepEqual(codes, [{ kind: "other", name: "diagram", args: { name: "dag", alt: "A DAG" } }]);
});

test("lists the documents a document includes", () => {
  const text = [
    '{{% cs-module name="Instant Messaging" filename="instant_messaging" %}}',
    '{{< rver-fragment name="v1-auth-rules" >}}',
    '{{% added-in v="1.2" %}}',
  ].join("\n");
  assert.deepEqual(includes(text), [
    "content/client-server-api/modules/instant_messaging.md",
    "content/rooms/fragments/v1-auth-rules.md",
  ]);
});

test("strips empty front matter", () => {
  assert.deepEqual(stripFrontMatter("---\n---\nText.\n"), { title: undefined, weight: undefined, body: "Text.\n" });
});

test("reads unquoted shortcode arguments", () => {
  assert.deepEqual(run("{{% added-in v=10 %}} {{% changed-in v=3 %}}").codes, [
    { kind: "added-in", version: "10" },
    { kind: "changed-in", version: "3" },
  ]);
});

test("reads included schemas", () => {
  assert.deepEqual(
    run('{{% definition path="api/server-server/definitions/edu" %}} {{% event-fields event_type="room_event" %}}').codes,
    [
      { kind: "definition", path: "api/server-server/definitions/edu" },
      { kind: "definition", path: "event-schemas/schema/core-event-schema/room_event" },
    ],
  );
});
