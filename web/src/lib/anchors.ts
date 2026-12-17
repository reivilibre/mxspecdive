// Places markers for text anchors (quote selectors) into markdown. The
// updater keeps anchors attached to the current text, fuzzily if need be,
// so here an exact match is enough; context and the position hint pick
// between repeated quotes. Markers go at the end of the block holding the
// quote, so they never split markdown syntax.

export interface Quote {
  prefix: string;
  exact: string;
  suffix: string;
  /** Byte offset in the whole document. */
  start: number;
}

export interface Placement {
  quote: Quote;
  /** Inserted as-is. */
  token: string;
  /** Goes in a paragraph of its own after the block, rather than at its
   * end. */
  block?: boolean;
}

/** Characters in common at the end of `a` and `b`. */
function commonSuffix(a: string, b: string): number {
  let n = 0;
  while (n < a.length && n < b.length && a[a.length - 1 - n] === b[b.length - 1 - n]) {
    n++;
  }
  return n;
}

function commonPrefix(a: string, b: string): number {
  let n = 0;
  while (n < a.length && n < b.length && a[n] === b[n]) {
    n++;
  }
  return n;
}

/**
 * Finds `quote` in `text`, which starts `byteOffset` bytes into the
 * document. Returns string indices into `text`.
 */
export function locate(
  text: string,
  quote: Quote,
  byteOffset = 0,
): { start: number; end: number } | undefined {
  if (quote.exact === "") {
    return undefined;
  }
  const bytes = Buffer.from(text);
  const hintBytes = Math.min(Math.max(quote.start - byteOffset, 0), bytes.length);
  const hint = bytes.subarray(0, hintBytes).toString().length;
  let best: { start: number; score: number } | undefined;
  for (let i = text.indexOf(quote.exact); i !== -1; i = text.indexOf(quote.exact, i + 1)) {
    const end = i + quote.exact.length;
    const context =
      commonSuffix(text.slice(Math.max(0, i - quote.prefix.length), i), quote.prefix) +
      commonPrefix(text.slice(end, end + quote.suffix.length), quote.suffix);
    const score = context - Math.abs(i - hint) / 1e6;
    if (best === undefined || score > best.score) {
      best = { start: i, score };
    }
  }
  return best && { start: best.start, end: best.start + quote.exact.length };
}

interface Block {
  start: number;
  /** Excludes the trailing newline. */
  end: number;
  /** Headings and code: markers go after them, not in them. */
  closed: boolean;
}

/** Markdown blocks, roughly as the updater splits them. */
function blocks(text: string): Block[] {
  const out: Block[] = [];
  let paragraph: Block | undefined;
  let fence: { marker: string; start: number } | undefined;
  let position = 0;
  for (const line of text.split("\n")) {
    const start = position;
    const end = start + line.length;
    position = end + 1;
    const trimmed = line.trimStart();
    if (fence !== undefined) {
      if (trimmed.startsWith(fence.marker)) {
        out.push({ start: fence.start, end, closed: true });
        fence = undefined;
      }
      continue;
    }
    const marker = trimmed.startsWith("```") ? "```" : trimmed.startsWith("~~~") ? "~~~" : undefined;
    if (marker !== undefined || /^#{1,6} /.test(trimmed) || trimmed === "") {
      if (paragraph !== undefined) {
        out.push(paragraph);
        paragraph = undefined;
      }
      if (marker !== undefined) {
        fence = { marker, start };
      } else if (trimmed !== "") {
        out.push({ start, end, closed: true });
      }
    } else if (paragraph === undefined) {
      paragraph = { start, end, closed: false };
    } else {
      paragraph.end = end;
    }
  }
  if (paragraph !== undefined) {
    out.push(paragraph);
  }
  if (fence !== undefined) {
    out.push({ start: fence.start, end: text.length, closed: true });
  }
  return out;
}

/**
 * Inserts each placement's token at the end of the block its quote is in.
 * `byteOffset` is where `text` starts in the anchors' document.
 */
export function placeMarkers(
  text: string,
  placements: Placement[],
  byteOffset = 0,
): { text: string; unplaced: string[] } {
  const all = blocks(text);
  const unplaced: string[] = [];
  const atBlock = new Map<Block, { inline: string[]; after: string[] }>();
  for (const { quote, token, block: own } of placements) {
    const found = locate(text, quote, byteOffset);
    const block = found && all.find((b) => b.start <= found.start && found.start <= b.end);
    if (block === undefined) {
      unplaced.push(token);
      continue;
    }
    const tokens = atBlock.get(block) ?? { inline: [], after: [] };
    (own === true ? tokens.after : tokens.inline).push(token);
    atBlock.set(block, tokens);
  }
  let out = text;
  const ordered = [...atBlock].sort(([a], [b]) => b.end - a.end);
  for (const [block, { inline, after }] of ordered) {
    const markers = inline.join("");
    let insert = markers === "" ? "" : block.closed ? `\n\n${markers}` : ` ${markers}`;
    for (const token of after) {
      insert += `\n\n${token}`;
    }
    out = out.slice(0, block.end) + insert + out.slice(block.end);
  }
  return { text: out, unplaced };
}
