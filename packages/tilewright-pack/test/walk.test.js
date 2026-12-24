// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Runs the shared cases of fixtures/walk, which the Go twin of the movement
// rule runs too (go/walk/cases_test.go). fixtures/walk/README.md describes
// the ground and the directions of the random walks.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import {
  MAX_BODY_RADIUS,
  MAX_SPEED,
  MIN_BODY_RADIUS,
  UNITS_PER_TILE,
  Walker,
  tileOf,
  units,
} from "@seraphinastudios/tilewright-pack/walk";

const fixture = (name) =>
  JSON.parse(readFileSync(new URL(`../../../fixtures/walk/${name}`, import.meta.url), "utf8"));
const file = fixture("cases.json");
const expected = fixture("expected.json");

function walker(name) {
  const { radius, speed, max_climb: maxClimb } = file.bodies[name];
  return new Walker({ radius, speed, maxClimb });
}

const SOLID = { height: 0, solid: true, radius: 0 };
const NOTHING = { height: 0, solid: false, radius: 0 };

function groundOf({ rows, origin = [0, 0] }) {
  const tiles = Object.fromEntries(
    Object.entries(file.tiles).map(([name, tile]) => [name, { ...NOTHING, ...tile }]),
  );
  return (x, y) => tiles[rows[y - origin[1]]?.[x - origin[0]]] ?? SOLID;
}

const flat = ({ x, y, z, touched }) => [x, y, z, ...touched.flatMap((tile) => [tile.x, tile.y])];

test("the format is the one this test reads", () => {
  assert.equal(file.format, "tilewright.walk-cases/1");
  assert.equal(expected.format, "tilewright.walk-expected/1");
  assert.deepEqual(Object.keys(expected.cases), file.cases.map(({ name }) => name));
  assert.deepEqual(Object.keys(expected.random_walks), file.random_walks.map(({ name }) => name));
});

for (const walk of file.cases) {
  test(walk.name, () => {
    const mover = walker(walk.body);
    const ground = groundOf(walk);
    let at = { x: walk.start[0], y: walk.start[1] };
    const steps = [];
    for (const [dx, dy, count] of walk.moves) {
      for (let i = 0; i < count; i++) {
        at = mover.step(ground, at, dx, dy);
        steps.push(flat(at));
      }
    }
    // Strict, so -0 would not pass as 0.
    assert.deepEqual(steps, expected.cases[walk.name]);
  });
}

function randomGround({ seed, solid, things, levels, level_height: levelHeight }) {
  return (x, y) => {
    let h = Math.imul(x, 0x9e3779b1) ^ Math.imul(y, 0x85ebca77) ^ seed;
    h = Math.imul(h ^ (h >>> 15), 0x2c1b3c6d);
    h = Math.imul(h ^ (h >>> 12), 0x297a2d39);
    h = (h ^ (h >>> 15)) >>> 0;
    const kind = h % 100;
    return {
      height: ((h >>> 20) % levels) * levelHeight,
      solid: kind < solid,
      radius: kind >= solid && kind < solid + things ? 1 + ((h >>> 8) % 512) : 0,
    };
  };
}

for (const walk of file.random_walks) {
  test(walk.name, () => {
    const mover = walker(walk.body);
    const ground = randomGround(walk);
    let state = walk.seed;
    const random = () => {
      state ^= state << 13;
      state ^= state >>> 17;
      state ^= state << 5;
      return state >>> 0;
    };
    const want = expected.random_walks[walk.name];
    let hash = 2166136261;
    let at = { x: 0, y: 0 };
    let dx = 0;
    let dy = 0;
    let left = 0;
    for (let i = 0; i < walk.steps; i++) {
      if (i % 500 === 0) {
        const x = (random() % 65536) - 32768;
        at = { x, y: (random() % 65536) - 32768 };
      }
      if (left === 0) {
        dx = (random() % 255) - 127;
        dy = (random() % 255) - 127;
        left = 1 + (random() % 40);
      }
      left--;
      at = mover.step(ground, at, dx, dy);
      for (const value of flat(at)) hash = Math.imul(hash ^ value, 16777619);
      if ((i + 1) % 1000 === 0) {
        assert.deepEqual([at.x, at.y, at.z], want.checkpoints[(i + 1) / 1000 - 1], `step ${i + 1}`);
      }
    }
    assert.equal(hash >>> 0, want.hash);
    assert.equal(want.checkpoints.length, walk.steps / 1000);
  });
}

test("lengths and tiles", () => {
  assert.equal(units(0.3), 307);
  assert.equal(units(1), UNITS_PER_TILE);
  assert.deepEqual(tileOf({ x: 1024, y: -1 }), { x: 1, y: -1 });
});

test("bodies, positions and directions outside the bounds are refused", () => {
  const body = { radius: 0.3, speed: 0.34, maxClimb: 12 };
  for (const wrong of [
    { radius: MIN_BODY_RADIUS / 2 },
    { radius: MAX_BODY_RADIUS + 0.01 },
    { radius: NaN },
    { radius: "0.3" },
    { speed: 0 },
    { speed: -1 },
    { speed: MAX_SPEED + 0.01 },
    { speed: undefined },
    { maxClimb: -1 },
    { maxClimb: 0.5 },
    { maxClimb: 2 ** 32 },
  ]) {
    assert.throws(() => new Walker({ ...body, ...wrong }), RangeError, JSON.stringify(wrong));
  }
  const mover = new Walker(body);
  const open = () => NOTHING;
  for (const [x, y, dx, dy] of [
    [0.5, 0, 1, 0],
    [0, NaN, 1, 0],
    [2 ** 53, 0, 1, 0],
    [0, 0, 0.5, 0],
    [0, 0, 1, Infinity],
    [0, 0, undefined, 0],
  ]) {
    assert.throws(() => mover.step(open, { x, y }, dx, dy), RangeError);
  }
  for (const wrong of [{ radius: 358.4 }, { radius: undefined }, { height: undefined }, { height: 2 ** 31 }]) {
    const ground = () => ({ ...NOTHING, ...wrong });
    assert.throws(() => mover.step(ground, { x: 0, y: 0 }, 1, 0), RangeError, JSON.stringify(wrong));
  }
  assert.deepEqual(mover.step(open, { x: -0, y: -0 }, 0, 0), { x: 0, y: 0, z: 0, touched: [] });
});
