// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Package sight says whether one point of a tile world can be seen from
// another: a straight line between them, through a grid of tiles on stacked
// layers, that no opaque tile and no ground between two layers interrupts.
//
// The rule:
//
//   - The line runs from point to point, not from tile to tile. An opaque
//     tile is a full square on its layer, and it interrupts a line that runs
//     through it.
//   - The tiles the two points are in never count as opaque, so whoever
//     stands in a doorway, and a lever on a wall, can be seen.
//   - Where the line meets only the edge or the corner between tiles, it may
//     pass through any of the tiles that touch there. It touches the corner
//     of one opaque tile without being interrupted, but does not slip
//     through between two that meet at a corner. A point that lies exactly
//     on an edge or corner is seen from every tile that touches it there:
//     the line only has to reach it.
//   - Between two layers the line rises evenly, and changes layer halfway
//     between one and the next: with one layer of difference in the middle
//     of the line, with two after a quarter and three quarters. Where it
//     changes, the higher layer must have no ground.
//
// The rule is the same both ways: whoever sees someone is seen by them. It
// is computed in whole numbers, so it gives the same answer on every
// processor.
//
// The browser module @seraphinastudios/tilewright-pack/sight is its twin and
// gives the same answers. docs/SIGHT.md describes both, and both run the test
// cases in fixtures/sight.
package sight

import "math/bits"

// Positions are whole numbers of 1/Unit of a tile. Tile x covers the
// positions from x*Unit up to, but not including, (x+1)*Unit.
const (
	unitBits = 10
	// Unit is the number of positions along one side of a tile.
	Unit = 1 << unitBits
)

// Limits of a line. A longer one is never clear, so that no input can make
// a check slow or overflow. A game's range of sight is far shorter, and
// the caller checks it first.
const (
	// MaxTiles is the longest line along x and along y, in tiles.
	MaxTiles = 1024
	// MaxLayers is the largest difference of layers.
	MaxLayers = 1024
)

const maxSpan = MaxTiles * Unit

// Point is a position on a layer of a plane, in 1/Unit of a tile.
type Point struct {
	Layer int32
	X, Y  int64
}

// Center is the middle of a tile. The tile must be one a plane can have
// (within ±(2^53-1)).
func Center(layer int32, x, y int64) Point {
	return Point{Layer: layer, X: x*Unit + Unit/2, Y: y*Unit + Unit/2}
}

// Grid is what a line of sight meets on one plane.
type Grid interface {
	// Opaque reports whether the tile stops sight: a wall or a closed door.
	Opaque(layer int32, x, y int64) bool
	// Ground reports whether the tile has ground, which hides the layer
	// below it.
	Ground(layer int32, x, y int64) bool
}

// Clear reports whether the line between two points of a plane is free. It
// asks grid only about tiles that the line meets.
func Clear(grid Grid, a, b Point) bool {
	dx, okX := span(a.X, b.X)
	dy, okY := span(a.Y, b.Y)
	layers := int64(b.Layer) - int64(a.Layer)
	if !okX || !okY || layers < -MaxLayers || layers > MaxLayers {
		return false
	}
	l := line{
		grid: grid, a: a, b: b,
		x: newAxis(a.X, dx), y: newAxis(a.Y, dy),
		layer: a.Layer, step: int32(sign(layers)),
		layers: abs(layers),
	}
	return l.clear()
}

// span is to-from, and whether it is within the limit.
func span(from, to int64) (int64, bool) {
	if from <= to {
		d := uint64(to) - uint64(from)
		return int64(d), d <= maxSpan
	}
	d := uint64(from) - uint64(to)
	return -int64(d), d <= maxSpan
}

func sign(v int64) int64 {
	switch {
	case v < 0:
		return -1
	case v > 0:
		return 1
	}
	return 0
}

func abs(v int64) int64 {
	if v < 0 {
		return -v
	}
	return v
}

// axis is the line's way through the columns (or rows) of tiles.
type axis struct {
	// tile is the one the line is in, or, when it runs along an edge, the
	// one after that edge; the other is tile-1.
	tile int64
	// edge: the line runs along the edge between two columns.
	edge bool
	step int64
	// length is how far the line goes, and next how far it has gone when
	// it meets the next edge.
	length, next int64
}

func newAxis(from, delta int64) axis {
	tile, inside := from>>unitBits, from&(Unit-1)
	v := axis{tile: tile, step: sign(delta), length: abs(delta)}
	switch {
	case delta > 0:
		v.next = Unit - inside
	case delta < 0 && inside > 0:
		v.next = inside
	case delta < 0:
		// It starts on an edge and leaves the tile after it at once.
		v.tile, v.next = tile-1, Unit
	default:
		v.edge = inside == 0
	}
	return v
}

