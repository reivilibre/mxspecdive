// Fetches the GitHub avatars of MSC authors and reviewers, shrunk to small,
// low-quality AVIFs, into `public/avatars/` for the site. They're cached in
// `.cache/avatars/` (kept between CI runs) and refetched once a month. An
// avatar that can't be fetched is left out, and the site shows none.
//
// Usage: MSD_DATA=<data repo> node scripts/avatars.ts

import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import sharp from "sharp";
import { parse } from "smol-toml";

const CACHE = ".cache/avatars";
const OUT = "public/avatars";
/** Twice the size they're shown at, for high-density screens. */
const SIZE = 40;
const MAX_AGE_MS = 30 * 24 * 60 * 60 * 1000;
const CONCURRENCY = 8;

/** The logins that can have avatars, sorted, once each. */
export function githubLogins(names: string[]): string[] {
  return [...new Set(names.filter((n) => /^[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?$/.test(n)))].sort();
}

function readToml(path: string): Record<string, unknown> | undefined {
  return existsSync(path) ? (parse(readFileSync(path, "utf8")) as Record<string, unknown>) : undefined;
}

/** MSC authors and review thread authors. */
function namesIn(root: string): string[] {
  const names: string[] = [];
  const mscs = join(root, "msc");
  for (const number of existsSync(mscs) ? readdirSync(mscs) : []) {
    const meta = readToml(join(mscs, number, "meta.toml"));
    if (typeof meta?.["author"] === "string") {
      names.push(meta["author"]);
    }
    const threads = readToml(join(mscs, number, "threads.toml"))?.["thread"];
    for (const thread of Array.isArray(threads) ? threads : []) {
      if (typeof thread?.author === "string") {
        names.push(thread.author);
      }
    }
  }
  return names;
}

function fresh(path: string): boolean {
  return existsSync(path) && Date.now() - statSync(path).mtimeMs < MAX_AGE_MS;
}

async function fetchAvatar(login: string): Promise<void> {
  const path = join(CACHE, `${login}.avif`);
  if (fresh(path)) {
    return;
  }
  try {
    const response = await fetch(`https://github.com/${login}.png?size=${SIZE * 2}`, {
      signal: AbortSignal.timeout(15_000),
    });
    if (!response.ok) {
      throw new Error(`HTTP ${response.status}`);
    }
    const image = await sharp(Buffer.from(await response.arrayBuffer()))
      .resize(SIZE, SIZE)
      .avif({ quality: 35, effort: 6 })
      .toBuffer();
    writeFileSync(path, image);
  } catch (error) {
    // An old copy is better than none.
    console.warn(`avatar for ${login}: ${String(error)}${existsSync(path) ? " (keeping the cached one)" : ""}`);
  }
}

if (import.meta.main) {
  const root = process.env["MSD_DATA"];
  if (root === undefined || root === "") {
    throw new Error("set MSD_DATA to a checkout of the data repo");
  }
  const logins = githubLogins(namesIn(root));
  mkdirSync(CACHE, { recursive: true });
  const queue = [...logins];
  await Promise.all(
    Array.from({ length: CONCURRENCY }, async () => {
      for (let login = queue.shift(); login !== undefined; login = queue.shift()) {
        await fetchAvatar(login);
      }
    }),
  );
  rmSync(OUT, { recursive: true, force: true });
  mkdirSync(OUT, { recursive: true });
  let count = 0;
  for (const login of logins) {
    const cached = join(CACHE, `${login}.avif`);
    if (existsSync(cached)) {
      copyFileSync(cached, join(OUT, `${login}.avif`));
      count++;
    }
  }
  console.log(`avatars: ${count} of ${logins.length}`);
}
