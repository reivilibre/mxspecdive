// Draws the favicon from the pixel art below: square brackets (as in
// Matrix's logo), the right one a snorkel, in the sea.
//
// Usage: node scripts/favicon.ts <out dir>
// Writes favicon.png (64×64) and favicon.ico (16, 32 and 64 px, scaled down
// by averaging).

import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { crc32, deflateSync } from "node:zlib";

type Rgba = [number, number, number, number];

const PALETTE: Record<string, Rgba> = {
  ".": [0, 0, 0, 0],
  s: [0xa8, 0xe2, 0xff, 255], // sky
  W: [0x7f, 0xd0, 0xf2, 255], // surface
  w: [0x17, 0x7c, 0xb3, 255], // water
  d: [0x0f, 0x5a, 0x8c, 255], // deep water
  o: [0x0b, 0x2a, 0x40, 255], // outline
  b: [0xf7, 0xfb, 0xff, 255], // bracket
  c: [0xc4, 0xd9, 0xe8, 255], // bracket shading
  r: [0xff, 0x8c, 0x1a, 255], // snorkel tip
  R: [0xd9, 0x5f, 0x08, 255], // snorkel tip shading
  m: [0x3a, 0x48, 0x55, 255], // mouthpiece
  M: [0x5d, 0x6c, 0x7a, 255], // mouthpiece highlight
  u: [0xd2, 0xf1, 0xff, 255], // bubble
};

// prettier-ignore
const ART = [
  ".......ssssssssssssssssssssssssssssssssssssssssssssssssss.......",
  ".....ssssssssssssssssssssssssssssssssssssssssssssssssssssss.....",
  "....ssssssssssssssssssssssssssssssssssssssssssssssssssssssss....",
  "...ssssssssssssssssssssssssssssssssssssssssssooooooosssssssss...",
  "..sssssssssssssssssssssssssssssssssssssssssssorrrrrossssssssss..",
  ".ssssssssssssssssssssssssssssssssssssssssssssorrrrrosssssssssss.",
  ".ssssssssssssssssssssssssssssssssssssssssssssorrrrrosssssssssss.",
  "sssssssssssssssssssssssssssssssssssssssssssssorrrrrossssssssssss",
  "sssssssssssssssssssssssssssssssssssssssssssssorrrrrossssssssssss",
  "sssssssssssssssssssssssssssssssssssssssssssssoRRRRRossssssssssss",
  "sssssssssssssssssssssssssssssssssssssssssssssoRRRRRossssssssssss",
  "sssssssssssssssssssssssssssssssssssssssssssssobbbbcossssssssssss",
  "sssssssssssoooooooooooooosssssssssoooooooooooobbbbcossssssssssss",
  "sssssssssssobbbbbbbbbbbbosssssssssobbbbbbbbbbbbbbbcossssssssssss",
  "sssssssssssobbbbbbbbbbbbosssssssssobbbbbbbbbbbbbbbcossssssssssss",
  "sssssssssssobbbbbbbbbbbbosssssssssobbbbbbbbbbbbbbbcossssssssssss",
  "sssssssssssobbbbbbbbbbbbosssssssssobbbbbbbbbbbbbbbcossssssssssss",
  "sssssssssssobbbbbbbbbbbbosssssssssocccccccccccbbbbcossssssssssss",
  "sssssssssssobbbbcoooooooosssssssssoooooooooooobbbbcossssssssssss",
  "sssssssssWWobbbbcowWWWWWWsssssssssssWWWWWWwwwobbbbcossssssssssWW",
  "WWWsssWWWWWobbbbcowwwwwWWWWWWsssWWWWWWwwwwwwwobbbbcoWWWsssWWWWWW",
  "WWWWWWWWWwwobbbbcowwwwwwwWWWWWWWWWWWwwwwwwwwwobbbbcoWWWWWWWWWWww",
  "wwwWWWwwwwwobbbbcowwwwwwwwwwwWWWwwwwwwwwwwwwwobbbbcowwwWWWwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwwwwwwwwwwwwwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwbuwwwwwwwwwwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwuuwwwwwwwwwwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwwwwwwwwwwwwwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwwwwwwwwwwwwwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwwwwwwwwwwwwwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwwwwwuuuwwwwwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwwwwubwwuwwwwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwwwwuwwwuwwwwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwwwwuwwwuwwwwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwwwwwuuuwwwwwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwwwwwwwwwwwwwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwwwwwwwwwwwwwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwwwwwwwwwwwwwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwwwuuuwwwwwwwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwwuwwwuwwwwwwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwuwbwwwuwwwwwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwuwwwwwuwwwwwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwuwwwwwuwwwwwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwwuwwwuwwwwwwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwwwuuuooooowwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwwwwwoMmmmowwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwwwwwoMmmmowwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcowwwwwwwwwwwwoMmmmowwwwwwwwwobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbcoooooooowwwwwoMmmmooooooooooobbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbbbbbbbbbowwwwwoMmmmobbbbbbbbbbbbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbbbbbbbbbowwwwwoMmmmobbbbbbbbbbbbbbcowwwwwwwwwwww",
  "wwwwwwwwwwwobbbbbbbbbbbbowwwwwoMmmmobbbbbbbbbbbbbbcowwwwwwwwwwww",
  "dddddddddddobbbbbbbbbbbbodddddoMmmmobbbbbbbbbbbbbbcodddddddddddd",
  "dddddddddddobbbbbcccccccodddddoMmmmocccccccccccccccodddddddddddd",
  "dddddddddddoooooooooooooodddddoMmmmooooooooooooooooodddddddddddd",
  "ddddddddddddddddddddddddddddddoMmmmodddddddddddddddddddddddddddd",
  "ddddddddddddddddddddddddddddddoMmmmodddddddddddddddddddddddddddd",
  "ddddddddddddddddddddddddddddddoooooodddddddddddddddddddddddddddd",
  ".dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd.",
  ".dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd.",
  "..dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd..",
  "...dddddddddddddddddddddddddddddddddddddddddddddddddddddddddd...",
  "....dddddddddddddddddddddddddddddddddddddddddddddddddddddddd....",
  ".....dddddddddddddddddddddddddddddddddddddddddddddddddddddd.....",
  ".......dddddddddddddddddddddddddddddddddddddddddddddddddd.......",
];

