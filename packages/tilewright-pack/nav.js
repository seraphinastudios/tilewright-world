// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// The search for paths of docs/PATHS.md. It is a twin of go/nav: a change
// belongs in both, and fixtures/nav holds the cases both have to pass. The
// functions have the names they have there, and the comments that explain
// them are there too. Every number that is a whole unit or a cost is small
// enough to be exact.

import {
  MAX_BODY_RADIUS,
  MAX_THING_RADIUS,
  MIN_BODY_RADIUS,
  UNITS_PER_TILE,
  Walker,
  units,
} from "./walk.js";

export const MIN_SPEED = 1 / 64;
export const MAX_SPEED = 1;
export const MAX_DISTANCE = 1024;
export const DEFAULT_LIMIT = 20_000;
export const MAX_LIMIT = 2 ** 17;

const UNIT = UNITS_PER_TILE;
const HALF = UNIT / 2;
const MAX_POSITION = 2 ** 51;
const MAX_CLIMB = 0xffff_ffff;
const MAX_THING_UNITS = MAX_THING_RADIUS * UNIT;
const PROBE_UNITS = 64;
const CREEP = 8;
const PATIENCE = 32;
// How much nearer than its radius the straight line between two points of a
// path may pass something. The walker slides round.
const SLACK = 16;
const NO_COST = 2 ** 52;
// How many quarters nearest looks into.
const FEW = 16;

const NORTH = 0;
const EAST = 1;
const SOUTH = 2;
const WEST = 3;

const SETTLED = 0;
const LOOSE = 1;
const BRINK = 2;
const KINDS = 3;

const UNSEEN = 0;
const SEEN = 1;
const DONE = 2;
const BANNED = 3;

const ALL_LINKS = 0xffff;
const PER_QUARTER = 4 * KINDS;
const PER_ROOM = 4 * PER_QUARTER;

const REACHED = "reached";
const NEAREST = "nearest";
const LIMITED = "limited";

// What land returns.
const NOWHERE = 0;
const BESIDE = 1;
const LANDED = 2;

const WAYS = [
  [1, 0], [0, 1], [-1, 0], [0, -1], [1, 1], [-1, 1], [-1, -1], [1, -1],
  [2, 1], [1, 2], [-1, 2], [-2, 1], [-2, -1], [-1, -2], [1, -2], [2, -1],
];

function checkNumber(value, name, minimum, maximum) {
  if (typeof value !== "number" || !(value >= minimum && value <= maximum)) {
    throw new RangeError(`nav: ${name} out of range`);
  }
}

function checkWhole(value, name, minimum, maximum) {
  checkNumber(value, name, minimum, maximum);
  if (!Number.isInteger(value)) throw new RangeError(`nav: ${name} is not a whole number`);
}

function checkPosition(position, name) {
  checkWhole(position.x, `x of ${name}`, -MAX_POSITION, MAX_POSITION);
  checkWhole(position.y, `y of ${name}`, -MAX_POSITION, MAX_POSITION);
}

function squareBetween(a, b) {
  return (a.x - b.x) * (a.x - b.x) + (a.y - b.y) * (a.y - b.y);
}

function lengthBetween(a, b) {
  return Math.floor(Math.sqrt(squareBetween(a, b)) + 0.5);
}

function scale(v, longer) {
  const n = Math.floor((Math.abs(v) * 254 + longer) / (2 * longer));
  return v < 0 ? 0 - n : n;
}

// A way that is not (0, 0), scaled so that its longer side is 127.
function direction(x, y) {
  let longer = Math.max(Math.abs(x), Math.abs(y));
  while (longer > 2 ** 40) {
    x = Math.trunc(x / 2);
    y = Math.trunc(y / 2);
    longer = Math.floor(longer / 2);
  }
  return { x: scale(x, longer), y: scale(y, longer) };
}

// The square of the distance from a point of a room to the tile k around it.
function squareDistance(k, x, y) {
  const column = k % 3;
  const row = (k - column) / 3;
  const dx = column === 0 ? x : column === 2 ? UNIT - x : 0;
  const dy = row === 0 ? y : row === 2 ? UNIT - y : 0;
  return dx * dx + dy * dy;
}

// The smallest whole number whose square is at least v.
function rootUp(v) {
  let root = Math.floor(Math.sqrt(v));
  while (root * root < v) root++;
  while (root > 0 && (root - 1) * (root - 1) >= v) root--;
  return root;
}

function firstBit(mask) {
  for (let i = 0; i < 4; i++) if ((mask >> i) & 1) return i;
  return 0;
}

// The square of the distance from (cx, cy) to the line from (px, py) to
// (qx, qy).
function lineDistance(cx, cy, px, py, qx, qy) {
  const dx = qx - px;
  const dy = qy - py;
  cx -= px;
  cy -= py;
  const square = dx * dx + dy * dy;
  const along = cx * dx + cy * dy;
  if (along <= 0) return cx * cx + cy * cy;
  if (along >= square) return (cx - dx) * (cx - dx) + (cy - dy) * (cy - dy);
  const across = cx * dy - cy * dx;
  return (across * across) / square;
}

class Search {
  // The table of tiles by place. A slot is in use if the tile it names says so.
  table = new Int32Array(256);
  slots = new Int32Array(128);
  // The nodes of all rooms.
  cost = new Float64Array(64 * PER_ROOM);
  parent = new Int32Array(64 * PER_ROOM);
  nodeX = new Int32Array(64 * PER_ROOM);
  nodeY = new Int32Array(64 * PER_ROOM);
  state = new Uint8Array(64 * PER_ROOM);
  // The queue: guess, cost, order and node of each entry.
  guesses = new Float64Array(1024);
  costs = new Float64Array(1024);
  orders = new Int32Array(1024);
  ids = new Int32Array(1024);

