// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Runs the shared cases of fixtures/sight, which the Go twin of the line of
// sight runs too (go/sight/cases_test.go). fixtures/sight/README.md describes
// the random worlds and lines.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import {
  MAX_LAYERS,
  MAX_TILES,
  UNITS_PER_TILE,
  center,
  isClear,
} from "@seraphinastudios/tilewright-pack/sight";
import { UNITS_PER_TILE as WALK_UNITS } from "@seraphinastudios/tilewright-pack/walk";

const fixture = (name) =>
  JSON.parse(readFileSync(new URL(`../../../fixtures/sight/${name}`, import.meta.url), "utf8"));
const file = fixture("cases.json");
const expected = fixture("expected.json");

const pointOf = ([layer, x, y]) => ({ layer, x, y });
const NOTHING = { opaque: false, ground: false };
const EMPTY = { opaque: () => false, ground: () => false };

function gridOf({ layers, origin = [0, 0, 0] }) {
  const tiles = Object.fromEntries(
    Object.entries(file.tiles).map(([name, tile]) => [name, { ...NOTHING, ...tile }]),
  );
  const at = (layer, x, y) =>
    tiles[layers[layer - origin[0]]?.[y - origin[2]]?.[x - origin[1]]] ?? NOTHING;
  return {
    opaque: (layer, x, y) => at(layer, x, y).opaque,
    ground: (layer, x, y) => at(layer, x, y).ground,
  };
}

test("the format is the one this test reads", () => {
  assert.equal(file.format, "tilewright.sight-cases/1");
  assert.equal(expected.format, "tilewright.sight-expected/1");
  assert.deepEqual(Object.keys(expected.random_lines), file.random_lines.map(({ name }) => name));
});

for (const line of file.cases) {
  test(line.name, () => {
    const grid = gridOf(line);
    assert.equal(isClear(grid, pointOf(line.from), pointOf(line.to)), line.clear, "there");
    assert.equal(isClear(grid, pointOf(line.to), pointOf(line.from)), line.clear, "back");
  });
}

function randomGrid({ seed, opaque, ground }) {
  const hash = (layer, x, y) => {
    let h = Math.imul(x, 0x9e3779b1) ^ Math.imul(y, 0x85ebca77) ^ Math.imul(layer, 0xc2b2ae3d) ^ seed;
    h = Math.imul(h ^ (h >>> 15), 0x2c1b3c6d);
    h = Math.imul(h ^ (h >>> 12), 0x297a2d39);
    return (h ^ (h >>> 15)) >>> 0;
  };
  return {
    opaque: (layer, x, y) => hash(layer, x, y) % 1000 < opaque,
    ground: (layer, x, y) => (hash(layer, x, y) >>> 10) % 1000 < ground,
  };
}

for (const set of file.random_lines) {
  test(set.name, () => {
    const { seed, layers, span, grain, origin = [0, 0, 0], lines } = set;
    const grid = randomGrid(set);
    let state = seed;
    const random = () => {
      state ^= state << 13;
      state ^= state >>> 17;
      state ^= state << 5;
      return state >>> 0;
    };
    const place = () => (random() % ((span * UNITS_PER_TILE) / grain)) * grain;
    const point = () => {
      const layer = origin[0] + (random() % layers);
      const x = origin[1] * UNITS_PER_TILE + place();
      return { layer, x, y: origin[2] * UNITS_PER_TILE + place() };
    };
    const want = expected.random_lines[set.name];
    let hash = 2166136261;
    let count = 0;
    for (let i = 0; i < lines; i++) {
      const a = point();
      const b = point();
      const clear = isClear(grid, a, b);
      if (isClear(grid, b, a) !== clear) assert.fail(`line ${i + 1} is not the same back`);
      if (clear) count++;
      hash = Math.imul(hash ^ (clear ? 1 : 0), 16777619);
      if ((i + 1) % 1000 === 0) {
        assert.equal(hash >>> 0, want.checkpoints[(i + 1) / 1000 - 1], `lines up to ${i + 1}`);
      }
    }
    assert.equal(count, want.clear);
    assert.equal(want.checkpoints.length, lines / 1000);
  });
}

test("the middle of a tile", () => {
  assert.equal(UNITS_PER_TILE, WALK_UNITS);
  assert.deepEqual(center(2, -1, 3), { layer: 2, x: -512, y: 3584 });
  // Strict, so -0 would not pass as 0.
  assert.deepEqual(center(-0, -0, -0), { layer: 0, x: 512, y: 512 });
  const last = 2 ** 43 - 1;
  assert.deepEqual(center(0, last, -last), { layer: 0, x: 2 ** 53 - 512, y: -(2 ** 53) + 1536 });
  for (const [layer, x, y] of [
    [0.5, 0, 0],
    [2 ** 31, 0, 0],
    [0, 0.5, 0],
    [0, 0, 2 ** 43],
    [0, -(2 ** 43), 0],
    [0, undefined, 0],
  ]) {
    assert.throws(() => center(layer, x, y), RangeError);
  }
});

test("points that are not whole numbers in range are refused", () => {
  const good = { layer: 0, x: 512, y: 512 };
  for (const wrong of [
    { layer: 0.5 },
    { layer: 2 ** 31 },
    { layer: -(2 ** 31) - 1 },
    { layer: undefined },
    { layer: NaN },
    { x: 0.5 },
    { x: NaN },
    { x: "512" },
    { x: 2 ** 53 },
    { y: -(2 ** 53) },
    { y: Infinity },
    { y: undefined },
  ]) {
    const bad = { ...good, ...wrong };
    assert.throws(() => isClear(EMPTY, good, bad), RangeError, String(Object.values(wrong)));
    assert.throws(() => isClear(EMPTY, bad, good), RangeError, String(Object.values(wrong)));
  }
});

test("a line longer than the limits is not clear, however long", () => {
  const start = { layer: 0, x: 0, y: 0 };
  const span = MAX_TILES * UNITS_PER_TILE;
  for (const [layer, x, y, clear] of [
    [MAX_LAYERS, span, -span, true],
    [0, span + 1, 0, false],
    [0, 0, -span - 1, false],
    [-MAX_LAYERS - 1, 0, 0, false],
  ]) {
    assert.equal(isClear(EMPTY, start, { layer, x, y }), clear);
  }
  const far = Number.MAX_SAFE_INTEGER;
  assert.equal(
    isClear(EMPTY, { layer: -(2 ** 31), x: -far, y: far }, { layer: 2 ** 31 - 1, x: far, y: -far }),
    false,
  );
});

test("the grid is asked little, and never about a tile -0", () => {
  let asked = 0;
  const seen = (layer, x, y) => {
    asked++;
    if ([layer, x, y].some((value) => Object.is(value, -0))) assert.fail("-0");
    return false;
  };
  const grid = { opaque: seen, ground: seen };
  assert.equal(isClear(grid, center(0, 0, 0), center(MAX_LAYERS, MAX_TILES, MAX_TILES)), true);
  // Every tile entered is asked about once, and ground at every change.
  assert.ok(asked <= 8 * (2 * MAX_TILES + 2 * MAX_LAYERS), `asked ${asked} times`);
  for (const x of [-2048, -512, -0, 0, 512]) {
    for (const y of [-1024, -0, 512]) {
      for (const layer of [-1, -0, 1]) {
        isClear(grid, { layer: -0, x: -0, y: -0 }, { layer, x, y });
        isClear(grid, { layer, x, y }, { layer: -0, x: -0, y: -0 });
      }
    }
  }
});
