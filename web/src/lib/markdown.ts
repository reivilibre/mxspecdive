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

/** Sets heading IDs (`{#id}` or automatic) and rewrites links. */
function rehypeSite(options: RenderOptions) {
  return (tree: Root) => {
    walk(tree, (element) => {
      if (/^h[1-6]$/.test(element.tagName)) {
        const last = element.children.at(-1);
        const explicit =
          last?.type === "text" ? /\s*\{#([^}]+)\}\s*$/.exec((last as Text).value) : null;
        if (explicit !== null && last?.type === "text") {
          last.value = last.value.slice(0, explicit.index);
          element.properties["id"] = explicit[1]!.trim();
        } else {
          element.properties["id"] = headingId(textOf(element).trim());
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