  find(finder, ground, query, limit) {
    this.finder = finder;
    this.ground = ground;
    this.extra = query.extra;
    this.limit = limit;
    this.tileX = Math.floor(query.from.x / UNIT);
    this.tileY = Math.floor(query.from.y / UNIT);
    this.lowX = this.tileX * UNIT;
    this.lowY = this.tileY * UNIT;
    this.from = { x: query.from.x - this.lowX, y: query.from.y - this.lowY };
    this.to = { x: query.to.x - this.lowX, y: query.to.y - this.lowY };
    this.tiles = [];
    this.rooms = [];
    this.looked = 0;
    this.walked = 0;
    this.budget = Math.max(Math.floor(limit / 2), 1);
    this.path = [];
    // What the search already asked the game, for the walker.
    this.answers = (x, y) => this.tiles[this.tileAt(x - this.tileX, y - this.tileY)];
    const path = this.search();
    this.finder = this.ground = this.extra = this.answers = undefined;
    this.tiles = this.rooms = this.path = this.seeds = undefined;
    return path;
  }

  search() {
    this.target = this.to;
    this.direct = true;
    this.standable = this.free(this.to.x, this.to.y);
    if (this.standable) {
      if (this.within(this.from, this.to) && this.isAt(this.from, this.to)) return { outcome: REACHED, points: [], work: 0 };
      if (this.straightAhead()) return this.answer(REACHED);
      if (this.walked >= this.budget) return this.cut(1);
    }
    if (!this.standable) this.target = this.placeBeside(this.to, false);
    this.foot = this.target;
    if ((this.standable || this.target !== this.to) && !this.settled(this.target.x, this.target.y)) {
      this.foot = this.placeBeside(this.target, true);
    }
    for (;;) {
      let outcome = this.run();
      let last = this.goalParent;
      if (outcome === REACHED) {
        this.collect(last, this.target);
        if (!this.standable) {
          outcome = NEAREST;
          this.approach(this.target, -1);
        }
      } else {
        last = this.nearest();
      }
      this.walkable();
      const raw = this.path;
      this.straighten();
      let stuck = this.follow(this.path);
      if (stuck >= 0 && !this.missed && this.walked < this.budget) {
        this.path = raw;
        stuck = this.follow(this.path);
      }
      if (stuck >= 0 && this.missed && this.walked < this.budget) {
        const where = this.land();
        if (where !== NOWHERE) stuck = -1;
        if (where === BESIDE && outcome === REACHED) outcome = NEAREST;
      }
      if (stuck < 0) return this.answer(outcome);
      if (this.walked >= this.budget) return this.cut(stuck);
      if (this.looked >= this.limit) {
        this.stopAt(stuck, this.missed);
        return this.answer(LIMITED);
      }
      if (!this.ban(stuck, last) && outcome !== REACHED) {
        this.stopAt(stuck, this.missed);
        return this.answer(outcome);
      }
    }
  }

  cut(stuck) {
    this.budget = this.limit;
    this.stopAt(stuck, true);
    return this.answer(LIMITED);
  }

  stopAt(stuck, halt) {
    if (this.missed && !this.inReach(this.halt, this.path[stuck])) halt = false;
    this.path.length = stuck;
    if (!halt) return;
    this.path.push({ ...this.halt, node: -1, cost: 0 });
    if (this.follow(this.path) >= 0) this.path.length = stuck;
  }

  land() {
    const last = this.path[this.path.length - 1];
    const end = { x: last.x, y: last.y };
    const { halt } = this;
    const { reach } = this.finder;
    let best = end;
    let bestSquare = Infinity;
    for (const away of [Math.floor(reach / 2), reach]) {
      for (const [dx, dy] of WAYS.slice(0, 8)) {
        const by = dx !== 0 && dy !== 0 ? Math.floor((away * 3) / 4) : away;
        const to = { x: end.x + dx * by, y: end.y + dy * by };
        if (!this.settled(to.x, to.y) || !this.canWalk(to, end)) continue;
        last.x = to.x;
        last.y = to.y;
        if (this.follow(this.path) < 0 && this.isAt(this.halt, end)) {
          if (this.within(this.halt, end)) return LANDED;
          const square = squareBetween(this.halt, end);
          if (square < bestSquare) {
            best = to;
            bestSquare = square;
          }
        }
      }
    }
    last.x = best.x;
    last.y = best.y;
    if (best !== end) return BESIDE;
    this.halt = halt;
    this.missed = true;
    return NOWHERE;
  }

  answer(outcome) {
    const points = this.path.slice(1).map(({ x, y }) => ({
      x: this.lowX + x,
      y: this.lowY + y,
      z: this.tiles[this.tileAt(x >> 10, y >> 10)].height,
    }));
    return { outcome, points, work: Math.max(this.looked, this.walked) };
  }

  within(a, b) {
    return squareBetween(a, b) <= this.finder.reach * this.finder.reach;
  }

  level(a, b) {
    return this.inReach(a, b) && this.inReach(b, a);
  }

  isAt(at, end) {
    return this.inReach(at, end) && this.canWalk(at, end);
  }

  inReach(at, end) {
    const { height } = this.tiles[this.tileAt(end.x >> 10, end.y >> 10)];
    const rise = height - this.tiles[this.tileAt(at.x >> 10, at.y >> 10)].height;
    return rise <= this.finder.climb;
  }

  step(walker, at, dx, dy) {
    const to = walker.step(this.answers, { x: this.lowX + at.x, y: this.lowY + at.y }, dx, dy);
    return { x: to.x - this.lowX, y: to.y - this.lowY };
  }

  // Tiles and rooms: room.go.

  tileAt(x, y) {
    if (this.table.length < 2 * (this.tiles.length + 1)) this.grow();
    const slot = this.lookup(x, y);
    const known = this.table[slot];
    if (this.holds(slot, known)) return known;
    const wide = this.tileX + x;
    const high = this.tileY + y;
    const { height, solid, radius } = this.ground(wide, high);
    if ((height | 0) !== height || (radius | 0) !== radius) {
      throw new RangeError(`nav: height or radius of tile ${wide}, ${high} is not a whole 32-bit number`);
    }
    let extra = 0;
    if (this.extra !== undefined) {
      extra = this.extra(wide, high);
      if ((extra & 0xffff) !== extra) {
        throw new RangeError(`nav: extra of tile ${wide}, ${high} is not a whole number from 0 to 65535`);
      }
    }
    const index = this.tiles.length;
    if (index === this.slots.length) this.slots = larger(this.slots);
    this.table[slot] = index;
    this.slots[index] = slot;
    this.tiles.push({
      x,
      y,
      height: height + 0, // not -0
      solid: Boolean(solid),
      radius: Math.min(Math.max(radius, 0), MAX_THING_UNITS),
      extra,
      room: -1,
    });
    return index;
  }

