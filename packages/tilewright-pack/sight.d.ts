// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/** One tile is this many units long. Every position is a whole number of units. */
export const UNITS_PER_TILE: 1024;

/** The longest line along x and along y, in tiles. A longer one is never clear. */
export const MAX_TILES: number;
/** The largest difference of layers. A line across more is never clear. */
export const MAX_LAYERS: number;

/** A position on a layer of a plane. */
export interface SightPoint {
  /** A whole 32-bit number. */
  readonly layer: number;
  /** In units on the plane, as `walk` has them: a safe integer. */
  readonly x: number;
  readonly y: number;
}

/**
 * What a line of sight meets on one plane. The answers must not change during
 * a call.
 */
export interface SightGrid {
  /** Whether the tile stops sight: a wall or a closed door. */
  opaque(layer: number, x: number, y: number): boolean;
  /** Whether the tile has ground, which hides the layer below it. */
  ground(layer: number, x: number, y: number): boolean;
}

/**
 * The middle of a tile. Throws a `RangeError` for a layer or tile that is not a
 * whole number in range: 32 bits for the layer, less than 2^43 either way for
 * the tile.
 */
export function center(layer: number, x: number, y: number): SightPoint;

/**
 * Whether the straight line between two points of a plane is free. It is the
 * same both ways. The tiles the two points are in never count as opaque. The
 * grid is asked only about tiles that the line meets.
 *
 * Throws a `RangeError` for a point that is not whole numbers in range.
 */
export function isClear(grid: SightGrid, a: SightPoint, b: SightPoint): boolean;
