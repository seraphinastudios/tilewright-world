// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Runs the shared cases of fixtures/nav, which the Go twin of the search runs
// too (go/nav/cases_test.go). fixtures/nav/README.md describes them.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import { Finder, MAX_LIMIT, MAX_SPEED, MIN_SPEED } from "@seraphinastudios/tilewright-pack/nav";
import { Walker } from "@seraphinastudios/tilewright-pack/walk";

const fixture = (name) =>
  JSON.parse(readFileSync(new URL(`../../../fixtures/nav/${name}`, import.meta.url), "utf8"));
const file = fixture("cases.json");
const expected = fixture("expected.json");
const OUTCOMES = ["reached", "nearest", "limited"];

function bodyOf(name) {
  const { radius, speed, max_climb: maxClimb } = file.bodies[name];
  return { radius, speed, maxClimb };
}

const NOTHING = { height: 0, solid: false, radius: 0 };
const SOLID = { ...NOTHING, solid: true };

// Follows a path as a game would.
function walkPath(finder, walker, ground, from, { points }) {
  let at = walker.step(ground, from, 0, 0);
  let next = 0;
  for (let steps = 0; steps < 200000; steps++) {
    const way = finder.steer(points, next, at);
    next = way.next;
    if (next === points.length) return { at, steps };
    at = walker.step(ground, at, way.x, way.y);
  }
  assert.fail(`stuck at ${at.x}, ${at.y}`);
}

test("the format is the one this test reads", () => {
  assert.equal(file.format, "tilewright.nav-cases/1");
  assert.equal(expected.format, "tilewright.nav-expected/1");
  assert.deepEqual(Object.keys(expected.cases), file.cases.map(({ name }) => name));
  assert.deepEqual(Object.keys(expected.random_searches), file.random_searches.map(({ name }) => name));
});

for (const { name, outcome, body, from, to, limit, origin = [0, 0], rows } of file.cases) {
  test(name, () => {
    const finder = new Finder(bodyOf(body));
    const walker = new Walker(bodyOf(body));
    const tileAt = (x, y) => file.tiles[rows[y - origin[1]]?.[x - origin[0]]] ?? SOLID;
    const ground = (x, y) => ({ ...NOTHING, ...tileAt(x, y) });
    const start = { x: from[0], y: from[1] };
    const path = finder.find(ground, {
      from: start,
      to: { x: to[0], y: to[1] },
      extra: (x, y) => tileAt(x, y).extra ?? 0,
      limit,
    });
    assert.equal(path.outcome, outcome);
    const { at, steps } = walkPath(finder, walker, ground, start, path);
    // Strict, so -0 would not pass as 0.
    assert.deepEqual(
      { work: path.work, points: path.points.map(({ x, y, z }) => [x, y, z]), steps, end: [at.x, at.y, at.z] },
      expected.cases[name],
    );
  });
}

function tileHash(seed, x, y) {
  let h = Math.imul(x, 0x9e3779b1) ^ Math.imul(y, 0x85ebca77) ^ seed;
  h = Math.imul(h ^ (h >>> 15), 0x2c1b3c6d);
  h = Math.imul(h ^ (h >>> 12), 0x297a2d39);
  return (h ^ (h >>> 15)) >>> 0;
}

function generated({ seed, solid, things, levels, level_height: levelHeight }) {
  return (x, y) => {
    const h = tileHash(seed, x, y);
    const kind = h % 100;
    return {
      height: ((h >>> 20) % levels) * levelHeight,
      solid: kind < solid,
      radius: kind >= solid && kind < solid + things ? 1 + ((h >>> 8) % 512) : 0,
    };
  };
}