  holds(slot, i) {
    return i < this.tiles.length && this.slots[i] === slot;
  }

  lookup(x, y) {
    let h = Math.imul(x, 0x9e3779b1) ^ Math.imul(y, 0x85ebca77);
    h ^= h >>> 15;
    for (const mask = this.table.length - 1; ; h++) {
      const slot = h & mask;
      const i = this.table[slot];
      if (!this.holds(slot, i) || (this.tiles[i].x === x && this.tiles[i].y === y)) return slot;
    }
  }

  grow() {
    this.table = new Int32Array(2 * this.table.length);
    this.slots.fill(-1);
    for (let i = 0; i < this.tiles.length; i++) {
      const slot = this.lookup(this.tiles[i].x, this.tiles[i].y);
      this.table[slot] = i;
      this.slots[i] = slot;
    }
  }

  roomAt(x, y) {
    const own = this.tiles[this.tileAt(x, y)];
    if (own.room >= 0) return own.room;
    const index = this.rooms.length;
    own.room = index;
    const { radius: body, climb } = this.finder;
    let solid = 0;
    let high = 0;
    let lowest = own.height;
    let highest = own.height;
    const circles = [];
    for (let k = 0; k < 9; k++) {
      const dx = (k % 3) - 1;
      const dy = Math.floor(k / 3) - 1;
      const t = this.tiles[this.tileAt(x + dx, y + dy)];
      if (t.solid) {
        solid |= 1 << k;
      } else {
        lowest = Math.min(lowest, t.height);
        highest = Math.max(highest, t.height);
        if (t.height - own.height > climb) high |= 1 << k;
      }
      if (t.radius > 0) {
        const keep = body + t.radius;
        const awayX = Math.abs(dx) * HALF;
        const awayY = Math.abs(dy) * HALF;
        if (awayX * awayX + awayY * awayY < keep * keep) {
          circles.push({ x: dx * UNIT + HALF, y: dy * UNIT + HALF, keep });
        }
      }
    }
    this.rooms.push({
      x,
      y,
      height: own.height,
      extra: own.extra,
      solid,
      high,
      circles,
      open: solid === 0 && high === 0 && circles.length === 0,
      steep: highest - lowest > climb,
      quarters: undefined,
    });
    const nodes = index * PER_ROOM;
    if (nodes === this.cost.length) {
      this.cost = larger(this.cost);
      this.parent = larger(this.parent);
      this.nodeX = larger(this.nodeX);
      this.nodeY = larger(this.nodeY);
      this.state = larger(this.state);
    }
    this.state.fill(UNSEEN, nodes, nodes + PER_ROOM);
    return index;
  }

  clearOf(mask, x, y) {
    const { radius } = this.finder;
    for (let k = 0; mask !== 0; k++, mask >>= 1) {
      if (mask & 1 && squareDistance(k, x, y) < radius * radius) return false;
    }
    return true;
  }

  free(x, y) {
    const r = this.rooms[this.roomAt(x >> 10, y >> 10)];
    if (r.open) return true;
    x &= UNIT - 1;
    y &= UNIT - 1;
    if (!this.clearOf(r.solid, x, y)) return false;
    for (const c of r.circles) {
      const dx = x - c.x;
      const dy = y - c.y;
      if (dx * dx + dy * dy < c.keep * c.keep) return false;
    }
    return true;
  }

  settled(x, y) {
    if (!this.free(x, y)) return false;
    return this.clearOf(this.rooms[this.roomAt(x >> 10, y >> 10)].high, x & (UNIT - 1), y & (UNIT - 1));
  }

  // The quarters of a room, each with its settled and its loose openings.
  shape(r) {
    r.quarters = [];
    for (let q = 0; q < 4; q++) {
      const x0 = (q & 1) * HALF;
      const y0 = (q >> 1) * HALF;
      const settled = this.shapeQuarter(r, x0, y0, r.solid | r.high);
      r.quarters.push([settled, r.high === 0 ? settled : this.shapeQuarter(r, x0, y0, r.solid)]);
    }
  }

