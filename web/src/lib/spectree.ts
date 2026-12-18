// The spec's documents as a tree, for navigation: a document nests under
// the nearest document in a directory above it (`client-server-api/modules/
// receipts` under `client-server-api`), grouped by any directory in between
// (`modules`).

export interface SpecDocument {
  /** As `documentKey`: `client-server-api/modules/receipts`. */
  key: string;
  title: string;
  /** Hugo's front matter `weight`: lighter documents come first. */
  weight: number | undefined;
}

export interface DocumentNode extends SpecDocument {
  /** The directory between this document and its parent, if any. */
  group: string | undefined;
  children: DocumentNode[];
}

const titles = new Intl.Collator("en", { numeric: true });

function compare(a: DocumentNode, b: DocumentNode): number {
  return (
    Number(a.key !== "index") - Number(b.key !== "index") ||
    Number(a.group !== undefined) - Number(b.group !== undefined) ||
    titles.compare(a.group ?? "", b.group ?? "") ||
    (a.weight ?? Infinity) - (b.weight ?? Infinity) ||
    titles.compare(a.title, b.title)
  );
}

export function documentTree(documents: SpecDocument[]): DocumentNode[] {
  const nodes = new Map(documents.map((d) => [d.key, { ...d, group: undefined, children: [] } as DocumentNode]));
  const roots: DocumentNode[] = [];
  for (const node of nodes.values()) {
    const parts = node.key.split("/");
    let depth = parts.length - 1;
    while (depth > 0 && !nodes.has(parts.slice(0, depth).join("/"))) {
      depth--;
    }
    const parent = depth > 0 ? nodes.get(parts.slice(0, depth).join("/")) : undefined;
    if (parent === undefined) {
      roots.push(node);
    } else {
      const between = parts.slice(depth, -1);
      node.group = between.length > 0 ? between.join("/") : undefined;
      parent.children.push(node);
    }
  }
  const sort = (list: DocumentNode[]) => {
    list.sort(compare);
    list.forEach((n) => sort(n.children));
  };
  sort(roots);
  return roots;
}
