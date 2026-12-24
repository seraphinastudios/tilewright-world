// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

package nav

import (
	"context"
	"errors"

	"github.com/seraphinastudios/tilewright-world/go/walk"
)

const (
	// MinSpeed and MaxSpeed bound the speed of a body, in tiles per step.
	// A faster one could not stop anywhere near a point of its path.
	MinSpeed = 1.0 / 64
	MaxSpeed = 1.0

	// MaxDistance is how far a goal may be from the start along x and along
	// y, in tiles.
	MaxDistance = 1024

	// DefaultLimit is the limit of a Query that names none, and MaxLimit
	// the largest one.
	DefaultLimit = 20_000
	MaxLimit     = 1 << 17
)

const (
	unit = walk.UnitsPerTile
	half = unit / 2

	// Positions the JavaScript twin holds exactly too, with room for the
	// farthest a search can get.
	maxPosition = 1 << 51

	// A step of the walker that tries out short ways within a tile.
	probeUnits = 64

	// A body that such a step moves by less is not getting any nearer to a
	// goal out of reach.
	creep = 8

	// A body that has come no nearer to a point for so many steps is stuck.
	patience = 32
)

// Finder finds paths for bodies of one kind. It never changes and may be used
// from many goroutines at once.
type Finder struct {
	walker walk.Walker
	probe  walk.Walker
	radius int64
	climb  int64
	reach  int64
}

// New checks a body and returns its Finder. The body is the one its walker
// has; its speed is from MinSpeed to MaxSpeed.
func New(body walk.Body) (*Finder, error) {
	if !(body.Speed >= MinSpeed && body.Speed <= MaxSpeed) {
		return nil, errors.New("nav: speed out of range")
	}
	walker, err := walk.New(body)
	if err != nil {
		return nil, err
	}
	probe, err := walk.New(walk.Body{Radius: body.Radius, Speed: float64(probeUnits) / unit, MaxClimb: body.MaxClimb})
	if err != nil {
		return nil, err
	}
	return &Finder{
		walker: walker,
		probe:  probe,
		radius: int64(walk.Units(body.Radius)),
		climb:  int64(body.MaxClimb),
		reach:  int64(float64(body.Speed*unit)/2) + 2,
	}, nil
}

// Query is one question for a path.
type Query struct {
	// From is where the body is and To where it should go, both anywhere in
	// their tiles. Z is not used.
	From, To walk.Position
	// Extra says how unwelcome a tile is, in hundredths: with 50, a way
	// through it counts as half as long again. Nil means 0 everywhere.
	Extra func(x, y int64) uint16
	// Limit is the most work the search may do, from 1 to MaxLimit: it looks
	// at no more than so many places, of which a tile has 12 or so, and
	// tries out paths with no more than so many steps. 0 means DefaultLimit.
	Limit int
}

// Outcome says where a path leads.
type Outcome uint8

const (
	// Reached: the path leads to the goal.
	Reached Outcome = iota + 1
	// Nearest: there is no way to the goal, or no body can be there. The
	// path leads to the nearest place that can be reached. Also if the steps
	// of the body would carry it past the goal and down a ledge: then the
	// path ends within a step of the goal.
	Nearest
	// Limited: the search met its limit before it found the goal. The path
	// leads to the nearest place found until then, and the goal may or may
	// not be within reach.
	Limited
)

func (o Outcome) String() string {
	switch o {
	case Reached:
		return "reached"
	case Nearest:
		return "nearest"
	case Limited:
		return "limited"
	}
	return "invalid"
}

// Path is the answer to a Query.
type Path struct {
	Outcome Outcome
	// Points are the places to walk to, one after the other, without the
	// start. It is empty when the body is already where the path ends.
	Points []walk.Position
	// Work is what the search did of its limit.
	Work int
}

// Scratch is memory that searches use again, so that they need not allocate
// it each time. The zero value is ready. It serves one search at a time: give
// each goroutine its own. It keeps the size of the largest search it served.
type Scratch struct {
	search search
}

// Find finds a way over the ground. Following its points with Steer, a body
// that starts at query.From gets to the end of the path: Find has walked it.
//
// The ground, and query.Extra, must give the same answers until Find
// returns. The same input gives the same path, whatever scratch was used for
// before; scratch may be nil. When ctx ends, Find soon returns its error.
func (f *Finder) Find(ctx context.Context, ground walk.Ground, query Query, scratch *Scratch) (Path, error) {
	if err := ctx.Err(); err != nil {
		return Path{}, err
	}
	for _, v := range [4]int64{query.From.X, query.From.Y, query.To.X, query.To.Y} {
		if v < -maxPosition || v > maxPosition {
			return Path{}, errors.New("nav: position out of range")
		}
	}
	if max(abs(query.To.X-query.From.X), abs(query.To.Y-query.From.Y)) > MaxDistance*unit {
		return Path{}, errors.New("nav: goal too far away")
	}
	if query.Limit < 0 || query.Limit > MaxLimit {
		return Path{}, errors.New("nav: limit out of range")
	}
	if query.Limit == 0 {
		query.Limit = DefaultLimit
	}
	if scratch == nil {
		scratch = new(Scratch)
	}
	s := &scratch.search
	s.begin(ctx, f, ground, query)
	path, err := s.find()
	s.end()
	if err == nil {
		err = ctx.Err()
	}
	if err != nil {
		return Path{}, err
	}
	return path, nil
}

// Reach is how near a body comes to each point of a path, in units: half a
// step, because every step is equally long.
func (f *Finder) Reach() int64 { return f.reach }

// Steer returns the direction of the next step of a body that follows the
// points of a path: two numbers from -127 to 127 for walk.Walker's Step. next
// is the index of the point the body is going to, 0 at first, and Steer
// returns it for the next call. At the end of the path it is len(points),
// and the direction (0, 0).
//
// A body that is held up, by a door that closed or by another body, does not
// get on. The caller notices, and asks for another path.
func (f *Finder) Steer(points []walk.Position, next int, at walk.Position) (dx, dy int32, following int) {
	for ; next < len(points); next++ {
		x, y := points[next].X-at.X, points[next].Y-at.Y
		if max(abs(x), abs(y)) > f.reach || x*x+y*y > f.reach*f.reach {
			dx, dy = direction(x, y)
			return dx, dy, next
		}
	}
	return 0, 0, next
}

// direction scales a way that is not (0, 0) so that its longer side is 127.
func direction(x, y int64) (int32, int32) {
	longer := max(abs(x), abs(y))
	for longer > 1<<40 {
		x, y, longer = x/2, y/2, longer/2
	}
	scale := func(v int64) int32 {
		n := int32((abs(v)*254 + longer) / (2 * longer))
		if v < 0 {
			return -n
		}
		return n
	}
	return scale(x), scale(y)
}

func abs(v int64) int64 {
	if v < 0 {
		return -v
	}
	return v
}
