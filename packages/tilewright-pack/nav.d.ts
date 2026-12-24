// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

import type { Body, Ground } from "./walk.js";

/** The lowest speed of a body, in tiles per step. */
export const MIN_SPEED: number;
/** The highest speed of a body, in tiles per step. */
export const MAX_SPEED: number;
/** How far a goal may be from the start along x and along y, in tiles. */
export const MAX_DISTANCE: number;
/** The limit of a search that names none. */
export const DEFAULT_LIMIT: number;
/** The largest limit. */
export const MAX_LIMIT: number;

/** One question for a path. */
export interface Query {
  /** Where the body is, in whole units, anywhere in its tile. */
  readonly from: { readonly x: number; readonly y: number };
  /** Where it should go, in whole units, anywhere in its tile. */
  readonly to: { readonly x: number; readonly y: number };
  /**
   * How unwelcome a tile is, in hundredths, a whole number from 0 to 65535:
   * with 50, a way through it counts as half as long again. 0 everywhere
   * without it.
   */
  readonly extra?: ((x: number, y: number) => number) | undefined;
  /**
   * The most work the search may do, from 1 to `MAX_LIMIT`: it looks at no
   * more than so many places, of which a tile has 12 or so, and tries out
   * paths with no more than so many steps. `DEFAULT_LIMIT` without it.
   */
  readonly limit?: number | undefined;
}

/** A place on a path. */
export interface PathPoint {
  /** In units on the plane. */
  readonly x: number;
  readonly y: number;
  /** The height of the ground there. */
  readonly z: number;
}

/** The answer to a query. */
export interface Path {
  /**
   * Where the path leads:
   *
   * - `"reached"`: to the goal.
   * - `"nearest"`: there is no way to the goal, or no body can be there. The
   *   path leads to the nearest place that can be reached. Also if the steps
   *   of the body would carry it past the goal and down a ledge: then the path
   *   ends within a step of the goal.
   * - `"limited"`: the search met its limit before it found the goal. The path
   *   leads to the nearest place found until then, and the goal may or may not
   *   be within reach.
   */
  readonly outcome: "reached" | "nearest" | "limited";
  /**
   * The places to walk to, one after the other, without the start. Empty when
   * the body is already where the path ends.
   */
  readonly points: readonly PathPoint[];
  /** What the search did of its limit. */
  readonly work: number;
}

/** Where to go next. */
export interface Steering {
  /** The direction of the next step, for `Walker.step`: from -127 to 127. */
  readonly x: number;
  readonly y: number;
  /** The index of the point the body is going to, for the next call. */
  readonly next: number;
}

/**
 * Finds paths for bodies of one kind. It keeps the memory of its largest
 * search, to use it again.
 */
export class Finder {
  /**
   * The body is the one its `Walker` has. Throws a `RangeError` for one
   * outside the bounds; its speed is from `MIN_SPEED` to `MAX_SPEED`.
   */
  constructor(body: Body);

  /**
   * How near a body comes to each point of a path, in units: half a step,
   * because every step is equally long.
   */
  readonly reach: number;

  /**
   * Finds a way over the ground. Following its points with `steer`, a body that
   * starts at `query.from` gets to the end of the path: `find` has walked it.
   *
   * The ground, and `query.extra`, must give the same answers until `find`
   * returns. The same input gives the same path.
   *
   * Throws a `RangeError` for a position, limit, height, radius or extra that
   * is not a whole number in range, and for a goal too far away.
   */
  find(ground: Ground, query: Query): Path;

  /**
   * The direction of the next step of a body that follows the points of a path.
   * `next` is the index of the point the body is going to, 0 at first. At the
   * end of the path it is `points.length`, and the direction (0, 0).
   *
   * A body that is held up, by a door that closed or by another body, does not
   * get on. The caller notices, and asks for another path.
   */
  steer(
    points: readonly { readonly x: number; readonly y: number }[],
    next: number,
    at: { readonly x: number; readonly y: number },
  ): Steering;
}
