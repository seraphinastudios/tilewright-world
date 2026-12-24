// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Reads pieces (docs/spec/PIECE.md). Plain JavaScript: it loads no
// WebAssembly and nothing else.

const MAX_PIECE_BYTES = 1 << 20;
const MAX_STRINGS = 1 << 16;
const MAX_LOOKS = 1 << 16;
const MAX_ZONES = 1 << 16;
const MAX_THINGS = 1 << 18;
const MAX_STRING_BYTES = 1024;
const MAX_FIELDS = 64;
const MAX_GROUND_LAYERS = 8;

const MAX_U32 = 2 ** 32 - 1;
// The fewest bytes that a look and a thing take.
const LOOK_BYTES = 5;
const THING_BYTES = 3;

const BODIES = ["none", "square", "round"];

/** The data is not a piece that this version reads. */
export class PieceError extends Error {
  constructor(message) {
    super(`piece: ${message}`);
    this.name = "PieceError";
  }
}

/**
 * The name of a piece's data: the first 16 bytes of its SHA-256 in lowercase
 * hex. Browsers offer it to pages from https and localhost only.
 */
export async function pieceName(data) {
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", data));
  return Array.from(digest.subarray(0, 16), (byte) => byte.toString(16).padStart(2, "0")).join("");
}

/** Reads a piece's data, a Uint8Array. Throws a PieceError if it is not valid. */
export function decodePiece(data) {
  if (!(data instanceof Uint8Array)) {
    throw new TypeError("decodePiece takes a Uint8Array");
  }
  if (data.length > MAX_PIECE_BYTES) {
    throw new PieceError(`longer than ${MAX_PIECE_BYTES} bytes`);
  }
  return new Reader(data).piece();
}

function isBefore(a, b) {
  const length = Math.min(a.length, b.length);
  for (let i = 0; i < length; i++) {
    if (a[i] !== b[i]) return a[i] < b[i];
  }
  return a.length < b.length;
}

class Reader {
  #data;
  #at = 0;
  #strings = [];

  constructor(data) {
    this.#data = data;
  }

  piece() {
    for (const byte of [0x54, 0x57, 0x50, 0x43, 1]) {
      if (this.#byte() !== byte) throw new PieceError("not a piece of version 1");
    }
    const chunkSize = this.#byte();
    const groundLayers = this.#byte();
    if (chunkSize === 0 || groundLayers > MAX_GROUND_LAYERS) {
      throw new PieceError("chunk size or ground layers out of range");
    }
    this.#readStrings();
    const zones = this.#list(MAX_ZONES, 1, () => this.#fields());
    const looks = this.#list(MAX_LOOKS, LOOK_BYTES, () => this.#look());

    const cells = chunkSize * chunkSize;
    if (this.#data.length - this.#at < cells * (groundLayers + 2) + 1) {
      throw new PieceError("ends early");
    }
    const ground = [];
    for (let i = 0; i < groundLayers; i++) ground.push(this.#grid(cells, looks.length));
    const heights = new Int32Array(cells);
    for (let i = 0; i < cells; i++) heights[i] = this.#signed();
    const zoneGrid = this.#grid(cells, zones.length);

    let tile = 0;
    const things = this.#list(MAX_THINGS, THING_BYTES, () => {
      tile += this.#unsigned(cells - 1 - tile);
      return { tile, look: this.#index(looks.length), z: this.#signed() };
    });
    if (this.#at !== this.#data.length) throw new PieceError("something follows its end");
    return { chunkSize, zones, looks, ground, heights, zoneGrid, things };
  }

  #byte() {
    if (this.#at >= this.#data.length) throw new PieceError("ends early");
    return this.#data[this.#at++];
  }

  #bytes(count) {
    if (count > this.#data.length - this.#at) throw new PieceError("ends early");
    this.#at += count;
    return this.#data.subarray(this.#at - count, this.#at);
  }

  // Reads a varint in the fewest bytes, up to limit, which is a safe integer.
  // Sums and products of powers of two stay exact up to 2^53.
  #unsigned(limit) {
    let value = 0;
    let scale = 1;
    for (;;) {
      const byte = this.#byte();
      value += (byte & 0x7f) * scale;
      if (value > limit) throw new PieceError("a number is out of range");
      if (byte < 0x80) {
        if (byte === 0 && scale > 1) throw new PieceError("a number is longer than it needs to be");
        return value;
      }
      scale *= 128;
      // The eighth byte's highest value is past 2^53 already, so a number
      // that goes on after it is too large or has needless bytes.
      if (scale > 2 ** 49) throw new PieceError("a number is out of range");
    }
  }

  #signed() {
    const value = this.#unsigned(MAX_U32);
    return (value >>> 1) ^ -(value & 1);
  }

