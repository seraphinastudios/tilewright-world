// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/** One tile is this many units long. Every position is a whole number of units. */
export const UNITS_PER_TILE: 1024;

/** The smallest radius of a body, in tiles. */
export const MIN_BODY_RADIUS: number;
/** The largest radius of a body, in tiles. */
export const MAX_BODY_RADIUS: number;
/** The most tiles a body may move in one step. */
export const MAX_SPEED: number;
/** The largest radius of a round thing, in tiles. */
export const MAX_THING_RADIUS: number;

/** A length in tiles as the nearest whole number of units. */
export function units(tiles: number): number;

/** A tile of the plane. */
export interface TileXY {
  readonly x: number;
  readonly y: number;
}

/**
 * The tile that holds a position. Tile (10, 5) holds x from 10 up to but not
 * including 11 tiles, and y from 5 up to 6.
 */
export function tileOf(position: { readonly x: number; readonly y: number }): TileXY;

/** What the rule needs to know about one tile, for the body that is moving. */
export interface WalkTile {
  /** The height of the ground, a 32-bit whole number. It counts for solid tiles too. */
  readonly height: number;
  /**
   * The tile blocks as a whole: a wall, blocked ground, a closed door, or no
   * ground at all.
   */
  readonly solid: boolean;
  /**
   * The radius in whole units of the round thing in the middle of the tile,
   * such as a tree, or 0 without one. Of several things the largest counts,
   * and at most `units(MAX_THING_RADIUS)` of it.
   */
  readonly radius: number;
}

/**
 * Supplies what blocks, on one level of one plane. A step asks for the tiles
 * around the body. The answer may depend on who is moving, as for a door that
 * opens for some, but must not change during a step.
 */
export type Ground = (x: number, y: number) => WalkTile;

/** The size and the abilities of what moves. */
export interface Body {
  /**
   * In tiles, from `MIN_BODY_RADIUS` to `MAX_BODY_RADIUS`. It is rounded to
   * whole units.
   */
  readonly radius: number;
  /** In tiles per step, more than 0 and at most `MAX_SPEED`. */
  readonly speed: number;
  /**
   * How much higher than the ground under the body's centre the ground of a
   * tile may be without blocking like a wall. Any drop is allowed.
   */
  readonly maxClimb: number;
}

/** Where a body is after a step. */
export interface Step {
  /** The body's centre, in units on the plane. */
  readonly x: number;
  readonly y: number;
  /** The height of the ground there. */
  readonly z: number;
  /**
   * The tiles whose wall, high ground or round thing was in the way, each
   * once, in the order the body met them.
   */
  readonly touched: readonly TileXY[];
}

/** Moves bodies of one kind. It holds no state between steps. */
export class Walker {
  /** Throws a `RangeError` for a body outside the bounds. */
  constructor(body: Body);

  /**
   * Moves a body from a position by one step in a direction, given as two
   * whole numbers. Only the direction counts, not its length: every step is
   * as long as the body's speed says. Without a direction, `(0, 0)`, the body
   * stays, and only `z` is set.
   *
   * A step never brings the body nearer to anything than its radius. A body
   * that already is nearer, because a door closed on it, can move away and
   * along, but not nearer. One that stepped down from ground that is too high
   * to step on can step back until it has left that ground completely.
   *
   * Throws a `RangeError` for a position, direction, height or radius that is
   * not a whole number in range.
   */
  step(
    ground: Ground,
    from: { readonly x: number; readonly y: number },
    directionX: number,
    directionY: number,
  ): Step;
}
