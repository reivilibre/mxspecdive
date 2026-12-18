// Kinds of event. Room events (state and message events, sent between
// servers as PDUs) are told apart by the base schema they inline. Every other
// event only inlines the plain `Event` schema, so those are classified by
// event type. Schemas that inline none of these aren't events at all.

import type { JsonSchema } from "../data/openapi.ts";

export type EventKind = "state" | "message" | "ephemeral" | "to-device" | "account-data" | "other";

/** Sent between servers as EDUs. */
const EPHEMERAL = new Set(["m.presence", "m.receipt", "m.typing"]);

/** Some of these can also be sent in rooms, but are mostly sent to devices. */
const TO_DEVICE = new Set([
  "m.dummy",
  "m.forwarded_room_key",
  "m.room.encrypted",
  "m.room_key",
  "m.room_key.withheld",
  "m.room_key_bundle",
  "m.room_key_request",
  "m.secret.request",
  "m.secret.send",
]);

const ACCOUNT_DATA = new Set([
  "m.accepted_terms",
  "m.direct",
  "m.fully_read",
  "m.identity_server",
  "m.ignored_user_list",
  "m.image_pack.rooms",
  "m.invite_permission_config",
  "m.key_backup",
  "m.marked_unread",
  "m.push_rules",
  "m.recent_emoji",
  "m.tag",
]);

/** Whether `schema` is, or inlines, a schema titled `title`. */
function inlines(schema: JsonSchema, title: string): boolean {
  return schema.title === title || (schema.allOf ?? []).some((s) => inlines(s, title));
}

export function eventKind(eventType: string, schema: JsonSchema): EventKind {
  if (inlines(schema, "StateEvent")) {
    return "state";
  }
  if (inlines(schema, "RoomEvent")) {
    return "message";
  }
  if (!inlines(schema, "Event")) {
    return "other";
  }
  if (EPHEMERAL.has(eventType)) {
    return "ephemeral";
  }
  if (TO_DEVICE.has(eventType) || eventType.startsWith("m.key.verification.")) {
    return "to-device";
  }
  if (ACCOUNT_DATA.has(eventType)) {
    return "account-data";
  }
  return "other";
}

/** Every kind, in the order to list them. */
export const EVENT_KINDS: { kind: EventKind; title: string; summary: string }[] = [
  {
    kind: "state",
    title: "State events",
    summary: "Room events with a state key, making up the room's state. Sent between servers as PDUs.",
  },
  {
    kind: "message",
    title: "Message events",
    summary: "Room events without a state key. Sent between servers as PDUs.",
  },
  {
    kind: "ephemeral",
    title: "Ephemeral events",
    summary: "Not kept in the room's history. Sent between servers as EDUs.",
  },
  {
    kind: "to-device",
    title: "To-device events",
    summary: "Sent to specific devices rather than rooms. Sent between servers inside `m.direct_to_device` EDUs.",
  },
  {
    kind: "account-data",
    title: "Account data",
    summary: "Stored by a user's homeserver for their clients. Never sent between servers.",
  },
  {
    kind: "other",
    title: "Other events",
    summary: "Not sorted into a kind. Some of these are parts of events rather than events.",
  },
];