  shapeQuarter(r, x0, y0, squares) {
    const x1 = x0 + HALF;
    const y1 = y0 + HALF;
    const low = [x0, y0, x0, y0];
    const high = [x1, y1, x1, y1];
    const cornersX = [x0, x1, x1, x0];
    const cornersY = [y0, y0, y1, y1];
    const joined = [0, 0, 0, 0];
    const join = (mask) => {
      for (let pass = 0; pass < 2; pass++) {
        for (let c = 0; c < 4; c++) if ((mask >> c) & 1) mask |= joined[c];
      }
      for (let c = 0; c < 4; c++) if ((mask >> c) & 1) joined[c] = mask;
    };

    const { radius } = this.finder;
    if ((squares >> 1) & 1 && y0 < radius) {
      low[EAST] = Math.max(low[EAST], radius);
      low[WEST] = Math.max(low[WEST], radius);
      low[NORTH] = x1 + 1;
      if (y1 < radius) low[SOUTH] = x1 + 1;
      join(y1 < radius ? 0b1111 : 0b0011);
    }
    if ((squares >> 7) & 1 && UNIT - y1 < radius) {
      high[EAST] = Math.min(high[EAST], UNIT - radius);
      high[WEST] = Math.min(high[WEST], UNIT - radius);
      low[SOUTH] = x1 + 1;
      if (UNIT - y0 < radius) low[NORTH] = x1 + 1;
      join(UNIT - y0 < radius ? 0b1111 : 0b1100);
    }
    if ((squares >> 3) & 1 && x0 < radius) {
      low[NORTH] = Math.max(low[NORTH], radius);
      low[SOUTH] = Math.max(low[SOUTH], radius);
      low[WEST] = y1 + 1;
      if (x1 < radius) low[EAST] = y1 + 1;
      join(x1 < radius ? 0b1111 : 0b1001);
    }
    if ((squares >> 5) & 1 && UNIT - x1 < radius) {
      high[NORTH] = Math.min(high[NORTH], UNIT - radius);
      high[SOUTH] = Math.min(high[SOUTH], UNIT - radius);
      low[EAST] = y1 + 1;
      if (UNIT - x0 < radius) low[WEST] = y1 + 1;
      join(UNIT - x0 < radius ? 0b1111 : 0b0110);
    }

    const circles = [];
    const masks = [];
    const add = (c) => {
      const keep = c.keep * c.keep;
      let mask = 0;
      for (let i = 0; i < 4; i++) {
        const dx = cornersX[i] - c.x;
        const dy = cornersY[i] - c.y;
        if (dx * dx + dy * dy < keep) mask |= 1 << i;
      }
      if (mask === 0) return;
      circles.push(c);
      masks.push(mask);
      join(mask);
      for (let side = 0; side < 4; side++) {
        const upright = side === EAST || side === WEST;
        const along = upright ? c.y : c.x;
        const across = upright ? cornersX[side] - c.x : cornersY[side] - c.y;
        const left = keep - across * across;
        if (left <= 0) continue;
        const reach = rootUp(left);
        if (along <= (upright ? y0 : x0)) low[side] = Math.max(low[side], along + reach);
        if (along >= (upright ? y1 : x1)) high[side] = Math.min(high[side], along - reach);
      }
    };
    if (squares & 1) add({ x: 0, y: 0, keep: radius });
    if ((squares >> 2) & 1) add({ x: UNIT, y: 0, keep: radius });
    if ((squares >> 6) & 1) add({ x: 0, y: UNIT, keep: radius });
    if ((squares >> 8) & 1) add({ x: UNIT, y: UNIT, keep: radius });
    for (const c of r.circles) add(c);

    for (let side = 0; side < 4; side++) {
      if (low[side] > high[side]) join((1 << side) | (1 << ((side + 1) % 4)));
    }
    for (let i = 0; i < circles.length; i++) {
      for (let j = 0; j < i; j++) {
        const a = circles[i];
        const b = circles[j];
        if (masks[i] & masks[j] || joined[firstBit(masks[i])] & masks[j]) continue;
        const dx = b.x - a.x;
        const dy = b.y - a.y;
        const square = dx * dx + dy * dy;
        if (square >= (a.keep + b.keep) * (a.keep + b.keep)) continue;
        const part = square + a.keep * a.keep - b.keep * b.keep;
        const x = 2 * square * a.x + dx * part;
        const y = 2 * square * a.y + dy * part;
        if (x >= 2 * square * x0 && x <= 2 * square * x1 && y >= 2 * square * y0 && y <= 2 * square * y1) {
          join(masks[i] | masks[j]);
        }
      }
    }

    let links = 0;
    const link = (i, j, apart) => {
      if (apart === 0 && low[i] <= high[i] && low[j] <= high[j]) links |= (1 << (4 * i + j)) | (1 << (4 * j + i));
    };
    for (let side = 0; side < 4; side++) {
      const corner = (side + 1) % 4;
      link(side, corner, joined[corner] & ~(1 << corner));
    }
    link(NORTH, SOUTH, (joined[1] | joined[2]) & 0b1001);
    link(EAST, WEST, (joined[2] | joined[3]) & 0b0011);
    return { low, high, links };
  }

  // The search: search.go.

  straightAhead() {
    const { from, to } = this;
    if (Math.abs((to.x >> 10) - (from.x >> 10)) + Math.abs((to.y >> 10) - (from.y >> 10)) > this.limit) return false;
    const { cost, clear } = this.trace(this.from, this.to);
    if (!clear || (this.extra !== undefined && cost > lengthBetween(this.from, this.to) * 100 + 100)) return false;
    this.path = [
      { ...this.from, node: -1, cost: 0 },
      { ...this.to, node: -1, cost: 0 },
    ];
    return this.follow(this.path) < 0;
  }

  placeBeside(around, clear) {
    const grain = 128;
    let best = around;
    let bestSquare = Infinity;
    for (let ring = 1; ring <= (2 * UNIT) / grain && ring * grain * ring * grain < bestSquare; ring++) {
      for (let y = -ring; y <= ring; y++) {
        const gap = y !== -ring && y !== ring ? 2 * ring : 1;
        for (let x = -ring; x <= ring; x += gap) {
          const p = { x: around.x + x * grain, y: around.y + y * grain };
          const square = squareBetween(p, around);
          if (square < bestSquare && this.free(p.x, p.y) && (!clear || (this.settled(p.x, p.y) && this.level(p, around)))) {
            best = p;
            bestSquare = square;
          }
        }
      }
    }
    return best;
  }

  guess(x, y) {
    const dx = Math.abs(x - this.target.x);
    const dy = Math.abs(y - this.target.y);
    return 100 * Math.max(dx, dy) + 42 * Math.min(dx, dy);
  }

  // Whether the entry (guess, cost, order) comes before the one at i.
  before(guess, cost, order, i) {
    if (guess !== this.guesses[i]) return guess < this.guesses[i];
    if (cost !== this.costs[i]) return cost > this.costs[i];
    return order < this.orders[i];
  }

  move(from, to) {
    this.guesses[to] = this.guesses[from];
    this.costs[to] = this.costs[from];
    this.orders[to] = this.orders[from];
    this.ids[to] = this.ids[from];
  }

  put(i, guess, cost, order, id) {
    this.guesses[i] = guess;
    this.costs[i] = cost;
    this.orders[i] = order;
    this.ids[i] = id;
  }