for (const searches of file.random_searches) {
  test(searches.name, () => {
    const { seed, span, unwelcome, limit } = searches;
    const finder = new Finder(bodyOf(searches.body));
    const walker = new Walker(bodyOf(searches.body));
    const ground = generated(searches);
    const extra = unwelcome > 0 ? (x, y) => ((tileHash(seed, x, y) >>> 16) % 8) * unwelcome : undefined;
    let state = seed;
    const random = () => {
      state ^= state << 13;
      state ^= state >>> 17;
      state ^= state << 5;
      return state >>> 0;
    };
    const place = () => {
      const x = (random() % (span * 1024)) - span * 512;
      return { x, y: (random() % (span * 1024)) - span * 512 };
    };
    const outcomes = [0, 0, 0];
    const hashes = [];
    let hash = 2166136261;
    const add = (value) => {
      hash = Math.imul(hash ^ value, 16777619);
    };
    for (let i = 0; i < searches.searches; i++) {
      const from = place();
      const path = finder.find(ground, { from, to: place(), extra, limit });
      const { at, steps } = walkPath(finder, walker, ground, from, path);
      const outcome = OUTCOMES.indexOf(path.outcome);
      outcomes[outcome]++;
      add(outcome + 1);
      add(path.work);
      for (const { x, y, z } of path.points) {
        add(x);
        add(y);
        add(z);
      }
      add(steps);
      add(at.x);
      add(at.y);
      if ((i + 1) % 50 === 0) {
        hashes.push(hash >>> 0);
        assert.equal(hash >>> 0, expected.random_searches[searches.name].hashes[hashes.length - 1], `search ${i + 1}`);
      }
    }
    assert.deepEqual({ outcomes, hashes }, expected.random_searches[searches.name]);
  });
}

const BODY = { radius: 0.3, speed: 0.34, maxClimb: 12 };
const open = () => NOTHING;

test("bodies, positions and limits outside the bounds are refused", () => {
  for (const wrong of [
    { radius: 0.05 },
    { radius: 0.95 },
    { radius: "0.3" },
    { speed: MIN_SPEED / 2 },
    { speed: MAX_SPEED + 0.01 },
    { speed: NaN },
    { maxClimb: -1 },
    { maxClimb: 0.5 },
  ]) {
    assert.throws(() => new Finder({ ...BODY, ...wrong }), RangeError, JSON.stringify(wrong));
  }
  const finder = new Finder(BODY);
  const from = { x: 0, y: 0 };
  const to = { x: 5000, y: 0 };
  for (const wrong of [
    { from: { x: 0.5, y: 0 } },
    { to: { x: 0, y: NaN } },
    { to: { x: 1024 * 1024 + 1, y: 0 } },
    { from: { x: 2 ** 51 + 2, y: 0 }, to: { x: 2 ** 51 + 2, y: 0 } },
    { limit: 0 },
    { limit: 1.5 },
    { limit: MAX_LIMIT + 1 },
    { extra: () => -1 },
    { extra: () => 0.5 },
    { extra: () => 65536 },
    { extra: () => undefined },
  ]) {
    assert.throws(() => finder.find(open, { from, to, ...wrong }), RangeError, JSON.stringify(wrong));
  }
  for (const wrong of [{ radius: 358.4 }, { radius: undefined }, { height: undefined }, { height: 2 ** 31 }]) {
    assert.throws(() => finder.find(() => ({ ...NOTHING, ...wrong }), { from, to }), RangeError);
  }
  // An error leaves the finder as it was.
  assert.deepEqual(finder.find(open, { from, to }).points, [{ x: 5000, y: 0, z: 0 }]);
  assert.throws(() => finder.steer([to], 0, { x: 0.5, y: 0 }), RangeError);
});

test("steering", () => {
  const finder = new Finder(BODY);
  assert.equal(finder.reach, 176);
  const points = [{ x: 1000, y: 0 }, { x: 1000, y: 90 }, { x: -1000, y: 90 }];
  const steer = (next, x, y) => finder.steer(points, next, { x, y });
  assert.deepEqual(steer(0, 0, 0), { x: 127, y: 0, next: 0 });
  assert.deepEqual(steer(0, 500, 1000), { x: 64, y: -127, next: 0 });
  assert.deepEqual(steer(0, 823, 0), { x: 127, y: 0, next: 0 });
  assert.deepEqual(steer(0, 854, 0), { x: -127, y: 6, next: 2 });
  // Strict, so a direction of -0 would not pass.
  assert.deepEqual(steer(2, 5000, 91), { x: -127, y: 0, next: 2 });
  assert.deepEqual(steer(2, -1000, 91), { x: 0, y: 0, next: 3 });
  assert.deepEqual(steer(2, 2 ** 51, -(2 ** 51)), { x: -127, y: 127, next: 2 });
});

test("a ground that asks for a path itself", () => {
  const finder = new Finder(BODY);
  const wall = (x, y) => ({ ...NOTHING, solid: x === 3 && y !== 4 });
  const query = { from: { x: 512, y: 512 }, to: { x: 6000, y: 512 } };
  const want = finder.find(wall, query);
  let inner;
  const asking = (x, y) => {
    inner ??= finder.find(wall, query);
    return wall(x, y);
  };
  assert.deepEqual(finder.find(asking, query), want);
  assert.deepEqual(inner, want);
});
