// Reading search queries for what they might be besides words to look up:
// an endpoint path or an MSC.

import { canonicalRoute, classify, routeComponents } from "./routes.ts";

/**
 * The endpoint route a query names, if it's a lone path: `/sync`, or a full
 * one like `/_matrix/client/v3/sync`. Nothing checks the route exists.
 */
export function endpointRoute(query: string): string | undefined {
  const path = query.trim().replace(/\?.*$/, "").replace(/\/+$/, "");
  if (!/^\/[\w.~{}/-]+$/.test(path)) {
    return undefined;
  }
  if (path.startsWith("/api/")) {
    return path;
  }
  if (path.startsWith("/_matrix/") || path.startsWith("/.well-known/")) {
    return canonicalRoute(classify(path));
  }
  return ["/api", ...routeComponents(path)].join("/");
}

/** The MSC a query starts with: `MSC4186`, `msc 4186: …`. */
export function mscNumber(query: string): number | undefined {
  const match = /^\s*msc\s*-?(\d+)\b/i.exec(query);
  return match ? Number(match[1]) : undefined;
}

/** Whether a query is about MSCs, so their tab should come first. */
export function startsOnMscs(query: string): boolean {
  return /^\s*msc/i.test(query);
}