  push(guess, cost, id) {
    const order = ++this.order;
    if (this.queued === this.guesses.length) {
      this.guesses = larger(this.guesses);
      this.costs = larger(this.costs);
      this.orders = larger(this.orders);
      this.ids = larger(this.ids);
    }
    let i = this.queued++;
    while (i > 0) {
      const up = (i - 1) >> 1;
      if (!this.before(guess, cost, order, up)) break;
      this.move(up, i);
      i = up;
    }
    this.put(i, guess, cost, order, id);
  }

  // Takes the first entry out. Its cost and node are in popped.
  pop(popped) {
    popped.cost = this.costs[0];
    popped.id = this.ids[0];
    const last = --this.queued;
    if (last === 0) return;
    const guess = this.guesses[last];
    const cost = this.costs[last];
    const order = this.orders[last];
    const id = this.ids[last];
    let i = 0;
    for (;;) {
      let down = 2 * i + 1;
      if (down >= last) break;
      if (down + 1 < last && this.before(this.guesses[down + 1], this.costs[down + 1], this.orders[down + 1], down)) {
        down++;
      }
      if (this.before(guess, cost, order, down)) break;
      this.move(down, i);
      i = down;
    }
    this.put(i, guess, cost, order, id);
  }

  run() {
    const { state } = this;
    for (let id = this.rooms.length * PER_ROOM - 1; id >= 0; id--) if (state[id] !== BANNED) state[id] = UNSEEN;
    this.queued = 0;
    this.order = 0;
    this.goalCost = NO_COST;
    this.goalParent = 0;
    this.plant();
    const { target } = this;
    const offered = this.standable || target !== this.to;
    for (let i = 0; i < this.seeds.length; i++) {
      const seed = this.seeds[i];
      this.leave(-1 - i);
      if (this.direct && offered && this.canWalk(seed, target)) {
        const { extra } = this.tiles[this.tileAt(seed.x >> 10, seed.y >> 10)];
        this.offerGoal(-1 - i, seed.cost + lengthBetween(seed, target) * (100 + extra));
      }
    }
    const goalX = target.x >> 10;
    const goalY = target.y >> 10;
    const goalQuarter = quarterOf(target);
    const { foot } = this;
    const footX = foot.x >> 10;
    const footY = foot.y >> 10;
    const footQuarter = quarterOf(foot);
    const before = this.looked;
    let enough = Infinity;
    const popped = { cost: 0, id: 0 };
    while (this.queued > 0) {
      this.pop(popped);
      const { cost, id } = popped;
      if (id < 0) {
        if (cost === this.goalCost) return REACHED;
        continue;
      }
      if (this.state[id] !== SEEN || this.cost[id] !== cost) continue;
      if (this.looked >= this.limit) return LIMITED;
      if (this.looked >= enough) return NEAREST;
      this.looked++;
      this.state[id] = DONE;
      const rest = id % PER_ROOM;
      const r = this.rooms[(id - rest) / PER_ROOM];
      if (foot !== target && enough === Infinity && r.x === footX && r.y === footY && Math.floor(rest / PER_QUARTER) === footQuarter) {
        enough = this.looked + (this.looked - before) + 256;
      }
      if (offered && r.x === goalX && r.y === goalY && Math.floor(rest / PER_QUARTER) === goalQuarter) {
        const at = { x: this.nodeX[id], y: this.nodeY[id] };
        if (this.canWalk(at, target)) this.offerGoal(id, cost + lengthBetween(at, target) * (100 + r.extra));
      }
      this.expand(id);
    }
    return NEAREST;
  }

  offerGoal(parent, cost) {
    if (cost < this.goalCost) {
      this.goalCost = cost;
      this.goalParent = parent;
      this.push(cost, cost, -1);
    }
  }

  plant() {
    this.seeds = [{ ...this.from, node: -1, cost: 0 }];
    if (this.free(this.from.x, this.from.y)) return;
    for (const [dx, dy] of WAYS) {
      let at = this.from;
      for (let i = 0; i < (2 * UNIT) / PROBE_UNITS; i++) {
        const next = this.step(this.finder.probe, at, dx, dy);
        if (next.x === at.x && next.y === at.y) break;
        at = next;
        if (this.free(at.x, at.y)) {
          this.seeds.push({ ...at, node: -1, cost: lengthBetween(this.from, at) * 100 });
          break;
        }
      }
    }
  }

  leave(seed) {
    const from = this.seeds[-1 - seed];
    const index = this.roomAt(from.x >> 10, from.y >> 10);
    const r = this.rooms[index];
    if ((r.solid >> 4) & 1) return;
    const q = quarterOf(from);
    for (let side = 0; side < 4; side++) {
      for (let kind = 0; kind < KINDS; kind++) {
        const to = this.opening(r, q, side, kind, LOOSE);
        if (to !== undefined && this.canWalk(from, to)) {
          this.enter(index, q, side, kind, to, seed, from.cost + lengthBetween(from, to) * (100 + r.extra));
        }
      }
    }
  }

  opening(r, q, side, kind, body) {
    if (r.quarters === undefined && !r.open) this.shape(r);
    const x0 = (q & 1) * HALF;
    const y0 = (q >> 1) * HALF;
    const upright = side === EAST || side === WEST;
    let low = upright ? y0 : x0;
    let high = low + HALF;
    if (!r.open) {
      const quarter = r.quarters[q][kind === BRINK ? body : kind];
      low = quarter.low[side];
      high = quarter.high[side];
    }
    if (low > high) return undefined;
    let middle = (low + high) >> 1;
    if (kind === LOOSE) {
      if (r.high === 0) return undefined;
      const settled = r.quarters[q][SETTLED];
      if (low === settled.low[side] && high === settled.high[side]) return undefined;
    } else if (kind === BRINK) {
      if (!r.steep) return undefined;
      const x = (q & 1) * 2 - 1;
      const y = (q >> 1) * 2 - 1;
      if (upright ? (side === EAST) !== x > 0 : (side === SOUTH) !== y > 0) return undefined;
      const behind = this.tiles[upright ? this.tileAt(r.x + x, r.y) : this.tileAt(r.x, r.y + y)];
      const corner = 2 * (upright ? y0 : x0);
      const beyond = this.tiles[this.tileAt(r.x + x, r.y + y)];
      const { radius, climb } = this.finder;
      let near = radius - 1;
      if (body === LOOSE && behind.height - r.height > climb) {
        near = UNIT - radius;
      } else if (beyond.solid || beyond.height - behind.height <= climb) {
        return undefined;
      }
      if (Math.abs(middle - corner) <= near) return undefined;
      if (corner === 0) high = Math.min(high, near);
      else low = Math.max(low, UNIT - near);
      if (low > high) return undefined;
      middle = (low + high) >> 1;
    }
    const x = r.x * UNIT;
    const y = r.y * UNIT;
    if (side === NORTH) return { x: x + middle, y: y + y0 };
    if (side === SOUTH) return { x: x + middle, y: y + y0 + HALF };
    if (side === WEST) return { x: x + x0, y: y + middle };
    return { x: x + x0 + HALF, y: y + middle };
  }