// ahead reports whether the line meets another edge before its end. An edge
// exactly at the end is not crossed.
func (v *axis) ahead() bool { return v.next < v.length }

type line struct {
	grid  Grid
	a, b  Point
	x, y  axis
	layer int32
	step  int32
	// layers is how many times the line changes layer, and changed how
	// often it has. Change k is at (2k+1)/(2*layers) of the line.
	layers, changed int64
}

// open reports whether the line may be in a tile.
func (l *line) open(layer int32, x, y int64) bool {
	if layer == l.a.Layer && x == l.a.X>>unitBits && y == l.a.Y>>unitBits ||
		layer == l.b.Layer && x == l.b.X>>unitBits && y == l.b.Y>>unitBits {
		return true
	}
	return !l.grid.Opaque(layer, x, y)
}

// The line meets edges, corners and changes of layer one after another. Of
// several at the same place it may take one first or the other, as long as
// every tile on the way is open.
const (
	crossX = 1 << iota
	crossY
	crossLayer
)

func (l *line) clear() bool {
	// Along an edge the line is in the tiles on both sides of it, and
	// passes while it can stay in one or change to the other. A line can
	// run along an edge on one axis only, or stand on a corner on both.
	sides := [4][2]int64{}
	count := 1
	if l.x.edge {
		sides[1][0] = -1
		count = 2
	}
	if l.y.edge {
		for i := range count {
			sides[count+i] = [2]int64{sides[i][0], -1}
		}
		count *= 2
	}
	var reached [4]bool
	free := false
	for i := range count {
		reached[i] = l.open(l.layer, l.x.tile+sides[i][0], l.y.tile+sides[i][1])
		free = free || reached[i]
	}
	if !free {
		return false
	}
	for {
		event := l.nextEvent()
		if event == 0 {
			return true
		}
		// Along an edge, one side that is open before and after the event
		// is enough. The line may then be on every open side of the edge
		// again.
		free = false
		for i := range count {
			if reached[i] && l.pass(event, sides[i]) {
				free = true
			}
		}
		if !free {
			return false
		}
		l.advance(event)
		if count > 1 {
			for i := range count {
				reached[i] = l.open(l.layer, l.x.tile+sides[i][0], l.y.tile+sides[i][1])
			}
		}
	}
}

// nextEvent is what the line meets next, or 0 at its end.
func (l *line) nextEvent() int {
	event := 0
	// The place of the event found so far, as a fraction of the line.
	var at, of int64
	consider := func(kind int, n, d int64) {
		switch c := n*of - at*d; {
		case event == 0 || c < 0:
			event, at, of = kind, n, d
		case c == 0:
			event |= kind
		}
	}
	if l.x.ahead() {
		consider(crossX, l.x.next, l.x.length)
	}
	if l.y.ahead() {
		consider(crossY, l.y.next, l.y.length)
	}
	if l.changed < l.layers {
		consider(crossLayer, 2*l.changed+1, 2*l.layers)
	}
	return event
}

// pass reports whether the line gets past an event, on one side of the edge
// it may run along: whether there is a way from the tile before to the one
// after it that changes column, row and layer once each, in any order, and
// leads through open tiles only.
func (l *line) pass(event int, side [2]int64) bool {
	x, y := l.x.tile+side[0], l.y.tile+side[1]
	if bits.OnesCount(uint(event)) == 1 {
		return l.enter(event, event, x, y)
	}
	var reached [8]bool
	reached[0] = true
	for to := 1; to <= event; to++ {
		if to&^event != 0 {
			continue
		}
		for _, last := range [3]int{crossX, crossY, crossLayer} {
			if to&last != 0 && reached[to&^last] && l.enter(to, last, x, y) {
				reached[to] = true
				break
			}
		}
	}
	return reached[event]
}

// enter reports whether the line can take the last of the steps in done, all
// starting from tile x, y of the layer it is on.
func (l *line) enter(done, last int, x, y int64) bool {
	layer := l.layer
	if done&crossX != 0 {
		x += l.x.step
	}
	if done&crossY != 0 {
		y += l.y.step
	}
	if done&crossLayer != 0 {
		layer += l.step
	}
	if last == crossLayer && l.grid.Ground(max(layer, layer-l.step), x, y) {
		return false
	}
	return l.open(layer, x, y)
}

func (l *line) advance(event int) {
	if event&crossX != 0 {
		l.x.tile += l.x.step
		l.x.next += Unit
	}
	if event&crossY != 0 {
		l.y.tile += l.y.step
		l.y.next += Unit
	}
	if event&crossLayer != 0 {
		l.layer += l.step
		l.changed++
	}
}
