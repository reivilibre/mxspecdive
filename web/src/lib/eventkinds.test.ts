import assert from "node:assert/strict";
import { test } from "node:test";

import { eventKind } from "./eventkinds.ts";

const EVENT = { title: "Event", properties: {} };
const ROOM_EVENT = { title: "RoomEvent", allOf: [EVENT] };
const STATE_EVENT = { title: "StateEvent", allOf: [ROOM_EVENT] };

test("room events are state or message events by their base schema", () => {
  assert.equal(eventKind("m.room.name", { allOf: [STATE_EVENT] }), "state");
  assert.equal(eventKind("m.room.message", { allOf: [ROOM_EVENT] }), "message");
});

test("the base schema wins over the event type", () => {
  assert.equal(eventKind("m.typing", { allOf: [STATE_EVENT] }), "state");
});

test("other events are classified by their event type", () => {
  assert.equal(eventKind("m.typing", { allOf: [EVENT] }), "ephemeral");
  assert.equal(eventKind("m.room_key", { allOf: [EVENT] }), "to-device");
  assert.equal(eventKind("m.key.verification.start", { allOf: [EVENT] }), "to-device");
  assert.equal(eventKind("m.direct", { allOf: [EVENT] }), "account-data");
});

test("unknown events that aren't room events are other", () => {
  assert.equal(eventKind("org.example.thing", { allOf: [EVENT] }), "other");
  assert.equal(eventKind("org.example.thing", {}), "other");
});

test("schemas that aren't events are other, whatever their type", () => {
  assert.equal(eventKind("m.key.verification.m.relates_to", { properties: {} }), "other");
});