const SIZE = ART.length;

/** The art at `size` pixels square (a divisor of 64), averaging each block
 * of pixels. */
function pixels(size: number): Rgba[] {
  const block = SIZE / size;
  if (!Number.isInteger(block)) {
    throw new Error(`${size} px doesn't divide ${SIZE} px`);
  }
  const out: Rgba[] = [];
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const sum = [0, 0, 0, 0];
      for (let dy = 0; dy < block; dy++) {
        for (let dx = 0; dx < block; dx++) {
          const colour = PALETTE[ART[y * block + dy]![x * block + dx]!]!;
          for (let i = 0; i < 3; i++) {
            sum[i]! += colour[i]! * colour[3];
          }
          sum[3]! += colour[3];
        }
      }
      const alpha = sum[3]!;
      out.push(
        alpha === 0
          ? [0, 0, 0, 0]
          : [sum[0]! / alpha, sum[1]! / alpha, sum[2]! / alpha, alpha / (block * block)].map(Math.round) as Rgba,
      );
    }
  }
  return out;
}

function chunk(type: string, data: Buffer): Buffer {
  const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
  const length = Buffer.alloc(4);
  length.writeUInt32BE(data.length);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body));
  return Buffer.concat([length, body, crc]);
}

function png(size: number): Buffer {
  const rows = Buffer.alloc((size * 4 + 1) * size);
  pixels(size).forEach((colour, i) => {
    const y = Math.floor(i / size);
    rows.set(colour, y * (size * 4 + 1) + 1 + (i % size) * 4);
  });
  const header = Buffer.alloc(13);
  header.writeUInt32BE(size, 0);
  header.writeUInt32BE(size, 4);
  header[8] = 8; // bits per channel
  header[9] = 6; // RGBA
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk("IHDR", header),
    chunk("IDAT", deflateSync(rows, { level: 9 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

/** An ICO file holding PNG images. */
function ico(sizes: number[]): Buffer {
  const images = sizes.map(png);
  const header = Buffer.alloc(6 + 16 * sizes.length);
  header.writeUInt16LE(1, 2); // icon
  header.writeUInt16LE(sizes.length, 4);
  let offset = header.length;
  sizes.forEach((size, i) => {
    const entry = 6 + 16 * i;
    header[entry] = size;
    header[entry + 1] = size;
    header.writeUInt16LE(1, entry + 4); // planes
    header.writeUInt16LE(32, entry + 6); // bits per pixel
    header.writeUInt32LE(images[i]!.length, entry + 8);
    header.writeUInt32LE(offset, entry + 12);
    offset += images[i]!.length;
  });
  return Buffer.concat([header, ...images]);
}

const [out] = process.argv.slice(2);
if (out === undefined) {
  console.error("usage: node scripts/favicon.ts <out dir>");
  process.exit(1);
}
writeFileSync(join(out, "favicon.png"), png(SIZE));
writeFileSync(join(out, "favicon.ico"), ico([16, 32, 64]));
