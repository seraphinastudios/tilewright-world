// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Runs the conformance file that the Go reader writes
// (fixtures/pieces/README.md).

import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";

import { decodePiece, PieceError, pieceName } from "@seraphinastudios/tilewright-pack/piece";

const file = new URL("../../../fixtures/pieces/conformance.json", import.meta.url);
const conformance = JSON.parse(await readFile(file, "utf8"));
const bytes = (text) => new Uint8Array(Buffer.from(text, "base64"));

// A decoded piece in the form of the conformance file. Entries, not objects,
// so that a field named __proto__ counts.
const entries = (fields) => [...fields].sort(([a], [b]) => (a < b ? -1 : 1));
const plain = (piece) => ({
  chunkSize: piece.chunkSize,
  zones: piece.zones.map(entries),
  looks: piece.looks.map((look) => ({ ...look, fields: entries(look.fields) })),
  ground: piece.ground.map((grid) => Array.from(grid)),
  heights: Array.from(piece.heights),
  zoneGrid: Array.from(piece.zoneGrid),
  things: piece.things.map(({ tile, look, z }) => [tile, look, z]),
});
const wanted = (piece) => ({
  ...piece,
  zones: piece.zones.map((zone) => entries(Object.entries(zone))),
  looks: piece.looks.map((look) => ({ ...look, fields: entries(Object.entries(look.fields)) })),
});

test("the conformance file is one this test knows", () => {
  assert.equal(conformance.format, "tilewright.piece-conformance/1");
  assert.ok(conformance.valid.length >= 10 && conformance.invalid.length >= 40);
});

for (const { what, name, data, piece } of conformance.valid) {
  test(`reads ${what}`, async () => {
    assert.deepEqual(plain(decodePiece(bytes(data))), wanted(piece));
    assert.equal(await pieceName(bytes(data)), name);
  });
}

for (const { what, data } of conformance.invalid) {
  test(`refuses ${what}`, () => {
    assert.throws(() => decodePiece(bytes(data)), PieceError);
  });
}

test("refuses every shortened copy of a piece, and anything after its end", () => {
  const data = bytes(conformance.valid[0].data);
  for (let length = 0; length < data.length; length++) {
    assert.throws(() => decodePiece(data.subarray(0, length)), PieceError, `${length} bytes`);
  }
  assert.throws(() => decodePiece(new Uint8Array([...data, 0])), PieceError);
});

test("a changed byte gives a piece or a PieceError, never another error", () => {
  const data = bytes(conformance.valid[0].data);
  for (let at = 0; at < data.length; at++) {
    for (const change of [0x01, 0x80, 0xff]) {
      const damaged = data.slice();
      damaged[at] ^= change;
      try {
        decodePiece(damaged);
      } catch (error) {
        assert.ok(error instanceof PieceError, `byte ${at}: ${error}`);
      }
    }
  }
});

test("refuses more than 1 MiB before it reads anything", () => {
  assert.throws(() => decodePiece(new Uint8Array((1 << 20) + 1)), /longer than 1048576 bytes/);
});

test("takes bytes only, and from the middle of a buffer too", () => {
  assert.throws(() => decodePiece([84, 87]), TypeError);
  const data = bytes(conformance.valid[0].data);
  const inside = new Uint8Array(data.length + 16);
  inside.set(data, 3);
  assert.deepEqual(decodePiece(inside.subarray(3, 3 + data.length)), decodePiece(data));
});
