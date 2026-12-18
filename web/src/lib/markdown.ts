// Markdown to HTML for spec prose, MSC text and LLM output. Raw HTML is
// allowed but sanitised (MSC text comes from anyone who opens a pull
// request). Headings get the IDs Hugo would give them, so that anchors and
// links into the spec line up.

import type { Element, Root, Text } from "hast";
import rehypeRaw from "rehype-raw";
import rehypeSanitize from "rehype-sanitize";
import rehypeStringify from "rehype-stringify";
import remarkGfm from "remark-gfm";
import remarkParse from "remark-parse";
import remarkRehype from "remark-rehype";
import { unified } from "unified";

import { BOX_LABELS } from "./hugo.ts";
import { stripTokens } from "./tokens.ts";

/** The ID goldmark gives a heading: as the updater's `heading_id`. */
export function headingId(title: string): string {
  let id = "";
  for (const c of stripTokens(title)) {
    if (/[\p{L}\p{N}_-]/u.test(c)) {
      id += c.toLowerCase();
    } else if (/\s/.test(c)) {
      id += "-";
    }
  }
  return id;
}

/**
 * Splits a heading's trailing attribute block (`{#id}`, `{id="id" .class}`)
 * off its text, as the updater's `heading_parts`: the text before the block
 * and the ID it gives, if any; `undefined` if there is no block.
 */
function headingAttributes(text: string): { before: string; id: string | undefined } | undefined {
  const match = /\{([^{}]*)\}\s*$/.exec(text);
  if (match === null) {
    return undefined;
  }
  let id: string | undefined;
  for (const attribute of match[1]!.split(/\s+/).filter((a) => a !== "")) {
    if (attribute.startsWith("#")) {
      id = attribute.slice(1);
    } else if (attribute.startsWith("id=")) {
      id = attribute.slice(3).replace(/^"|"$/g, "");
    } else if (!attribute.startsWith(".") && !attribute.includes("=")) {
      return undefined;
    }
  }
  return { before: text.slice(0, match.index).trimEnd(), id };
}