  expand(id) {
    const rest = id % PER_ROOM;
    const index = (id - rest) / PER_ROOM;
    const q = Math.floor(rest / PER_QUARTER);
    const side = Math.floor(rest / KINDS) % 4;
    const r = this.rooms[index];
    if (r.quarters === undefined && !r.open) this.shape(r);
    const at = { x: this.nodeX[id], y: this.nodeY[id] };
    const cost = this.cost[id];
    const kind = r.high !== 0 && !this.clearOf(r.high, at.x - r.x * UNIT, at.y - r.y * UNIT) ? LOOSE : SETTLED;
    const links = r.open ? ALL_LINKS : r.quarters[q][kind].links;
    const weight = 100 + r.extra;
    for (let other = 0; other < 4; other++) {
      if (other === side || !((links >> (4 * side + other)) & 1)) continue;
      for (let k = 0; k < KINDS; k++) {
        if (k === LOOSE && kind === SETTLED) continue;
        const to = this.opening(r, q, other, k, kind);
        if (to === undefined || (kind === LOOSE && !this.staysOff(r, at, to))) continue;
        this.enter(index, q, other, k, to, id, cost + lengthBetween(at, to) * weight);
      }
    }
  }

  staysOff(r, from, to) {
    const x = r.x * UNIT;
    const y = r.y * UNIT;
    for (let k = 0, mask = r.high; mask !== 0; k++, mask >>= 1) {
      if (mask & 1 && this.clearOf(1 << k, from.x - x, from.y - y) && !this.clearOf(1 << k, to.x - x, to.y - y)) {
        return false;
      }
    }
    return true;
  }

  enter(index, q, side, kind, at, parent, cost) {
    const r = this.rooms[index];
    let { x, y } = r;
    if (side === NORTH && q < 2) y--;
    else if (side === SOUTH && q >= 2) y++;
    else if (side === WEST && (q & 1) === 0) x--;
    else if (side === EAST && (q & 1) === 1) x++;
    const behind = side === NORTH || side === SOUTH ? q ^ 2 : q ^ 1;
    let into = index;
    if (x !== r.x || y !== r.y) {
      const t = this.tiles[this.tileAt(x, y)];
      if (t.solid || (kind === SETTLED && t.height - r.height > this.finder.climb)) return;
      into = this.roomAt(x, y);
    }
    const id = nodeOf(into, behind, side ^ 2, kind);
    const state = this.state[id];
    if (state === DONE || state === BANNED || (state === SEEN && this.cost[id] <= cost)) return;
    if (r.high === 0 && this.rooms[into].high === 0) {
      const back = nodeOf(index, q, side, kind);
      if ((this.state[back] === SEEN || this.state[back] === DONE) && this.cost[back] <= cost) return;
    }
    this.cost[id] = cost;
    this.parent[id] = parent;
    this.nodeX[id] = at.x;
    this.nodeY[id] = at.y;
    this.state[id] = SEEN;
    this.push(cost + this.guess(at.x, at.y), cost, id);
  }

  canWalk(from, to) {
    if (Math.max(Math.abs(from.x - to.x), Math.abs(from.y - to.y)) > UNIT) return false;
    return this.trace(from, to).clear || this.probe(from, to);
  }

  probe(from, to, trail) {
    let at = from;
    let best = squareBetween(from, to);
    for (let left = PATIENCE / 4; ; ) {
      if (best <= (PROBE_UNITS / 2 + 2) * (PROBE_UNITS / 2 + 2)) return true;
      const way = direction(to.x - at.x, to.y - at.y);
      const next = this.step(this.finder.probe, at, way.x, way.y);
      if (next.x === at.x && next.y === at.y) return false;
      at = next;
      const square = squareBetween(at, to);
      if (square < best) {
        best = square;
        left = PATIENCE / 4;
      } else if (--left === 0) {
        return false;
      }
      trail?.push({ ...at, node: 0, cost: 0 });
    }
  }

  collect(last, end) {
    const path = [{ x: end.x, y: end.y, node: -1, cost: 0 }];
    while (last >= 0) {
      path.push({ x: this.nodeX[last], y: this.nodeY[last], node: last, cost: 0 });
      last = this.parent[last];
    }
    const seed = this.seeds[-1 - last];
    path.push({ x: seed.x, y: seed.y, node: -1, cost: 0 });
    if (seed.x !== this.from.x || seed.y !== this.from.y) path.push({ ...this.from, node: -1, cost: 0 });
    this.path = path.reverse();
  }

  approach(at, node) {
    const from = this.path.length;
    this.closer(at, this.path);
    for (let i = from; i < this.path.length; i++) this.path[i].node = node;
  }

  closer(at, trail) {
    for (let i = 0; i < (2 * UNIT) / PROBE_UNITS; i++) {
      if (at.x === this.to.x && at.y === this.to.y) break;
      const way = direction(this.to.x - at.x, this.to.y - at.y);
      const next = this.step(this.finder.probe, at, way.x, way.y);
      if (squareBetween(next, this.to) >= squareBetween(at, this.to) || squareBetween(next, at) < CREEP * CREEP) break;
      at = next;
      trail?.push({ ...at, node: 0, cost: 0 });
    }
    return at;
  }

