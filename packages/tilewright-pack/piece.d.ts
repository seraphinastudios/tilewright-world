// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/** A field's value. */
export type PieceValue = boolean | number | string;

/** What a cell of ground or a thing is like. Equal ones are stored once. */
export interface PieceLook {
  /** The word the game's rules give it, or "". */
  tag: string;
  /** Its render layer in the game's profile, or "" when it has none. */
  layer: string;
  subLayer: number;
  /** What it blocks: nothing, its whole tile, or a circle in the middle. */
  body: "none" | "square" | "round";
  /** It stops sight. */
  opaque: boolean;
  /** It covers what is below it. */
  roof: boolean;
  /** It is drawn only for a viewer on its layer. */
  ownLayerOnly: boolean;
  /** The fields that the game's rules send, by their paths. */
  fields: Map<string, PieceValue>;
}

/** A thing on a tile. */
export interface PieceThing {
  /** y * chunkSize + x. */
  tile: number;
  /** An index into looks. */
  look: number;
  /** The height above the tile's ground. */
  z: number;
}

/** One chunk as players may see it. Grids are row by row, y then x. */
export interface Piece {
  chunkSize: number;
  /** The fields of the zones it has. */
  zones: Map<string, PieceValue>[];
  looks: PieceLook[];
  /** For each ground layer, each tile's index into looks plus one, or 0. */
  ground: Uint32Array[];
  /** The height of each tile's ground. */
  heights: Int32Array;
  /** Each tile's index into zones plus one, or 0. */
  zoneGrid: Uint32Array;
  /** Ordered by tile, and on one tile as the pack orders them. */
  things: PieceThing[];
}

/** The data is not a piece that this version reads. */
export class PieceError extends Error {
  constructor(message: string);
}

/** Reads a piece's data. Throws a PieceError if it is not valid. */
export function decodePiece(data: Uint8Array): Piece;

/**
 * The name of a piece's data: the first 16 bytes of its SHA-256 in lowercase
 * hex. Compare it with the name you asked for. Browsers offer it to pages
 * from https and localhost only.
 */
export function pieceName(data: Uint8Array): Promise<string>;