  // Reads a number below length.
  #index(length) {
    if (length === 0) throw new PieceError("a number is out of range");
    return this.#unsigned(length - 1);
  }

  // Reads a count and that many items, each of at least size bytes.
  #list(limit, size, read) {
    const count = this.#unsigned(limit);
    if (count * size > this.#data.length - this.#at) throw new PieceError("ends early");
    const items = [];
    for (let i = 0; i < count; i++) items.push(read());
    return items;
  }

  #readStrings() {
    // Bytes that look like a byte order mark are part of the string.
    const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
    let previous;
    this.#strings = this.#list(MAX_STRINGS, 1, () => {
      const bytes = this.#bytes(this.#unsigned(MAX_STRING_BYTES));
      if (previous && !isBefore(previous, bytes)) throw new PieceError("strings are not in order");
      previous = bytes;
      try {
        return decoder.decode(bytes);
      } catch {
        throw new PieceError("a string is not UTF-8");
      }
    });
  }

  // Reads the index plus one of a string that is not empty, or 0 for "".
  #optional() {
    const index = this.#unsigned(this.#strings.length);
    if (index === 0) return "";
    const text = this.#strings[index - 1];
    if (text === "") throw new PieceError("an empty name");
    return text;
  }

  #grid(cells, limit) {
    const grid = new Uint32Array(cells);
    for (let i = 0; i < cells; i++) grid[i] = this.#unsigned(limit);
    return grid;
  }

  #look() {
    const tag = this.#optional();
    const layer = this.#optional();
    const subLayer = this.#signed();
    if (subLayer < -32768 || subLayer > 32767) throw new PieceError("a sub-layer is out of range");
    const flags = this.#byte();
    const body = BODIES[flags & 3];
    if (flags > 31 || body === undefined) throw new PieceError("unknown flags of a look");
    return {
      tag,
      layer,
      subLayer,
      body,
      opaque: (flags & 4) !== 0,
      roof: (flags & 8) !== 0,
      ownLayerOnly: (flags & 16) !== 0,
      fields: this.#fields(),
    };
  }

  #fields() {
    const fields = new Map();
    let previous = -1;
    this.#list(MAX_FIELDS, 2, () => {
      const index = this.#index(this.#strings.length);
      const name = this.#strings[index];
      if (index <= previous || name === "") {
        throw new PieceError("field names are empty or not in order");
      }
      previous = index;
      fields.set(name, this.#value());
    });
    return fields;
  }

  #value() {
    switch (this.#byte()) {
      case 0:
        return false;
      case 1:
        return true;
      case 2:
        return this.#unsigned(Number.MAX_SAFE_INTEGER);
      case 3: {
        const value = this.#unsigned(Number.MAX_SAFE_INTEGER);
        if (value === 0) throw new PieceError("a negative zero");
        return -value;
      }
      case 4: {
        const bytes = this.#bytes(8);
        const value = new DataView(bytes.buffer, bytes.byteOffset, 8).getFloat64(0, true);
        if (!Number.isFinite(value) || Number.isSafeInteger(value)) {
          throw new PieceError("a number is not finite, or a whole one");
        }
        return value;
      }
      case 5:
        return this.#strings[this.#index(this.#strings.length)];
      default:
        throw new PieceError("an unknown kind of value");
    }
  }
}