  nearest() {
    let best = this.from;
    let bestSquare = Infinity;
    let last = -1;
    for (let i = 0; i < this.seeds.length; i++) {
      const square = squareBetween(this.seeds[i], this.to);
      if (square < bestSquare) {
        best = this.seeds[i];
        bestSquare = square;
        last = -1 - i;
      }
    }
    const nodes = this.rooms.length * PER_ROOM;
    for (let id = 0; id < nodes; id++) {
      if (this.state[id] !== DONE) continue;
      const dx = this.nodeX[id] - this.to.x;
      const dy = this.nodeY[id] - this.to.y;
      const square = dx * dx + dy * dy;
      if (square < bestSquare) {
        best = { x: this.nodeX[id], y: this.nodeY[id] };
        bestSquare = square;
        last = id;
      }
    }
    const near = [];
    for (let id = 0; id < nodes; id++) {
      if (this.state[id] !== DONE) continue;
      const square = this.quarterDistance(id);
      if (square >= bestSquare || (near.length === FEW && square >= this.quarterDistance(near[FEW - 1]))) continue;
      if (near.length < FEW) near.push(id);
      let i = near.length - 1;
      for (; i > 0 && square < this.quarterDistance(near[i - 1]); i--) near[i] = near[i - 1];
      near[i] = id;
    }
    bestSquare = squareBetween(this.closer(best), this.to);
    for (const id of near) {
      const at = { x: this.nodeX[id], y: this.nodeY[id] };
      const square = squareBetween(this.closer(at), this.to);
      if (square < bestSquare) {
        best = at;
        bestSquare = square;
        last = id;
      }
    }
    this.collect(last, best);
    this.approach(best, -1);
    return last;
  }

  quarterDistance(id) {
    const rest = id % PER_ROOM;
    const r = this.rooms[(id - rest) / PER_ROOM];
    const q = Math.floor(rest / PER_QUARTER);
    const x = r.x * UNIT + (q & 1) * HALF;
    const y = r.y * UNIT + (q >> 1) * HALF;
    const dx = this.to.x - Math.min(Math.max(this.to.x, x), x + HALF);
    const dy = this.to.y - Math.min(Math.max(this.to.y, y), y + HALF);
    return dx * dx + dy * dy;
  }

  ban(stuck, last) {
    for (; stuck < this.path.length; stuck++) {
      const { node } = this.path[stuck];
      if (node >= 0) {
        this.state[node] = BANNED;
        return true;
      }
    }
    if (last < 0) {
      this.direct = false;
      return false;
    }
    this.state[last] = BANNED;
    return true;
  }

  // Straightening and trying out: path.go.

  trace(from, to) {
    let x = from.x >> 10;
    let y = from.y >> 10;
    const endX = to.x >> 10;
    const endY = to.y >> 10;
    const dx = to.x - from.x;
    const dy = to.y - from.y;
    const length = Math.sqrt(dx * dx + dy * dy);
    let cost = 0;
    let clear = true;
    let at = 0;
    let px = from.x;
    let py = from.y;
    for (;;) {
      const r = this.rooms[this.roomAt(x, y)];
      let leave = 1;
      let qx = to.x;
      let qy = to.y;
      let nextX = x;
      let nextY = y;
      if (x !== endX || y !== endY) {
        const sideX = x < endX ? (x + 1) * UNIT : x * UNIT;
        const sideY = y < endY ? (y + 1) * UNIT : y * UNIT;
        const acrossX = x !== endX ? (sideX - from.x) / dx : 2;
        const acrossY = y !== endY ? (sideY - from.y) / dy : 2;
        if (acrossX <= acrossY) {
          leave = acrossX;
          qx = sideX;
          qy = from.y + acrossX * dy;
          nextX += x < endX ? 1 : -1;
        } else {
          leave = acrossY;
          qx = from.x + acrossY * dx;
          qy = sideY;
          nextY += y < endY ? 1 : -1;
        }
      }
      cost += Math.floor((leave - at) * length * (100 + r.extra) + 0.5);
      if (clear && !r.open) {
        const lowX = x * UNIT;
        const lowY = y * UNIT;
        clear = this.passes(r, px - lowX, py - lowY, qx - lowX, qy - lowY);
      }
      if (x === endX && y === endY) return { cost, clear };
      if (!clear && this.extra === undefined) return { cost, clear: false };
      at = leave;
      px = qx;
      py = qy;
      x = nextX;
      y = nextY;
    }
  }

  passes(r, px, py, qx, qy) {
    const keep = (this.finder.radius - SLACK) * (this.finder.radius - SLACK);
    for (let k = 0, mask = r.solid | r.high; mask !== 0; k++, mask >>= 1) {
      if (!(mask & 1)) continue;
      let start;
      let square;
      if (k === 4) return false;
      if (k === 1) {
        start = py * py;
        square = Math.min(py, qy);
      } else if (k === 3) {
        start = px * px;
        square = Math.min(px, qx);
      } else if (k === 5) {
        start = (UNIT - px) * (UNIT - px);
        square = UNIT - Math.max(px, qx);
      } else if (k === 7) {
        start = (UNIT - py) * (UNIT - py);
        square = UNIT - Math.max(py, qy);
      } else {
        const cx = k === 2 || k === 8 ? UNIT : 0;
        const cy = k >= 6 ? UNIT : 0;
        start = (cx - px) * (cx - px) + (cy - py) * (cy - py);
        square = lineDistance(cx, cy, px, py, qx, qy);
      }
      if (k % 2 !== 0) square *= square;
      if (square < keep && ((r.solid >> k) & 1 || start >= keep)) return false;
    }
    for (const c of r.circles) {
      const distance = c.keep - SLACK;
      if (lineDistance(c.x, c.y, px, py, qx, qy) < distance * distance) return false;
    }
    return true;
  }

  walkable() {
    const path = [this.path[0]];
    for (let i = 1; i < this.path.length; i++) {
      const p = this.path[i];
      if (!this.trace(this.path[i - 1], p).clear) {
        const from = path.length;
        this.probe(this.path[i - 1], p, path);
        for (let j = from; j < path.length; j++) path[j].node = p.node;
      }
      path.push(p);
    }
    this.path = path;
    this.addUp(path);
  }

