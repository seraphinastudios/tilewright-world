// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

package walk

import (
	"errors"
	"math"
)

// One tile is UnitsPerTile units long. Every position is a whole number of
// units.
const UnitsPerTile = 1024

// Bounds of a Body and of a Tile's Radius, in tiles.
const (
	MinBodyRadius  = 1.0 / 16
	MaxBodyRadius  = 0.9
	MaxSpeed       = 8.0
	MaxThingRadius = 0.5
)

const (
	// The longest stretch moved at once, in units. It is shorter than the
	// smallest radius, so no stretch reaches across a wall, and what it may
	// cut off a corner is less than one unit.
	maxStretch = 32
	// How often a stretch is pushed out of what it runs into before it is
	// given up.
	maxPushes = 8

	maxThingUnits = MaxThingRadius * UnitsPerTile

	// A need that every place meets: less than any rank.
	noNeed = -(1 << 40)
)

// Units converts a length in tiles, such as the radius of a thing, to the
// nearest whole number of units. The length must be less than 2^20 tiles.
func Units(tiles float64) int32 {
	return int32(round(float64(tiles * UnitsPerTile)))
}

// Position is where the centre of a body is: X and Y in units on the plane,
// and Z, the height of the ground there, in the world's height units. X and Y
// are from -2^52 to 2^52, which JavaScript holds exactly too.
type Position struct {
	X, Y int64
	Z    int32
}

// Tile returns the tile that holds the position. Tile (10, 5) holds x from
// 10 up to but not including 11 tiles, and y from 5 up to 6.
func (p Position) Tile() TileXY {
	return TileXY{X: p.X >> 10, Y: p.Y >> 10}
}

// TileXY names a tile of the plane.
type TileXY struct {
	X, Y int64
}

// Tile is what the rule needs to know about one tile, for the body that is
// moving.
type Tile struct {
	// Height is the height of the ground. It counts for solid tiles too.
	Height int32
	// Solid says that the tile blocks as a whole: a wall, blocked ground, a
	// closed door, or no ground at all.
	Solid bool
	// Radius is the radius in units of the round thing in the middle of the
	// tile, such as a tree, or 0 without one. Of several things the largest
	// counts, and at most Units(MaxThingRadius) of it.
	Radius int32
}

// Ground supplies what blocks, on one level of one plane. A step asks for
// the tiles around the body. The answer may depend on who is moving, as for
// a door that opens for some, but must not change during a step.
type Ground interface {
	WalkTile(x, y int64) Tile
}

// Body is the size and the abilities of what moves.
type Body struct {
	// Radius is in tiles, from MinBodyRadius to MaxBodyRadius. It is rounded
	// to whole units.
	Radius float64
	// Speed is in tiles per step, more than 0 and at most MaxSpeed.
	Speed float64
	// MaxClimb is how much higher than the ground under the body's centre
	// the ground of a tile may be without blocking like a wall. Any drop is
	// allowed.
	MaxClimb uint32
}

// Walker moves bodies of one kind. It holds no state between steps and may
// be used from several goroutines.
type Walker struct {
	radius int64
	speed  float64 // units per step
	climb  int64
}

// New checks a body and returns its Walker.
func New(body Body) (Walker, error) {
	if !(body.Radius >= MinBodyRadius && body.Radius <= MaxBodyRadius) {
		return Walker{}, errors.New("walk: body radius out of range")
	}
	if !(body.Speed > 0 && body.Speed <= MaxSpeed) {
		return Walker{}, errors.New("walk: speed out of range")
	}
	return Walker{
		radius: int64(Units(body.Radius)),
		speed:  float64(body.Speed * UnitsPerTile),
		climb:  int64(body.MaxClimb),
	}, nil
}

// blocker is one thing in the way. Coordinates are units from the corner of
// the tile in which the step began.
type blocker struct {
	tile  TileXY
	round bool
	// The tile is not solid, only too high to step on.
	high bool
	// The low corner of a square, or the centre of a round thing.
	x, y int64
	// The square of the distance the body's centre has to keep: from the
	// square's edge, or from the round thing's centre.
	keep int64
	// The distance a stretch has to keep, as rank measures it: keep, or
	// less where the body already is nearer.
	need int64
}