function escapeHtml(text: string): string {
  return text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

/** Short text (a title, a summary) as HTML, with only its code spans rendered. */
export function inlineHtml(text: string): string {
  return text
    .split(/(`[^`]+`)/)
    .map((part, i) => (i % 2 === 1 ? `<code>${escapeHtml(part.slice(1, -1))}</code>` : escapeHtml(part)))
    .join("");
}

/** Short text without its code spans' backticks, for `<title>` and such. */
export function plainText(text: string): string {
  return text.replace(/`([^`]+)`/g, "$1");
}

const NAMED_ENTITIES: Record<string, string> = {
  amp: "&",
  lt: "<",
  gt: ">",
  quot: '"',
  apos: "'",
  nbsp: "\u00a0",
};

/** Replaces HTML character references, as the updater's `decode_entities`. */
export function decodeEntities(text: string): string {
  return text.replace(/&(#[xX][0-9a-fA-F]+|#[0-9]+|[a-z]+);/g, (whole, name: string) => {
    if (name.startsWith("#")) {
      const code = /^#[xX]/.test(name) ? parseInt(name.slice(2), 16) : parseInt(name.slice(1), 10);
      return code <= 0x10ffff ? String.fromCodePoint(code) : whole;
    }
    return NAMED_ENTITIES[name] ?? whole;
  });
}

/** The title and ID of a heading, from its Markdown source (without `#`s). */
export function headingSource(source: string): { title: string; id: string } {
  const attributes = headingAttributes(source.trim());
  const title = decodeEntities(attributes?.before ?? source.trim());
  return { title, id: attributes?.id ?? headingId(title) };
}

/** The headings (`##` to `####`) in Markdown, for a table of contents. */
export function headings(markdown: string): { depth: number; title: string; id: string }[] {
  const out: { depth: number; title: string; id: string }[] = [];
  let fenced = false;
  for (const line of markdown.split("\n")) {
    const trimmed = line.trimStart();
    if (/^(```|~~~)/.test(trimmed)) {
      fenced = !fenced;
      continue;
    }
    const match = fenced ? null : /^(#{2,4}) +(.*)$/.exec(trimmed);
    if (match !== null) {
      out.push({ depth: match[1]!.length, ...headingSource(match[2]!) });
    }
  }
  return out;
}

function textOf(node: Element): string {
  let out = "";
  for (const child of node.children) {
    if (child.type === "text") {
      out += child.value;
    } else if (child.type === "element") {
      out += textOf(child);
    }
  }
  return out;
}

const BOX_KINDS = new Map(Object.entries(BOX_LABELS).map(([kind, label]) => [label, kind]));

/** GitHub's alerts (`> [!NOTE]`), as the box they look like. */
const ALERTS: Record<string, string> = {
  note: "note",
  tip: "note",
  important: "note",
  warning: "warning",
  caution: "warning",
};

/** Turns a GitHub alert into a box's label, as the spec's boxes have. */
function alertToBox(blockquote: Element): void {
  const first = blockquote.children.find((c) => c.type === "element");
  const text = first?.type === "element" && first.tagName === "p" ? first.children[0] : undefined;
  const match = text?.type === "text" ? /^\[!(\w+)\][ \t]*\n?/.exec(text.value) : null;
  const name = match?.[1]!.toLowerCase();
  if (match === null || name === undefined || !(name in ALERTS) || text?.type !== "text") {
    return;
  }
  text.value = text.value.slice(match[0].length);
  const label: Element = {
    type: "element",
    tagName: "p",
    properties: {},
    children: [
      {
        type: "element",
        tagName: "strong",
        properties: {},
        children: [{ type: "text", value: BOX_LABELS[name] ?? name[0]!.toUpperCase() + name.slice(1) }],
      },
    ],
  };
  const at = blockquote.children.indexOf(first!);
  blockquote.children.splice(at, 0, label, { type: "text", value: "\n" });
  if (text.value === "" && (first as Element).children.length === 1) {
    blockquote.children.splice(at + 2, 1);
  }
}

/** The kind of box a blockquote is, if it starts with a box's label. */
function boxKind(blockquote: Element): string | undefined {
  const first = blockquote.children.find((c) => c.type === "element");
  if (first?.type !== "element" || first.tagName !== "p") {
    return undefined;
  }
  const content = first.children.filter((c) => !(c.type === "text" && c.value.trim() === ""));
  const strong = content[0];
  if (content.length !== 1 || strong?.type !== "element" || strong.tagName !== "strong") {
    return undefined;
  }
  const label = textOf(strong).trim();
  return BOX_KINDS.get(label) ?? ALERTS[label.toLowerCase()];
}

function walk(node: Root | Element, visit: (element: Element) => void): void {
  for (const child of node.children) {
    if (child.type === "element") {
      visit(child);
      walk(child, visit);
    }
  }
}

export interface RenderOptions {
  rewriteHref?: (href: string) => string;
}

/** Sets heading IDs (from attributes, or automatic), marks boxes and rewrites links. */
function rehypeSite(options: RenderOptions) {
  return (tree: Root) => {
    walk(tree, (element) => {
      if (/^h[1-6]$/.test(element.tagName)) {
        const last = element.children.at(-1);
        const attributes = last?.type === "text" ? headingAttributes((last as Text).value) : undefined;
        if (attributes !== undefined && last?.type === "text") {
          last.value = attributes.before;
        }
        element.properties["id"] = attributes?.id ?? headingId(textOf(element).trim());
      }
      if (element.tagName === "blockquote") {
        alertToBox(element);
        const kind = boxKind(element);
        if (kind !== undefined) {
          element.properties["className"] = ["box"];
          element.properties["dataBox"] = kind;
        }
      }
      const href = element.properties["href"];
      if (element.tagName === "a" && typeof href === "string" && options.rewriteHref) {
        element.properties["href"] = options.rewriteHref(href);
      }
    });
  };
}

export async function renderMarkdown(markdown: string, options: RenderOptions = {}): Promise<string> {
  const file = await unified()
    .use(remarkParse)
    .use(remarkGfm)
    .use(remarkRehype, { allowDangerousHtml: true })
    .use(rehypeRaw)
    .use(rehypeSanitize)
    .use(rehypeSite, options)
    .use(rehypeStringify)
    .process(markdown);
  return String(file);
}
