// Placeholders for things rendered by components (markers, pills, links)
// inside markdown. A token is private-use characters around an index, which
// survive markdown rendering and sanitising untouched; the rendered HTML is
// then split at the tokens and the components put in their place.

const OPEN = "\uE000";
const CLOSE = "\uE001";
const PATTERN = /(?:<p>)?\uE000(\d+)\uE001(?:<\/p>)?/g;

export class Tokens<T> {
  readonly items: T[] = [];

  token(item: T): string {
    this.items.push(item);
    return `${OPEN}${this.items.length - 1}${CLOSE}`;
  }

  /**
   * Splits rendered HTML into HTML strings and items. A token alone in a
   * paragraph loses the paragraph, so that block items can stand on their
   * own.
   */
  split(html: string): (string | T)[] {
    const out: (string | T)[] = [];
    let last = 0;
    for (const match of html.matchAll(PATTERN)) {
      const whole = match[0];
      const alone = whole.startsWith("<p>") && whole.endsWith("</p>");
      // Keep a paragraph tag that belongs to surrounding text.
      const lead = whole.startsWith("<p>") && !alone ? "<p>" : "";
      const tail = whole.endsWith("</p>") && !alone ? "</p>" : "";
      out.push(html.slice(last, match.index) + lead);
      out.push(this.items[Number(match[1])]!);
      last = match.index + whole.length - tail.length;
    }
    out.push(html.slice(last));
    return out.filter((s) => s !== "");
  }
}

/** Removes tokens, e.g. from text used for a heading ID. */
export function stripTokens(text: string): string {
  return text.replace(/\uE000\d+\uE001/g, "");
}
