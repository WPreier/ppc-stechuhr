// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/**
 * QR code according to ISO/IEC 18004: byte mode, error correction M, versions 1 to 20 (666 bytes).
 * Own implementation, so that the TOTP secret never leaves the browser and no library is needed.
 */

// Index = version; check codewords per block and number of blocks for error correction M.
const ECC = [0, 10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26];
const BLOCKS = [0, 1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16];
const MAX_VERSION = 20;
const LEVEL_M = 0;

// Arithmetic in GF(256) with the polynomial x^8 + x^4 + x^3 + x^2 + 1.
const EXP = new Uint8Array(512);
const LOG = new Uint8Array(256);
for (let i = 0, x = 1; i < 255; i++) {
  EXP[i] = EXP[i + 255] = x;
  LOG[x] = i;
  x = (x << 1) ^ (x & 0x80 ? 0x11d : 0);
}
const mul = (a, b) => (a && b ? EXP[LOG[a] + LOG[b]] : 0);

function generator(degree) {
  let poly = [1];
  for (let i = 0; i < degree; i++) {
    const next = new Array(poly.length + 1).fill(0);
    poly.forEach((c, j) => {
      next[j] ^= c;
      next[j + 1] ^= mul(c, EXP[i]);
    });
    poly = next;
  }
  return poly;
}

function remainder(data, gen) {
  const rest = [...data, ...new Array(gen.length - 1).fill(0)];
  for (let i = 0; i < data.length; i++) {
    const factor = rest[i];
    if (factor) gen.forEach((c, j) => (rest[i + j] ^= mul(c, factor)));
  }
  return rest.slice(data.length);
}

/** Centres of the alignment patterns. */
function alignment(version) {
  if (version === 1) return [];
  const count = Math.floor(version / 7) + 2;
  const last = version * 4 + 10;
  const step = Math.ceil((last - 6) / (count - 1) / 2) * 2;
  return [6, ...Array.from({ length: count - 1 }, (_, i) => last - step * (count - 2 - i))];
}

/** Modules that are free for data and error correction. */
function rawModules(version) {
  const align = version === 1 ? 0 : Math.floor(version / 7) + 2;
  let n = (16 * version + 128) * version + 64;
  if (align) n -= (25 * align - 10) * align - 55;
  if (version >= 7) n -= 36;
  return n;
}

function codewords(bytes) {
  for (let version = 1; version <= MAX_VERSION; version++) {
    const total = rawModules(version) >> 3;
    const capacity = total - ECC[version] * BLOCKS[version];
    const lengthBits = version < 10 ? 8 : 16;
    if (4 + lengthBits + bytes.length * 8 > capacity * 8) continue;

    const bits = [];
    const push = (value, n) => {
      for (let i = n - 1; i >= 0; i--) bits.push((value >> i) & 1);
    };
    push(4, 4);
    push(bytes.length, lengthBits);
    for (const b of bytes) push(b, 8);
    push(0, Math.min(4, capacity * 8 - bits.length));
    while (bits.length % 8) bits.push(0);
    const data = [];
    for (let i = 0; i < bits.length; i += 8) data.push(parseInt(bits.slice(i, i + 8).join(""), 2));
    for (let pad = 0xec; data.length < capacity; pad ^= 0xec ^ 0x11) data.push(pad);

    // Short blocks first, then those one codeword longer; then interleave column by column.
    const blocks = BLOCKS[version];
    const gen = generator(ECC[version]);
    const short = Math.floor(capacity / blocks);
    const long = capacity % blocks;
    const parts = [];
    for (let i = 0, at = 0; i < blocks; i++) {
      const size = short + (i >= blocks - long ? 1 : 0);
      parts.push(data.slice(at, at + size));
      at += size;
    }
    const ecc = parts.map((p) => remainder(p, gen));
    const out = [];
    for (let i = 0; i <= short; i++) for (const p of parts) if (i < p.length) out.push(p[i]);
    for (let i = 0; i < ECC[version]; i++) for (const e of ecc) out.push(e[i]);
    return { version, out };
  }
  throw new RangeError("Text too long for the QR code");
}

const MASKS = [
  (x, y) => (x + y) % 2 === 0,
  (x, y) => y % 2 === 0,
  (x) => x % 3 === 0,
  (x, y) => (x + y) % 3 === 0,
  (x, y) => (Math.floor(x / 3) + Math.floor(y / 2)) % 2 === 0,
  (x, y) => ((x * y) % 2) + ((x * y) % 3) === 0,
  (x, y) => (((x * y) % 2) + ((x * y) % 3)) % 2 === 0,
  (x, y) => (((x + y) % 2) + ((x * y) % 3)) % 2 === 0,
];

/** BCH check bits for format and version information. */
function bch(value, poly, bits) {
  let rest = value;
  for (let i = 0; i < bits; i++) rest = (rest << 1) ^ ((rest >> (bits - 1)) * poly);
  return (value << bits) | rest;
}

