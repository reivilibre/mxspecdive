// The Hugo flavour of matrix-spec's markdown: front matter and shortcodes.
// Boxes become blockquotes; other shortcodes become tokens for components.

export type Shortcode =
  | { kind: "added-in" | "changed-in"; version: string }
  /** The endpoints of `data/api/{api}/{file}.yaml`. */
  | { kind: "http-api"; api: string; file: string }
  | { kind: "event"; event: string }
  | { kind: "event-group"; group: string }
  | { kind: "msgtypes" }
  /** A schema under matrix-spec's `data/`, by path without the extension. */
  | { kind: "definition"; path: string }
  /** Another document included here (a module or a room version fragment). */
  | { kind: "include"; document: string; title: string }
  | { kind: "other"; name: string; args: Record<string, string> };

export function stripFrontMatter(text: string): {
  title: string | undefined;
  weight: number | undefined;
  body: string;
} {
  const match = /^---\n(?:([\s\S]*?)\n)?---\n/.exec(text);
  if (match === null) {
    return { title: undefined, weight: undefined, body: text };
  }
  const title = /^title:\s*"?(.*?)"?\s*$/m.exec(match[1] ?? "")?.[1];
  const weight = /^weight:\s*(-?\d+)\s*$/m.exec(match[1] ?? "")?.[1];
  return { title, weight: weight === undefined ? undefined : Number(weight), body: text.slice(match[0].length) };
}

/** The spec's boxes (`{{% boxes/note %}}`) and their labels. */
export const BOX_LABELS: Record<string, string> = {
  note: "Note",
  warning: "Warning",
  rationale: "Rationale",
};

function boxes(text: string): string {
  return text.replace(
    /\{\{%\s*boxes\/(\w+)\s*%\}\}([\s\S]*?)\{\{%\s*\/boxes\/\1\s*%\}\}\n?/g,
    (_, kind: string, inner: string) => {
      const lines = [`**${BOX_LABELS[kind] ?? kind}**`, "", ...inner.trim().split("\n")];
      return lines.map((l) => (l.trim() === "" ? ">" : `> ${l}`)).join("\n") + "\n";
    },
  );
}

function parseArgs(text: string): Record<string, string> {
  const args: Record<string, string> = {};
  for (const [, name, quoted, bare] of text.matchAll(/(\w+)=(?:"([^"]*)"|([^\s"]+))/g)) {
    args[name!] = (quoted ?? bare)!;
  }
  return args;
}

function shortcode(name: string, args: Record<string, string>): Shortcode {
  switch (name) {
    case "added-in":
    case "changed-in":
      if (args["v"] !== undefined) {
        return { kind: name, version: args["v"] };
      }
      break;
    case "http-api":
      if (args["spec"] !== undefined && args["api"] !== undefined) {
        return { kind: "http-api", api: args["spec"], file: args["api"] };
      }
      break;
    case "event":
      if (args["event"] !== undefined) {
        return { kind: "event", event: args["event"] };
      }
      break;
    case "event-group":
      if (args["group_name"] !== undefined) {
        return { kind: "event-group", group: args["group_name"] };
      }
      break;
    case "msgtypes":
      return { kind: "msgtypes" };
    case "definition":
      if (args["path"] !== undefined) {
        return { kind: "definition", path: args["path"] };
      }
      break;
    case "event-fields":
      if (args["event_type"] !== undefined) {
        return { kind: "definition", path: `event-schemas/schema/core-event-schema/${args["event_type"]}` };
      }
      break;
    case "cs-module":
      if (args["filename"] !== undefined) {
        return {
          kind: "include",
          document: `content/client-server-api/modules/${args["filename"]}.md`,
          title: args["name"] ?? args["filename"],
        };
      }
      break;
    case "rver-fragment":
      if (args["name"] !== undefined) {
        return {
          kind: "include",
          document: `content/rooms/fragments/${args["name"]}.md`,
          title: args["name"],
        };
      }
      break;
  }
  return { kind: "other", name, args };
}

/** Replaces shortcodes with whatever `token` returns for them. */
export function shortcodes(text: string, token: (code: Shortcode) => string): string {
  return boxes(text).replace(
    /\{\{([%<])\s*([\w/-]+)([^%>]*?)\s*[%>]\}\}/g,
    (_, _delimiter: string, name: string, args: string) => token(shortcode(name, parseArgs(args))),
  );
}

/** The documents (modules, room version fragments) that `text` includes. */
export function includes(text: string): string[] {
  const out: string[] = [];
  shortcodes(text, (code) => {
    if (code.kind === "include") {
      out.push(code.document);
    }
    return "";
  });
  return out;
}

/** The one shortcode `text` is, if it is one. */
export function parseShortcode(text: string): Shortcode | undefined {
  let out: Shortcode | undefined;
  shortcodes(text, (code) => {
    out ??= code;
    return "";
  });
  return out;
}
