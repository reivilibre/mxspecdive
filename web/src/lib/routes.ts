// Endpoint routes. Each endpoint has one canonical page,
// `/api/<section>/<version>/<full endpoint>`; every abbreviation of it is a
// disambiguation page listing all canonical pages it could mean. They never
// redirect, so that nobody comes to rely on an abbreviation meaning one
// thing.
//
// Abbreviations drop the version (`/api/<section>/<full endpoint>`), the
// section too (`/api/<full endpoint>`), or shorten the endpoint to its last
// non-variable component (`/api/<section>/<short>`, `/api/<short>`). Any
// variable component may be written `-` or `_` instead of `_name_`.

/** Mirrors the updater's `routes::UNVERSIONED`. */
export const UNVERSIONED = "unversioned";

export interface EndpointPath {
  section: string;
  version: string | undefined;
  /** The path after the version, without a leading slash. */
  rest: string;
}

function isVersion(component: string): boolean {
  return component === "unstable" || /^v\d+$/.test(component);
}

function isVariable(component: string): boolean {
  return component.startsWith("{") && component.endsWith("}");
}

/** Splits a full path as the updater's `routes::classify` does. */
export function classify(fullPath: string): EndpointPath {
  const trimmed = fullPath.replace(/^\/+/, "");
  let section: string;
  let remainder: string;
  if (trimmed.startsWith("_matrix/")) {
    const rest = trimmed.slice("_matrix/".length);
    const slash = rest.indexOf("/");
    [section, remainder] = slash === -1 ? [rest, ""] : [rest.slice(0, slash), rest.slice(slash + 1)];
  } else if (trimmed.startsWith(".well-known/")) {
    [section, remainder] = ["well-known", trimmed.slice(".well-known/".length)];
  } else {
    [section, remainder] = ["other", trimmed];
  }
  const slash = remainder.indexOf("/");
  const first = slash === -1 ? remainder : remainder.slice(0, slash);
  if (isVersion(first)) {
    return { section, version: first, rest: slash === -1 ? "" : remainder.slice(slash + 1) };
  }
  return { section, version: undefined, rest: remainder };
}

/** `rooms/{roomId}/join` as route components: `rooms/_roomId_/join`. */
export function routeComponents(rest: string): string[] {
  return rest
    .split("/")
    .filter((c) => c !== "")
    .map((c) => (isVariable(c) ? `_${c.slice(1, -1)}_` : c));
}

export function canonicalRoute(path: EndpointPath): string {
  return ["/api", path.section, path.version ?? UNVERSIONED, ...routeComponents(path.rest)].join(
    "/",
  );
}

/** The last non-variable component: `join`. */
export function shortName(path: EndpointPath): string | undefined {
  return path.rest
    .split("/")
    .reverse()
    .find((c) => c !== "" && !isVariable(c));
}

/** Every spelling of `rest`, with each variable as itself, `-` or `_`. */
function spellings(rest: string): { components: string[]; wild: boolean }[] {
  let out = [{ components: [] as string[], wild: false }];
  for (const component of rest.split("/").filter((c) => c !== "")) {
    const options = isVariable(component)
      ? [`_${component.slice(1, -1)}_`, "-", "_"]
      : [component];
    out = out.flatMap((s) =>
      options.map((o, i) => ({ components: [...s.components, o], wild: s.wild || i > 0 })),
    );
  }
  return out;
}

/** Every abbreviation route of an endpoint path. */
export function abbreviations(path: EndpointPath): Set<string> {
  const routes = new Set<string>();
  const version = path.version ?? UNVERSIONED;
  for (const { components, wild } of spellings(path.rest)) {
    if (components.length === 0) {
      continue;
    }
    if (wild) {
      routes.add(["/api", path.section, version, ...components].join("/"));
    }
    routes.add(["/api", path.section, ...components].join("/"));
    routes.add(["/api", ...components].join("/"));
  }
  const short = shortName(path);
  if (short !== undefined) {
    routes.add(`/api/${path.section}/${short}`);
    routes.add(`/api/${short}`);
  }
  return routes;
}

export interface Routable {
  /** A full path template: `/_matrix/client/v3/sync`. */
  path: string;
  /** The canonical route it leads to. */
  target: string;
  /** An alias (such as an MSC's unstable path): its own canonical form is
   * a disambiguation page too. */
  alias?: boolean;
}

/**
 * Disambiguation pages: abbreviation route to the canonical routes it could
 * mean. Throws if an abbreviation would shadow a canonical route.
 */
export function routeTable(paths: Routable[]): Map<string, Set<string>> {
  const canonical = new Set(paths.filter((p) => p.alias !== true).map((p) => p.target));
  const table = new Map<string, Set<string>>();
  for (const { path, target, alias } of paths) {
    const classified = classify(path);
    const routes = abbreviations(classified);
    if (alias === true) {
      routes.add(canonicalRoute(classified));
    }
    for (const route of routes) {
      if (canonical.has(route)) {
        throw new Error(`abbreviation ${route} of ${path} shadows a canonical route`);
      }
      let targets = table.get(route);
      if (targets === undefined) {
        targets = new Set();
        table.set(route, targets);
      }
      targets.add(target);
    }
  }
  return table;
}

const METHOD_ORDER = ["GET", "POST", "PUT", "PATCH", "DELETE"];

/** Orders HTTP methods as API documentation usually does: reads first. */
export function compareMethods(a: string, b: string): number {
  const rank = (m: string) => {
    const i = METHOD_ORDER.indexOf(m.toUpperCase());
    return i === -1 ? METHOD_ORDER.length : i;
  };
  return rank(a) - rank(b) || a.localeCompare(b);
}
