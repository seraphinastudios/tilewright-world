// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The reference rule for the profile's movement limits
//! (`docs/spec/FORMAT.md` section 5.1): which side edges of a layer are
//! steps, blocked climbs or falls, so that every analysis tool judges them
//! alike.

use crate::{Chunk, Movement, Plane, Profile};
use std::{collections::btree_map, iter::FusedIterator};

/// How one direction of an edge is judged (`docs/spec/FORMAT.md`
/// section 5.1).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Move {
    /// Level, or a climb or drop of at most `max_step`.
    Step,
    /// A climb of more than `max_step`.
    Blocked,
    /// A drop of more than `max_step`, one way only, counting this many
    /// falls: `ceil(|d| / fall_unit)`, at least 1.
    Fall(u32),
}

impl Movement {
    /// Judges a move from a tile of height `from` to a side neighbour of
    /// height `to` on the same plane and layer.
    ///
    /// The arithmetic is exact and cannot overflow: the difference of two
    /// 32-bit heights always fits a `u32`, as does the count of falls. A
    /// `fall_unit` of 0, which no profile holds, counts as 1.
    ///
    /// ```
    /// use tilewright_source::{Move, Movement};
    ///
    /// let movement = Movement { max_step: 12, fall_unit: 50 };
    /// assert_eq!(movement.step(0, 12), Move::Step);
    /// assert_eq!(movement.step(0, 13), Move::Blocked);
    /// assert_eq!(movement.step(120, 0), Move::Fall(3));
    /// ```
    #[must_use]
    pub fn step(self, from: i32, to: i32) -> Move {
        let difference = i64::from(to) - i64::from(from);
        // At most 2^32 - 1, so the conversion never saturates.
        let size = u32::try_from(difference.unsigned_abs()).unwrap_or(u32::MAX);
        if size <= self.max_step {
            Move::Step
        } else if difference > 0 {
            Move::Blocked
        } else {
            let unit = self.fall_unit.max(1);
            Move::Fall(size / unit + u32::from(size % unit != 0))
        }
    }

    /// Every judged side edge of `layer` in `plane`, each once: see
    /// [`Edges`].
    #[must_use]
    pub fn edges(self, plane: &Plane, layer: i32) -> Edges<'_> {
        Edges::new(Some(self), plane, layer)
    }
}

impl Profile {
    /// Every judged side edge of `layer` in `plane` under the profile's
    /// `movement`, or none when the profile has no `movement`: see
    /// [`Edges`].
    #[must_use]
    pub fn movement_edges<'p>(&self, plane: &'p Plane, layer: i32) -> Edges<'p> {
        Edges::new(self.movement, plane, layer)
    }
}

impl Chunk {
    /// Whether the chunk holds content: an object, or a terrain grid that
    /// is not empty (a ground or zone cell set, or a height other than 0).
    /// A chunk without content is what `docs/spec/TRANSACTIONS.md`
    /// section 4 deletes, and the movement rule treats it as missing.
    #[must_use]
    pub fn has_content(&self) -> bool {
        !self.objects.is_empty()
            || self.heights.iter().any(|height| *height != 0)
            || self
                .ground
                .iter()
                .chain([&self.zones])
                .any(|grid| grid.cells.iter().any(|cell| *cell != 0))
    }
}

/// One judged side edge, between tile `a` and its neighbour `b` one tile
/// further along x or along y.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Edge {
    /// Tile `a`, in plane coordinates.
    pub a: [i64; 2],
    /// Tile `b`: `a` plus one on x, or plus one on y.
    pub b: [i64; 2],
    /// The stored heights of `a` and `b`.
    pub heights: [i32; 2],
    /// The move from `a` to `b`.
    pub a_to_b: Move,
    /// The move from `b` to `a`.
    pub b_to_a: Move,
}

/// The judged side edges of one layer of a plane
/// (`docs/spec/FORMAT.md` section 5.1), from [`Movement::edges`] or
/// [`Profile::movement_edges`].
///
/// Each edge between two tiles of chunks with content
/// ([`Chunk::has_content`]) on the layer comes once; an edge with a tile in
/// a missing or empty chunk is not judged, and without `movement` no edge
/// is. Edges come chunk by chunk in [`Plane::chunks`] order, then by tile,
/// rows from the lowest y, each tile's edge along x before its edge along
/// y; the order is not part of the rule. A chunk whose tiles would fall
/// outside 64-bit coordinates, or whose tiles would not fit a `usize`,
/// which no loaded plane holds, counts as missing.
#[derive(Clone, Debug)]
pub struct Edges<'p> {
    movement: Option<Movement>,
    plane: &'p Plane,
    layer: i32,
    chunks: btree_map::Range<'p, (i32, i64, i64), Chunk>,
    current: Option<Current<'p>>,
}

