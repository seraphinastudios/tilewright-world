// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// The movement rule of docs/WALKING.md. It is a line by line twin of
// go/walk/walk.go: a change belongs in both, and fixtures/walk holds the
// cases both have to pass. Every number here is a double. Those that are
// whole units are small enough to be exact, squares included.

export const UNITS_PER_TILE = 1024;
export const MIN_BODY_RADIUS = 1 / 16;
export const MAX_BODY_RADIUS = 0.9;
export const MAX_SPEED = 8;
export const MAX_THING_RADIUS = 0.5;

const MAX_STRETCH = 32;
const MAX_PUSHES = 8;
const MAX_THING_UNITS = MAX_THING_RADIUS * UNITS_PER_TILE;
// A need that every place meets: less than any rank.
const NO_NEED = -(2 ** 40);
const MAX_CLIMB = 0xffff_ffff;
// Positions the Go twin and a double both hold exactly, with room for a step.
const MAX_POSITION = 2 ** 52;
const MAX_DIRECTION = 0x7fff_ffff;

// The nearest whole number, halves upwards. Not Math.round, which differs
// for the largest double below 0.5.
function round(value) {
  return Math.floor(value + 0.5);
}

export function units(tiles) {
  return round(tiles * UNITS_PER_TILE);
}

export function tileOf(position) {
  return { x: Math.floor(position.x / UNITS_PER_TILE), y: Math.floor(position.y / UNITS_PER_TILE) };
}

// How far value is beyond the tile's side that starts at low, negative below
// it and 0 within it.
function outside(value, low) {
  if (value < low) return value - low;
  if (value > low + UNITS_PER_TILE) return value - low - UNITS_PER_TILE;
  return 0;
}

function edgeDepth(blocker, x, y) {
  return Math.min(
    x - blocker.x,
    blocker.x + UNITS_PER_TILE - x,
    y - blocker.y,
    blocker.y + UNITS_PER_TILE - y,
  );
}

// How far a point is from a blocker. Larger is farther. It is the square of
// the distance, except inside a square, where it is minus the distance to
// the nearest edge.
function rank(blocker, x, y) {
  if (blocker.round) {
    const dx = x - blocker.x;
    const dy = y - blocker.y;
    return dx * dx + dy * dy;
  }
  const dx = outside(x, blocker.x);
  const dy = outside(y, blocker.y);
  if (dx !== 0 || dy !== 0) return dx * dx + dy * dy;
  return -edgeDepth(blocker, x, y);
}

// Moves the point (x, y) out of the blocker, if it is nearer than
// blocker.need, and returns by how much it was too near, or 0. The point is
// left in pushed. The body is at (px, py), which is as far as
// blocker.need asks.
const pushed = new Float64Array(2);
function push(blocker, x, y, px, py) {
  pushed[0] = x;
  pushed[1] = y;
  const dx = blocker.round ? x - blocker.x : outside(x, blocker.x);
  const dy = blocker.round ? y - blocker.y : outside(y, blocker.y);
  const square = dx * dx + dy * dy;
  if (blocker.need > 0) {
    // The point may be too near by a hair, as rounding decides below.
    if (square >= blocker.need - 1) return 0;
    const need = Math.sqrt(blocker.need);
    if (square > 0) {
      // Straight away from the nearest point of the blocker.
      const distance = Math.sqrt(square);
      pushed[0] = x - dx + (dx / distance) * need;
      pushed[1] = y - dy + (dy / distance) * need;
      return need - distance;
    }
    // The point is inside, where the body is not: undo the part of the move
    // that led in.
    if (blocker.round || outside(px, blocker.x) !== 0) pushed[0] = px;
    if (blocker.round || outside(py, blocker.y) !== 0) pushed[1] = py;
    return need;
  }
  // The body's centre is inside a square: it must not go deeper.
  if (blocker.round || square > 0) return 0;
  const depth = edgeDepth(blocker, x, y);
  const need = -blocker.need;
  if (depth <= need) return 0;
  if (Math.min(px - blocker.x, blocker.x + UNITS_PER_TILE - px) === need) pushed[0] = px;
  else pushed[1] = py;
  return depth - need;
}

