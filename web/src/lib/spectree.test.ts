import assert from "node:assert/strict";
import { test } from "node:test";

import { documentTree, type DocumentNode } from "./spectree.ts";

function shape(nodes: DocumentNode[]): unknown[] {
  return nodes.map((n) => [n.key, n.group, ...(n.children.length > 0 ? [shape(n.children)] : [])]);
}

test("nests documents under the nearest document above them", () => {
  const tree = documentTree([
    { key: "appendices", title: "Appendices", weight: 70 },
    { key: "client-server-api/modules/receipts", title: "Receipts", weight: undefined },
    { key: "rooms/v10", title: "Room Version 10", weight: undefined },
    { key: "client-server-api", title: "Client-Server API", weight: 10 },
    { key: "rooms/fragments/v1-auth-rules", title: "Authorization rules", weight: undefined },
    { key: "rooms", title: "Room Versions", weight: 60 },
    { key: "index", title: "Matrix Specification", weight: 10 },
    { key: "rooms/v2", title: "Room Version 2", weight: undefined },
    { key: "client-server-api/modules/account_data", title: "Client Config", weight: undefined },
  ]);
  assert.deepEqual(shape(tree), [
    ["index", undefined],
    [
      "client-server-api",
      undefined,
      [
        ["client-server-api/modules/account_data", "modules"],
        ["client-server-api/modules/receipts", "modules"],
      ],
    ],
    [
      "rooms",
      undefined,
      [
        ["rooms/v2", undefined],
        ["rooms/v10", undefined],
        ["rooms/fragments/v1-auth-rules", "fragments"],
      ],
    ],
    ["appendices", undefined],
  ]);
});

test("documents without a parent document are roots", () => {
  const tree = documentTree([
    { key: "olm-megolm/olm", title: "Olm", weight: 10 },
    { key: "olm-megolm/megolm", title: "Megolm", weight: 20 },
  ]);
  assert.deepEqual(shape(tree), [
    ["olm-megolm/olm", undefined],
    ["olm-megolm/megolm", undefined],
  ]);
});