function penalty(m) {
  const size = m.length;
  let score = 0;
  const line = (get) => {
    let run = 0;
    let last = null;
    let history = "";
    for (let i = 0; i < size; i++) {
      const v = get(i);
      history += v ? "1" : "0";
      run = v === last ? run + 1 : 1;
      last = v;
      if (run === 5) score += 3;
      else if (run > 5) score += 1;
    }
    for (let i = 0; i + 11 <= size; i++) {
      const s = history.slice(i, i + 11);
      if (s === "10111010000" || s === "00001011101") score += 40;
    }
  };
  let dark = 0;
  for (let a = 0; a < size; a++) {
    line((i) => m[a][i]);
    line((i) => m[i][a]);
    for (let b = 0; b < size; b++) {
      if (m[a][b]) dark++;
      if (a && b && m[a][b] === m[a - 1][b] && m[a][b] === m[a][b - 1] && m[a][b] === m[a - 1][b - 1]) score += 3;
    }
  }
  return score + Math.floor(Math.abs((dark * 100) / (size * size) - 50) / 5) * 10;
}

/** Returns the modules as rows of booleans (`true` = dark), without the quiet zone. */
export function qrMatrix(text) {
  const { version, out } = codewords(new TextEncoder().encode(text));
  const size = version * 4 + 17;
  const grid = Array.from({ length: size }, () => new Array(size).fill(false));
  const fixed = Array.from({ length: size }, () => new Array(size).fill(false));
  const set = (x, y, dark) => {
    if (x < 0 || y < 0 || x >= size || y >= size) return;
    grid[y][x] = dark;
    fixed[y][x] = true;
  };

  for (let i = 0; i < size; i++) {
    set(6, i, i % 2 === 0);
    set(i, 6, i % 2 === 0);
  }
  for (const [cx, cy] of [[3, 3], [size - 4, 3], [3, size - 4]]) {
    for (let dy = -4; dy <= 4; dy++) {
      for (let dx = -4; dx <= 4; dx++) {
        const d = Math.max(Math.abs(dx), Math.abs(dy));
        set(cx + dx, cy + dy, d !== 2 && d !== 4);
      }
    }
  }
  const centers = alignment(version);
  const end = size - 7;
  for (const cy of centers) {
    for (const cx of centers) {
      if ((cx === 6 && cy === 6) || (cx === 6 && cy === end) || (cx === end && cy === 6)) continue;
      for (let dy = -2; dy <= 2; dy++) {
        for (let dx = -2; dx <= 2; dx++) set(cx + dx, cy + dy, Math.max(Math.abs(dx), Math.abs(dy)) !== 1);
      }
    }
  }
  if (version >= 7) {
    const info = bch(version, 0x1f25, 12);
    for (let i = 0; i < 18; i++) {
      const a = size - 11 + (i % 3);
      const b = Math.floor(i / 3);
      set(a, b, Boolean((info >> i) & 1));
      set(b, a, Boolean((info >> i) & 1));
    }
  }
  const format = (mask) => {
    const info = bch((LEVEL_M << 3) | mask, 0x537, 10) ^ 0x5412;
    const bit = (i) => Boolean((info >> i) & 1);
    for (let i = 0; i <= 5; i++) set(8, i, bit(i));
    set(8, 7, bit(6));
    set(8, 8, bit(7));
    set(7, 8, bit(8));
    for (let i = 9; i < 15; i++) set(14 - i, 8, bit(i));
    for (let i = 0; i < 8; i++) set(size - 1 - i, 8, bit(i));
    for (let i = 8; i < 15; i++) set(8, size - 15 + i, bit(i));
    set(8, size - 8, true);
  };
  format(0); // reserves the fields before the data is distributed

  // Data in columns of two, zigzag from the bottom right; column 6 (timing) is skipped.
  let i = 0;
  let up = true;
  for (let right = size - 1; right > 0; right -= 2) {
    if (right === 6) right = 5;
    for (let n = 0; n < size; n++) {
      const y = up ? size - 1 - n : n;
      for (const x of [right, right - 1]) {
        if (fixed[y][x]) continue;
        grid[y][x] = i < out.length * 8 && Boolean((out[i >> 3] >> (7 - (i & 7))) & 1);
        i++;
      }
    }
    up = !up;
  }

  const toggle = (mask) => {
    for (let y = 0; y < size; y++) {
      for (let x = 0; x < size; x++) if (!fixed[y][x] && MASKS[mask](x, y)) grid[y][x] = !grid[y][x];
    }
  };
  let best = 0;
  let lowest = Infinity;
  for (let mask = 0; mask < MASKS.length; mask++) {
    toggle(mask);
    format(mask);
    const score = penalty(grid);
    if (score < lowest) [best, lowest] = [mask, score];
    toggle(mask);
  }
  toggle(best);
  format(best);
  return grid;
}