function keeps(blockers, x, y) {
  for (const blocker of blockers) {
    if (rank(blocker, x, y) < blocker.need) return false;
  }
  return true;
}

function checkNumber(value, name, minimum, maximum) {
  if (typeof value !== "number" || !(value >= minimum && value <= maximum)) {
    throw new RangeError(`walk: ${name} out of range`);
  }
}

function checkWhole(value, name, minimum, maximum) {
  checkNumber(value, name, minimum, maximum);
  if (!Number.isInteger(value)) throw new RangeError(`walk: ${name} is not a whole number`);
}

// What the game says about a tile. Go's types hold whole 32-bit numbers only;
// anything else here would silently move the body differently.
function tileAt(ground, x, y) {
  const tile = ground(x, y);
  if ((tile.height | 0) !== tile.height || (tile.radius | 0) !== tile.radius) {
    throw new RangeError(`walk: height or radius of tile ${x}, ${y} is not a whole 32-bit number`);
  }
  return tile;
}

export class Walker {
  #radius;
  #speed;
  #climb;

  constructor(body) {
    checkNumber(body.radius, "body radius", MIN_BODY_RADIUS, MAX_BODY_RADIUS);
    checkNumber(body.speed, "speed", Number.MIN_VALUE, MAX_SPEED);
    checkWhole(body.maxClimb, "maxClimb", 0, MAX_CLIMB);
    this.#radius = units(body.radius);
    this.#speed = body.speed * UNITS_PER_TILE;
    this.#climb = body.maxClimb;
  }

