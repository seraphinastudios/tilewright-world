// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// The line of sight of docs/SIGHT.md. It is a line by line twin of
// go/sight/sight.go: a change belongs in both, and fixtures/sight holds the
// cases both have to pass. The functions have the names they have there, and
// the comments that explain the rule are there too. Every number here is
// whole and small enough for a double to be exact: the largest products are
// of two lengths of at most 2^20.

export const UNITS_PER_TILE = 1024;
export const MAX_TILES = 1024;
export const MAX_LAYERS = 1024;

const UNIT = UNITS_PER_TILE;
const MAX_SPAN = MAX_TILES * UNIT;
const MAX_POSITION = Number.MAX_SAFE_INTEGER;
// The middle of every tile up to here, either way, is a safe whole number.
const MAX_CENTER = 2 ** 43 - 1;

const CROSS_X = 1;
const CROSS_Y = 2;
const CROSS_LAYER = 4;
const CROSSINGS = [CROSS_X, CROSS_Y, CROSS_LAYER];

function checkWhole(value, name, limit) {
  if (!Number.isInteger(value) || value < -limit || value > limit) {
    throw new RangeError(`sight: ${name} is not a whole number in range`);
  }
}

// Go's type holds whole 32-bit numbers only.
function checkLayer(value) {
  if ((value | 0) !== value) throw new RangeError("sight: layer is not a whole 32-bit number");
}

function checkPoint(point) {
  checkLayer(point.layer);
  checkWhole(point.x, "x", MAX_POSITION);
  checkWhole(point.y, "y", MAX_POSITION);
}

export function center(layer, x, y) {
  checkLayer(layer);
  checkWhole(x, "tile x", MAX_CENTER);
  checkWhole(y, "tile y", MAX_CENTER);
  // Adding 0 turns -0, which Go's integers do not have, into 0.
  return { layer: layer + 0, x: x * UNIT + UNIT / 2, y: y * UNIT + UNIT / 2 };
}

export function isClear(grid, a, b) {
  checkPoint(a);
  checkPoint(b);
  // A difference too large to be exact is still far over the limit.
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const layers = b.layer - a.layer;
  if (Math.abs(dx) > MAX_SPAN || Math.abs(dy) > MAX_SPAN || Math.abs(layers) > MAX_LAYERS) {
    return false;
  }
  return new Line(grid, a, b, dx, dy, layers).clear();
}

function tileOf(position) {
  return Math.floor(position / UNIT) + 0;
}

// The line's way through the columns (or rows) of tiles.
class Axis {
  constructor(from, delta) {
    const tile = tileOf(from);
    const inside = from - tile * UNIT;
    // The tile the line is in, or, when it runs along an edge, the one after
    // that edge; the other is tile - 1.
    this.tile = tile;
    // The line runs along the edge between two columns.
    this.edge = false;
    this.step = Math.sign(delta);
    // How far the line goes, and how far it has gone at the next edge.
    this.length = Math.abs(delta);
    this.next = 0;
    if (delta > 0) {
      this.next = UNIT - inside;
    } else if (delta < 0 && inside > 0) {
      this.next = inside;
    } else if (delta < 0) {
      // It starts on an edge and leaves the tile after it at once.
      this.tile = tile - 1;
      this.next = UNIT;
    } else {
      this.edge = inside === 0;
    }
  }

  // Whether the line meets another edge before its end. An edge exactly at
  // the end is not crossed.
  ahead() {
    return this.next < this.length;
  }

  advance() {
    this.tile += this.step;
    this.next += UNIT;
  }
}

class Line {
  constructor(grid, a, b, dx, dy, layers) {
    this.grid = grid;
    this.x = new Axis(a.x, dx);
    this.y = new Axis(a.y, dy);
    this.layer = a.layer + 0;
    this.step = Math.sign(layers);
    // How many times the line changes layer, and how often it has. Change k
    // is at (2k+1)/(2*layers) of the line.
    this.layers = Math.abs(layers);
    this.changed = 0;
    // The tiles the two points are in.
    this.aLayer = a.layer;
    this.aX = tileOf(a.x);
    this.aY = tileOf(a.y);
    this.bLayer = b.layer;
    this.bX = tileOf(b.x);
    this.bY = tileOf(b.y);
  }