// rank measures how far a point is from a blocker. Larger is farther. It is
// the square of the distance, except inside a square, where it is minus the
// distance to the nearest edge.
func (b *blocker) rank(x, y int64) int64 {
	if b.round {
		dx, dy := x-b.x, y-b.y
		return dx*dx + dy*dy
	}
	dx, dy := outside(x, b.x), outside(y, b.y)
	if dx != 0 || dy != 0 {
		return dx*dx + dy*dy
	}
	return -min(x-b.x, b.x+UnitsPerTile-x, y-b.y, b.y+UnitsPerTile-y)
}

// outside returns how far v is beyond the tile's side that starts at low,
// negative below it and 0 within it.
func outside(v, low int64) int64 {
	if v < low {
		return v - low
	}
	if v > low+UnitsPerTile {
		return v - low - UnitsPerTile
	}
	return 0
}

func outsideFloat(v, low float64) float64 {
	if v < low {
		return v - low
	}
	if v > low+UnitsPerTile {
		return v - low - UnitsPerTile
	}
	return 0
}

// push moves the point (x, y) out of the blocker, if it is nearer than
// b.need, and returns by how much it was too near, or 0. The body is at
// (px, py), which is as far as b.need asks.
func (b *blocker) push(x, y float64, px, py int64) (nx, ny, depth float64) {
	lowX, lowY := float64(b.x), float64(b.y)
	var dx, dy float64
	if b.round {
		dx, dy = x-lowX, y-lowY
	} else {
		dx, dy = outsideFloat(x, lowX), outsideFloat(y, lowY)
	}
	square := float64(dx*dx) + float64(dy*dy)
	if b.need > 0 {
		// The point may be too near by a hair, as rounding decides below.
		if square >= float64(b.need)-1 {
			return x, y, 0
		}
		need := math.Sqrt(float64(b.need))
		if square > 0 {
			// Straight away from the nearest point of the blocker.
			distance := math.Sqrt(square)
			return x - dx + float64(dx/distance*need), y - dy + float64(dy/distance*need), need - distance
		}
		// The point is inside, where the body is not: undo the part of the
		// move that led in.
		if b.round || outside(px, b.x) != 0 {
			x = float64(px)
		}
		if b.round || outside(py, b.y) != 0 {
			y = float64(py)
		}
		return x, y, need
	}
	// The body's centre is inside a square: it must not go deeper.
	if b.round || square > 0 {
		return x, y, 0
	}
	depth = math.Min(math.Min(x-lowX, lowX+UnitsPerTile-x), math.Min(y-lowY, lowY+UnitsPerTile-y))
	need := float64(-b.need)
	if depth <= need {
		return x, y, 0
	}
	if min(px-b.x, b.x+UnitsPerTile-px) == -b.need {
		return float64(px), y, depth - need
	}
	return x, float64(py), depth - need
}

