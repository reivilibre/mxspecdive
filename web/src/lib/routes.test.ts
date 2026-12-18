import assert from "node:assert/strict";
import { test } from "node:test";

import { abbreviations, canonicalRoute, classify, compareMethods, routeTable } from "./routes.ts";

test("classifies paths like the updater", () => {
  assert.deepEqual(classify("/_matrix/client/v3/rooms/{roomId}/join"), {
    section: "client",
    version: "v3",
    rest: "rooms/{roomId}/join",
  });
  assert.deepEqual(classify("/_matrix/client/versions"), {
    section: "client",
    version: undefined,
    rest: "versions",
  });
  assert.deepEqual(classify("/.well-known/matrix/client"), {
    section: "well-known",
    version: undefined,
    rest: "matrix/client",
  });
  assert.equal(
    canonicalRoute(classify("/_matrix/client/unstable/org.matrix.msc4186/sync")),
    "/api/client/unstable/org.matrix.msc4186/sync",
  );
  assert.equal(
    canonicalRoute(classify("/_matrix/client/versions")),
    "/api/client/unversioned/versions",
  );
});

test("abbreviations cover full, short and wildcard forms", () => {
  const routes = abbreviations(classify("/_matrix/federation/v1/send/{txnId}"));
  assert.deepEqual(
    [...routes].sort(),
    [
      "/api/federation/send",
      "/api/federation/send/-",
      "/api/federation/send/_",
      "/api/federation/send/_txnId_",
      "/api/federation/v1/send/-",
      "/api/federation/v1/send/_",
      "/api/send",
      "/api/send/-",
      "/api/send/_",
      "/api/send/_txnId_",
    ],
  );
});

test("wildcards combine across variable components", () => {
  const routes = abbreviations(classify("/_matrix/client/v3/rooms/{roomId}/state/{eventType}"));
  assert.ok(routes.has("/api/client/v3/rooms/-/state/_eventType_"));
  assert.ok(routes.has("/api/client/v3/rooms/_roomId_/state/_"));
  assert.ok(routes.has("/api/rooms/_/state/-"));
  assert.ok(!routes.has("/api/client/v3/rooms/_roomId_/state/_eventType_"));
});

test("route table merges abbreviations and never shadows a canonical route", () => {
  const table = routeTable([
    { path: "/_matrix/client/v3/send/{txnId}", target: "/api/client/v3/send/_txnId_" },
    { path: "/_matrix/federation/v1/send/{txnId}", target: "/api/federation/v1/send/_txnId_" },
  ]);
  assert.deepEqual([...table.get("/api/send")!].sort(), [
    "/api/client/v3/send/_txnId_",
    "/api/federation/v1/send/_txnId_",
  ]);
  assert.equal(table.get("/api/client/v3/send/_txnId_"), undefined);
});

test("aliases resolve to their target through every form", () => {
  const table = routeTable([
    {
      path: "/_matrix/client/unstable/org.matrix.msc4186/sync",
      target: "/api/client/v5/sync",
      alias: true,
    },
  ]);
  assert.deepEqual([...table.get("/api/client/unstable/org.matrix.msc4186/sync")!], [
    "/api/client/v5/sync",
  ]);
  assert.deepEqual([...table.get("/api/sync")!], ["/api/client/v5/sync"]);
});

test("orders methods as API docs usually do, not alphabetically", () => {
  assert.deepEqual(["DELETE", "PUT", "GET", "OPTIONS", "PATCH", "POST"].sort(compareMethods), [
    "GET",
    "POST",
    "PUT",
    "PATCH",
    "DELETE",
    "OPTIONS",
  ]);
});