  step(ground, from, directionX, directionY) {
    checkWhole(from.x, "x", -MAX_POSITION, MAX_POSITION);
    checkWhole(from.y, "y", -MAX_POSITION, MAX_POSITION);
    checkWhole(directionX, "direction", -MAX_DIRECTION - 1, MAX_DIRECTION);
    checkWhole(directionY, "direction", -MAX_DIRECTION - 1, MAX_DIRECTION);
    // Everything is computed from the corner of the tile the step begins in,
    // so it does not depend on where on the plane that is.
    const originX = Math.floor(from.x / UNITS_PER_TILE);
    const originY = Math.floor(from.y / UNITS_PER_TILE);
    const baseX = originX * UNITS_PER_TILE;
    const baseY = originY * UNITS_PER_TILE;
    let px = from.x - baseX;
    let py = from.y - baseY;

    let atX = 0;
    let atY = 0;
    const blockers = [];
    const touched = [];
    let z = this.#look(ground, originX, originY, atX, atY, blockers);
    const zBefore = z;
    // Adding 0 turns -0, which Go's integers do not have, into 0.
    if (directionX === 0 && directionY === 0) return { x: from.x + 0, y: from.y + 0, z, touched };

    const length = Math.sqrt(directionX * directionX + directionY * directionY);
    const stretches = Math.ceil(this.#speed / MAX_STRETCH);
    const moveX = ((directionX / length) * this.#speed) / stretches;
    const moveY = ((directionY / length) * this.#speed) / stretches;

    // The body is at the whole units (px, py). (x, y) is the same place
    // before rounding, so that rounding does not add up within a step.
    let x = px;
    let y = py;
    for (let stretch = 0; stretch < stretches; stretch++) {
      let wantX = x + moveX;
      let wantY = y + moveY;
      for (const blocker of blockers) {
        blocker.need = Math.min(blocker.keep, rank(blocker, px, py));
        // The body stepped down from there and has not quite left it, so it
        // may still step back.
        if (blocker.high && blocker.need < blocker.keep) blocker.need = NO_NEED;
      }
      for (let pushes = 0; pushes < MAX_PUSHES; pushes++) {
        let deepest = 0;
        let deepestX = 0;
        let deepestY = 0;
        let hit;
        for (const blocker of blockers) {
          const depth = push(blocker, wantX, wantY, px, py);
          if (depth > deepest) {
            deepest = depth;
            deepestX = pushed[0];
            deepestY = pushed[1];
            hit = blocker;
          }
        }
        if (hit === undefined) break;
        wantX = deepestX;
        wantY = deepestY;
        const { tileX, tileY } = hit;
        if (!touched.some((tile) => tile.x === tileX && tile.y === tileY)) {
          touched.push({ x: tileX, y: tileY });
        }
      }

      // The nearest whole units that keep every distance, exactly.
      const nearX = round(wantX);
      const nearY = round(wantY);
      const farX = nearX > wantX ? nearX - 1 : nearX + 1;
      const farY = nearY > wantY ? nearY - 1 : nearY + 1;
      let qx = nearX;
      let qy = nearY;
      if (keeps(blockers, nearX, nearY)) {
        // The usual case.
      } else if (keeps(blockers, farX, nearY)) {
        qx = farX;
      } else if (keeps(blockers, nearX, farY)) {
        qy = farY;
      } else if (keeps(blockers, farX, farY)) {
        qx = farX;
        qy = farY;
      } else {
        qx = wantX = px;
        qy = wantY = py;
      }
      // Every further stretch would end the same way.
      if (qx === px && qy === py && wantX === x && wantY === y) break;
      px = qx;
      py = qy;
      x = wantX;
      y = wantY;
      const nowX = Math.floor(px / UNITS_PER_TILE);
      const nowY = Math.floor(py / UNITS_PER_TILE);
      if (nowX !== atX || nowY !== atY) {
        atX = nowX;
        atY = nowY;
        z = this.#look(ground, originX, originY, atX, atY, blockers);
      }
    }
    const to = { x: baseX + px + 0, y: baseY + py + 0, z, touched };
    // Pushed about between two things, a body could end up behind or beside
    // where it was, and then again and again. It rests instead of trembling.
    // Sliding round one thing may lead exactly sideways for a while.
    const gained = (to.x - from.x) * directionX + (to.y - from.y) * directionY;
    if (gained < 0 || (gained === 0 && touched.length > 1)) {
      return { x: from.x + 0, y: from.y + 0, z: zBefore, touched };
    }
    return to;
  }

  // Lists what blocks around a body whose centre is in the tile (atX, atY),
  // counted from the origin, and returns the height of the ground there.
  #look(ground, originX, originY, atX, atY, blockers) {
    blockers.length = 0;
    // Need starts as a number outside the engine's small integers, because it
    // becomes a double later. Starting it at 0 makes a step ten times slower.
    const height = tileAt(ground, originX + atX, originY + atY).height + 0;
    for (let ty = atY - 1; ty <= atY + 1; ty++) {
      for (let tx = atX - 1; tx <= atX + 1; tx++) {
        const tileX = originX + tx;
        const tileY = originY + ty;
        const tile = tileAt(ground, tileX, tileY);
        const x = tx * UNITS_PER_TILE;
        const y = ty * UNITS_PER_TILE;
        if (tile.solid || tile.height - height > this.#climb) {
          const keep = this.#radius * this.#radius;
          blockers.push({ tileX, tileY, round: false, high: !tile.solid, x, y, keep, need: NO_NEED });
        }
        if (tile.radius > 0) {
          const distance = this.#radius + Math.min(tile.radius, MAX_THING_UNITS);
          blockers.push({
            tileX,
            tileY,
            round: true,
            high: false,
            x: x + UNITS_PER_TILE / 2,
            y: y + UNITS_PER_TILE / 2,
            keep: distance * distance,
            need: NO_NEED,
          });
        }
      }
    }
    return height;
  }
}