// Step moves a body from a position by one step in the direction (dx, dy).
// Only the direction counts, not its length: every step is as long as the
// body's speed says. Without a direction, (0, 0), the body stays, and only Z
// is set. The Z of from is not used.
//
// It returns the new position, and the tiles whose wall, high ground or
// round thing was in the way, each once, in the order the body met them;
// nil when nothing was.
//
// A step never brings the body nearer to anything than its radius. A body
// that already is nearer, because a door closed on it, can move away and
// along, but not nearer. One that stepped down from ground that is too high
// to step on can step back until it has left that ground completely.
func (w Walker) Step(ground Ground, from Position, dx, dy int32) (Position, []TileXY) {
	// Everything is computed from the corner of the tile the step begins in,
	// so it does not depend on where on the plane that is.
	origin := from.Tile()
	baseX, baseY := origin.X*UnitsPerTile, origin.Y*UnitsPerTile
	px, py := from.X-baseX, from.Y-baseY

	at := origin
	var blockers [18]blocker
	height, count := w.look(ground, origin, at, &blockers)
	heightBefore := height
	if dx == 0 && dy == 0 {
		return Position{X: from.X, Y: from.Y, Z: height}, nil
	}

	directionX, directionY := float64(dx), float64(dy)
	length := math.Sqrt(float64(directionX*directionX) + float64(directionY*directionY))
	stretches := math.Ceil(w.speed / maxStretch)
	moveX := float64(directionX/length*w.speed) / stretches
	moveY := float64(directionY/length*w.speed) / stretches

	var touched []TileXY
	// The body is at the whole units (px, py). (x, y) is the same place
	// before rounding, so that rounding does not add up within a step.
	x, y := float64(px), float64(py)
	for range int(stretches) {
		wantX, wantY := x+moveX, y+moveY
		near := blockers[:count]
		for i := range near {
			b := &near[i]
			b.need = min(b.keep, b.rank(px, py))
			if b.high && b.need < b.keep {
				// The body stepped down from there and has not quite left it,
				// so it may still step back.
				b.need = noNeed
			}
		}
		for range maxPushes {
			deepest, deepestX, deepestY, index := 0.0, 0.0, 0.0, -1
			for i := range near {
				nx, ny, depth := near[i].push(wantX, wantY, px, py)
				if depth > deepest {
					deepest, deepestX, deepestY, index = depth, nx, ny, i
				}
			}
			if index < 0 {
				break
			}
			wantX, wantY = deepestX, deepestY
			touched = touch(touched, near[index].tile)
		}

		// The nearest whole units that keep every distance, exactly.
		qx, qy, ok := settle(near, wantX, wantY)
		if !ok {
			qx, qy, wantX, wantY = px, py, float64(px), float64(py)
		}
		if qx == px && qy == py && wantX == x && wantY == y {
			break // Every further stretch would end the same way.
		}
		px, py, x, y = qx, qy, wantX, wantY
		if now := (TileXY{X: origin.X + px>>10, Y: origin.Y + py>>10}); now != at {
			at = now
			height, count = w.look(ground, origin, at, &blockers)
		}
	}
	to := Position{X: baseX + px, Y: baseY + py, Z: height}
	// Pushed about between two things, a body could end up behind or beside
	// where it was, and then again and again. It rests instead of trembling.
	// Sliding round one thing may lead exactly sideways for a while.
	gained := (to.X-from.X)*int64(dx) + (to.Y-from.Y)*int64(dy)
	if gained < 0 || gained == 0 && len(touched) > 1 {
		to = Position{X: from.X, Y: from.Y, Z: heightBefore}
	}
	return to, touched
}

// look lists what blocks around a body whose centre is in the tile at, and
// returns the height of the ground there.
func (w Walker) look(ground Ground, origin, at TileXY, blockers *[18]blocker) (height int32, count int) {
	height = ground.WalkTile(at.X, at.Y).Height
	for ty := at.Y - 1; ty <= at.Y+1; ty++ {
		for tx := at.X - 1; tx <= at.X+1; tx++ {
			tile := ground.WalkTile(tx, ty)
			x, y := (tx-origin.X)*UnitsPerTile, (ty-origin.Y)*UnitsPerTile
			if tile.Solid || int64(tile.Height)-int64(height) > w.climb {
				blockers[count] = blocker{tile: TileXY{tx, ty}, x: x, y: y, high: !tile.Solid, keep: w.radius * w.radius}
				count++
			}
			if tile.Radius > 0 {
				keep := w.radius + min(int64(tile.Radius), maxThingUnits)
				blockers[count] = blocker{
					tile: TileXY{tx, ty}, round: true,
					x: x + UnitsPerTile/2, y: y + UnitsPerTile/2, keep: keep * keep,
				}
				count++
			}
		}
	}
	return height, count
}

// settle returns the first of the four whole positions around (x, y), the
// nearest one first, that keeps the distance every blocker needs.
func settle(blockers []blocker, x, y float64) (qx, qy int64, ok bool) {
	nearX, nearY := int64(round(x)), int64(round(y))
	farX, farY := nearX+1, nearY+1
	if float64(nearX) > x {
		farX = nearX - 1
	}
	if float64(nearY) > y {
		farY = nearY - 1
	}
	for _, q := range [4][2]int64{{nearX, nearY}, {farX, nearY}, {nearX, farY}, {farX, farY}} {
		if keeps(blockers, q[0], q[1]) {
			return q[0], q[1], true
		}
	}
	return 0, 0, false
}

func keeps(blockers []blocker, x, y int64) bool {
	for i := range blockers {
		if blockers[i].rank(x, y) < blockers[i].need {
			return false
		}
	}
	return true
}

func touch(touched []TileXY, tile TileXY) []TileXY {
	for _, seen := range touched {
		if seen == tile {
			return touched
		}
	}
	return append(touched, tile)
}

// round returns the nearest whole number, halves upwards. JavaScript's
// Math.floor(v + 0.5) is the same operation.
func round(v float64) float64 {
	return math.Floor(v + 0.5)
}
