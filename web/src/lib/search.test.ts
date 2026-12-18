import assert from "node:assert/strict";
import { test } from "node:test";

import { endpointRoute, mscNumber, startsOnMscs } from "./search.ts";

test("reads a lone path as an endpoint route", () => {
  assert.equal(endpointRoute("/sync"), "/api/sync");
  assert.equal(endpointRoute("  /sync/ "), "/api/sync");
  assert.equal(endpointRoute("/rooms/{roomId}/join"), "/api/rooms/_roomId_/join");
  assert.equal(endpointRoute("/api/sync"), "/api/sync");
});

test("reads a full path as its canonical route", () => {
  assert.equal(endpointRoute("/_matrix/client/v3/sync"), "/api/client/v3/sync");
  assert.equal(endpointRoute("/_matrix/client/v3/sync?since=s72594_4483_1934"), "/api/client/v3/sync");
  assert.equal(endpointRoute("/_matrix/client/versions"), "/api/client/unversioned/versions");
  assert.equal(endpointRoute("/.well-known/matrix/client"), "/api/well-known/unversioned/matrix/client");
});

test("doesn't read other queries as endpoints", () => {
  assert.equal(endpointRoute("sync"), undefined);
  assert.equal(endpointRoute("/sync filter"), undefined);
  assert.equal(endpointRoute("/"), undefined);
  assert.equal(endpointRoute("/rooms/!abc:example.org/join"), undefined);
});

test("finds an MSC number at the start", () => {
  assert.equal(mscNumber("MSC4186"), 4186);
  assert.equal(mscNumber("msc 4186"), 4186);
  assert.equal(mscNumber("MSC4186: Simplified Sliding Sync"), 4186);
  assert.equal(mscNumber("MSC sliding sync"), undefined);
  assert.equal(mscNumber("sync MSC4186"), undefined);
});

test("starts on the MSC tab for queries about MSCs", () => {
  assert.equal(startsOnMscs("MSC4186"), true);
  assert.equal(startsOnMscs(" msc sliding sync"), true);
  assert.equal(startsOnMscs("sliding sync"), false);
  assert.equal(startsOnMscs("mscs"), true);
});