/// The chunk [`Edges`] is walking, with its neighbours along x and y.
#[derive(Clone, Debug)]
struct Current<'p> {
    chunk: &'p Chunk,
    origin: [i64; 2],
    along_x: Option<&'p Chunk>,
    along_y: Option<&'p Chunk>,
    /// The next tile and direction: tile `next / 2`, along x when even.
    next: usize,
    /// Where `next` ends: two directions for each tile of the chunk.
    end: usize,
}

impl<'p> Edges<'p> {
    fn new(movement: Option<Movement>, plane: &'p Plane, layer: i32) -> Self {
        Self {
            movement,
            plane,
            layer,
            chunks: plane
                .chunks
                .range((layer, i64::MIN, i64::MIN)..=(layer, i64::MAX, i64::MAX)),
            current: None,
        }
    }

    /// A chunk with content on the layer, or `None`.
    fn content(&self, cx: Option<i64>, cy: Option<i64>) -> Option<&'p Chunk> {
        let plane: &'p Plane = self.plane;
        plane
            .chunks
            .get(&(self.layer, cx?, cy?))
            .filter(|chunk| chunk.has_content())
    }

    /// The first tile of chunk `(cx, cy)`, if all its tiles have 64-bit
    /// coordinates.
    fn origin(&self, cx: i64, cy: i64) -> Option<[i64; 2]> {
        let size = i64::from(self.plane.chunk_size);
        let last = size.checked_sub(1)?;
        let origin = [cx.checked_mul(size)?, cy.checked_mul(size)?];
        origin[0].checked_add(last)?;
        origin[1].checked_add(last)?;
        Some(origin)
    }
}

fn height(chunk: &Chunk, index: usize) -> i32 {
    chunk.heights.get(index).copied().unwrap_or(0)
}

impl Iterator for Edges<'_> {
    type Item = Edge;

    fn next(&mut self) -> Option<Edge> {
        let movement = self.movement?;
        let size = usize::from(self.plane.chunk_size);
        loop {
            let Some(current) = &mut self.current else {
                let (&(_, cx, cy), chunk) = self.chunks.next()?;
                if !chunk.has_content() {
                    continue;
                }
                let Some(origin) = self.origin(cx, cy) else {
                    continue;
                };
                // Only a hand-built plane's chunk size could overflow a
                // 32-bit `usize`; such a chunk counts as missing.
                let Some(end) = size
                    .checked_mul(size)
                    .and_then(|tiles| tiles.checked_mul(2))
                else {
                    continue;
                };
                let next_x = cx
                    .checked_add(1)
                    .filter(|next| self.origin(*next, cy).is_some());
                let next_y = cy
                    .checked_add(1)
                    .filter(|next| self.origin(cx, *next).is_some());
                self.current = Some(Current {
                    chunk,
                    origin,
                    along_x: self.content(next_x, Some(cy)),
                    along_y: self.content(Some(cx), next_y),
                    next: 0,
                    end,
                });
                continue;
            };
            if current.next >= current.end {
                self.current = None;
                continue;
            }
            let tile = current.next / 2;
            let along_x = current.next % 2 == 0;
            current.next += 1;
            let (x, y) = (tile % size, tile / size);
            let neighbour = if along_x {
                if x + 1 < size {
                    Some((current.chunk, tile + 1))
                } else {
                    current.along_x.map(|chunk| (chunk, y * size))
                }
            } else if y + 1 < size {
                Some((current.chunk, tile + size))
            } else {
                current.along_y.map(|chunk| (chunk, x))
            };
            let Some((chunk, index)) = neighbour else {
                continue;
            };
            // Local coordinates are below `chunk_size`, and the origin
            // check keeps the chunk's last tile and its successor in range
            // for the neighbouring chunk that exists.
            let a = [
                current.origin[0] + i64::try_from(x).unwrap_or(0),
                current.origin[1] + i64::try_from(y).unwrap_or(0),
            ];
            let b = if along_x {
                [a[0] + 1, a[1]]
            } else {
                [a[0], a[1] + 1]
            };
            let heights = [height(current.chunk, tile), height(chunk, index)];
            return Some(Edge {
                a,
                b,
                heights,
                a_to_b: movement.step(heights[0], heights[1]),
                b_to_a: movement.step(heights[1], heights[0]),
            });
        }
    }
}

impl FusedIterator for Edges<'_> {}

#[cfg(test)]
mod tests;