  // Works out what the path costs up to each point.
  addUp(path) {
    path[0].cost = 0;
    for (let i = 1; i < path.length; i++) path[i].cost = path[i - 1].cost + this.trace(path[i - 1], path[i]).cost;
  }

  straighten() {
    let tight = this.pull(this.path);
    for (let round = 0; round < 2; round++) {
      this.tighten(tight);
      tight = this.pull(tight);
    }
    this.path = tight;
  }

  // The points are copied, because tighten moves them.
  pull(path) {
    const out = [{ ...path[0] }];
    const joins = (i, j) => {
      const { cost, clear } = this.trace(path[i], path[j]);
      return clear && (this.extra === undefined || cost <= path[j].cost - path[i].cost);
    };
    for (let i = 0; i < path.length - 1; ) {
      let best = i + 1;
      let wrong = path.length;
      for (let ahead = 2; i + ahead < path.length; ahead *= 2) {
        if (!joins(i, i + ahead)) {
          wrong = i + ahead;
          break;
        }
        best = i + ahead;
      }
      while (wrong - best > 1) {
        const middle = (best + wrong) >> 1;
        if (joins(i, middle)) best = middle;
        else wrong = middle;
      }
      out.push({ ...path[best] });
      i = best;
    }
    return out;
  }

  tighten(path) {
    for (let i = 1; i < path.length - 1; i++) {
      const before = path[i - 1];
      const here = { x: path[i].x, y: path[i].y };
      const after = path[i + 1];
      const dx = after.x - before.x;
      const dy = after.y - before.y;
      const square = dx * dx + dy * dy;
      if (square === 0) continue;
      let part = ((here.x - before.x) * dx + (here.y - before.y) * dy) / square;
      part = Math.min(Math.max(part, 0), 1);
      const moveX = before.x - here.x + part * dx;
      const moveY = before.y - here.y + part * dy;
      const legs = this.extra === undefined ? NO_COST : this.trace(before, here).cost + this.trace(here, after).cost;
      let good = 0;
      let size = 0.5;
      for (let round = 0; round < 6; round++) {
        const share = good + size;
        size /= 2;
        const to = { x: here.x + Math.floor(moveX * share + 0.5), y: here.y + Math.floor(moveY * share + 0.5) };
        if (!this.free(to.x, to.y)) continue;
        const one = this.trace(before, to);
        if (!one.clear) continue;
        const two = this.trace(to, after);
        if (two.clear && one.cost + two.cost <= legs) {
          good = share;
          path[i].x = to.x;
          path[i].y = to.y;
        }
      }
    }
    this.addUp(path);
  }

  follow(path) {
    let at = this.from;
    this.missed = false;
    for (let next = 1; next < path.length; next++) {
      const to = path[next];
      let best = Infinity;
      let left = PATIENCE;
      while (!this.within(at, to)) {
        if (this.walked >= this.budget || left === 0) {
          this.halt = at;
          return next;
        }
        const square = squareBetween(at, to);
        if (square < best) {
          best = square;
          left = PATIENCE;
        } else {
          left--;
        }
        this.walked++;
        const way = direction(to.x - at.x, to.y - at.y);
        at = this.step(this.finder.walker, at, way.x, way.y);
      }
    }
    this.halt = at;
    const last = path.length - 1;
    if (!this.isAt(at, path[last])) {
      this.missed = true;
      return last;
    }
    return -1;
  }
}

function larger(array) {
  const twice = new array.constructor(2 * array.length);
  twice.set(array);
  return twice;
}

function quarterOf(p) {
  return ((p.x >> 9) & 1) | (((p.y >> 9) & 1) << 1);
}

function nodeOf(room, quarter, side, kind) {
  return room * PER_ROOM + quarter * PER_QUARTER + side * KINDS + kind;
}

export class Finder {
  #finder;
  // The memory of the last search, to be used again.
  #search;

  constructor(body) {
    checkNumber(body.radius, "body radius", MIN_BODY_RADIUS, MAX_BODY_RADIUS);
    checkNumber(body.speed, "speed", MIN_SPEED, MAX_SPEED);
    checkWhole(body.maxClimb, "maxClimb", 0, MAX_CLIMB);
    const { radius, speed, maxClimb } = body;
    this.#finder = {
      walker: new Walker({ radius, speed, maxClimb }),
      probe: new Walker({ radius, speed: PROBE_UNITS / UNIT, maxClimb }),
      radius: units(radius),
      climb: maxClimb,
      reach: Math.floor((speed * UNIT) / 2) + 2,
    };
  }

  get reach() {
    return this.#finder.reach;
  }

  find(ground, query) {
    const { from, to, extra, limit = DEFAULT_LIMIT } = query;
    checkPosition(from, "from");
    checkPosition(to, "to");
    if (Math.max(Math.abs(to.x - from.x), Math.abs(to.y - from.y)) > MAX_DISTANCE * UNIT) {
      throw new RangeError("nav: goal too far away");
    }
    checkWhole(limit, "limit", 1, MAX_LIMIT);
    // A ground that itself asks for a path gets other memory.
    const search = this.#search ?? new Search();
    this.#search = undefined;
    const path = search.find(this.#finder, ground, { from, to, extra }, limit);
    this.#search = search;
    return path;
  }

  steer(points, next, at) {
    // The end of a path may be a little farther out than a start may be.
    checkWhole(at.x, "x of at", -2 * MAX_POSITION, 2 * MAX_POSITION);
    checkWhole(at.y, "y of at", -2 * MAX_POSITION, 2 * MAX_POSITION);
    const { reach } = this.#finder;
    for (; next < points.length; next++) {
      const x = points[next].x - at.x;
      const y = points[next].y - at.y;
      if (Math.max(Math.abs(x), Math.abs(y)) > reach || x * x + y * y > reach * reach) {
        return { ...direction(x, y), next };
      }
    }
    return { x: 0, y: 0, next };
  }
}