  // Whether the line may be in a tile.
  open(layer, x, y) {
    if (
      (layer === this.aLayer && x === this.aX && y === this.aY) ||
      (layer === this.bLayer && x === this.bX && y === this.bY)
    ) {
      return true;
    }
    return !this.grid.opaque(layer, x, y);
  }

  clear() {
    // Along an edge the line is in the tiles on both sides of it, and passes
    // while it can stay in one or change to the other. A line can run along
    // an edge on one axis only, or stand on a corner on both.
    const sides = [[0, 0]];
    if (this.x.edge) sides.push([-1, 0]);
    if (this.y.edge) sides.push(...sides.map(([x]) => [x, -1]));
    let reached = sides.map(([x, y]) => this.open(this.layer, this.x.tile + x, this.y.tile + y));
    if (!reached.includes(true)) return false;
    for (;;) {
      const event = this.nextEvent();
      if (event === 0) return true;
      // Along an edge, one side that is open before and after the event is
      // enough. The line may then be on every open side of the edge again.
      if (!sides.some(([x, y], i) => reached[i] && this.pass(event, x, y))) return false;
      this.advance(event);
      if (sides.length > 1) {
        reached = sides.map(([x, y]) => this.open(this.layer, this.x.tile + x, this.y.tile + y));
      }
    }
  }

  // What the line meets next, or 0 at its end.
  nextEvent() {
    let event = 0;
    // The place of the event found so far, as a fraction of the line.
    let at = 0;
    let of = 1;
    if (this.x.ahead()) {
      event = CROSS_X;
      at = this.x.next;
      of = this.x.length;
    }
    if (this.y.ahead()) {
      const { next, length } = this.y;
      const difference = next * of - at * length;
      if (event === 0 || difference < 0) {
        event = CROSS_Y;
        at = next;
        of = length;
      } else if (difference === 0) {
        event |= CROSS_Y;
      }
    }
    if (this.changed < this.layers) {
      const difference = (2 * this.changed + 1) * of - at * (2 * this.layers);
      if (event === 0 || difference < 0) event = CROSS_LAYER;
      else if (difference === 0) event |= CROSS_LAYER;
    }
    return event;
  }

  // Whether the line gets past an event, on one side of the edge it may run
  // along: whether there is a way from the tile before to the one after it
  // that changes column, row and layer once each, in any order, and leads
  // through open tiles only.
  pass(event, sideX, sideY) {
    const x = this.x.tile + sideX;
    const y = this.y.tile + sideY;
    if ((event & (event - 1)) === 0) return this.enter(event, event, x, y);
    // Bit n: the line can have taken the steps in n.
    let reached = 1;
    for (let to = 1; to <= event; to++) {
      if ((to & ~event) !== 0) continue;
      for (const last of CROSSINGS) {
        if ((to & last) !== 0 && (reached & (1 << (to & ~last))) !== 0 && this.enter(to, last, x, y)) {
          reached |= 1 << to;
          break;
        }
      }
    }
    return (reached & (1 << event)) !== 0;
  }

  // Whether the line can take the last of the steps in done, all starting
  // from tile x, y of the layer it is on.
  enter(done, last, x, y) {
    let layer = this.layer;
    if ((done & CROSS_X) !== 0) x += this.x.step;
    if ((done & CROSS_Y) !== 0) y += this.y.step;
    if ((done & CROSS_LAYER) !== 0) layer += this.step;
    if (last === CROSS_LAYER && this.grid.ground(Math.max(layer, layer - this.step), x, y)) return false;
    return this.open(layer, x, y);
  }

  advance(event) {
    if ((event & CROSS_X) !== 0) this.x.advance();
    if ((event & CROSS_Y) !== 0) this.y.advance();
    if ((event & CROSS_LAYER) !== 0) {
      this.layer += this.step;
      this.changed++;
    }
  }
}
