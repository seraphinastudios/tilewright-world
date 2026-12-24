// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

package nav

import (
	"context"
	"errors"
	"fmt"
	"math"
	"slices"
	"sync"
	"testing"

	"github.com/seraphinastudios/tilewright-world/go/internal/products"
	"github.com/seraphinastudios/tilewright-world/go/walk"
)

type groundFunc func(x, y int64) walk.Tile

func (f groundFunc) WalkTile(x, y int64) walk.Tile { return f(x, y) }

// generated is the ground of fixtures/walk/README.md.
type generated struct {
	Seed, Solid, Things, Levels, LevelHeight uint32
	// The ground is this many tiles long and wide, with solid tiles all
	// around it, or endless if 0.
	Size int64
}

func (g generated) hash(x, y int64) uint32 {
	h := uint32(x)*0x9e3779b1 ^ uint32(y)*0x85ebca77 ^ g.Seed
	h = (h ^ h>>15) * 0x2c1b3c6d
	h = (h ^ h>>12) * 0x297a2d39
	return h ^ h>>15
}

func (g generated) WalkTile(x, y int64) walk.Tile {
	if g.Size > 0 && (x < 0 || y < 0 || x >= g.Size || y >= g.Size) {
		return walk.Tile{Solid: true}
	}
	h := g.hash(x, y)
	tile := walk.Tile{Height: int32((h >> 20) % g.Levels * g.LevelHeight)}
	switch kind := h % 100; {
	case kind < g.Solid:
		tile.Solid = true
	case kind < g.Solid+g.Things:
		tile.Radius = int32(1 + (h>>8)%512)
	}
	return tile
}

type xorshift uint32

func (s *xorshift) next() uint32 {
	*s ^= *s << 13
	*s ^= *s >> 17
	*s ^= *s << 5
	return uint32(*s)
}

func newFinder(t testing.TB, body walk.Body) (*Finder, walk.Walker) {
	t.Helper()
	finder, err := New(body)
	if err != nil {
		t.Fatal(err)
	}
	walker, err := walk.New(body)
	if err != nil {
		t.Fatal(err)
	}
	return finder, walker
}

// walkPath follows a path as a game would, and returns where the body ends and
// after how many steps.
func walkPath(t testing.TB, f *Finder, w walk.Walker, g walk.Ground, from walk.Position, path Path) (walk.Position, int) {
	t.Helper()
	at, _ := w.Step(g, from, 0, 0)
	for steps, next := 0, 0; steps < 200000; steps++ {
		var dx, dy int32
		dx, dy, next = f.Steer(path.Points, next, at)
		if next == len(path.Points) {
			return at, steps
		}
		at, _ = w.Step(g, at, dx, dy)
	}
	t.Fatalf("from %v the walker is stuck at %v on its way along %v", from, at, path.Points)
	return at, 0
}

func between(a, b walk.Position) float64 {
	return math.Hypot(float64(a.X-b.X), float64(a.Y-b.Y))
}

var bodies = []walk.Body{
	{Radius: 0.3, Speed: 0.34, MaxClimb: 12},
	{Radius: 0.5, Speed: 0.2, MaxClimb: 12},
	{Radius: 1.0 / 16, Speed: 0.34, MaxClimb: 5},
	{Radius: 0.9, Speed: 0.25, MaxClimb: 12},
	{Radius: 0.45, Speed: 1, MaxClimb: 0},
	{Radius: 0.2, Speed: 1.0 / 16, MaxClimb: 12},
}

func grounds(seed uint32) []generated {
	return []generated{
		{Seed: seed, Solid: 12, Things: 12, Levels: 1, Size: 16},
		{Seed: seed, Solid: 5, Things: 8, Levels: 3, LevelHeight: 10, Size: 16},
		{Seed: seed, Solid: 30, Things: 30, Levels: 4, LevelHeight: 7, Size: 16},
		{Seed: seed, Solid: 0, Things: 60, Levels: 1, Size: 16},
		{Seed: seed, Solid: 30, Things: 0, Levels: 2, LevelHeight: 13, Size: 16},
		{Seed: seed, Solid: 0, Things: 0, Levels: 4, LevelHeight: 9, Size: 16},
	}
}

// Every path can be walked to its end, and on level ground a path is found to
// every place that the walker can get to in any way. Where ledges are, the
// walker can do a few things more: see docs/PATHS.md, "What it does not find".
func TestFindsAndWalksEveryWay(t *testing.T) {
	const size, seeds, searches = 16, 10, 20
	for bodyIndex, body := range bodies {
		f, w := newFinder(t, body)
		for groundIndex := range grounds(0) {
			t.Run(fmt.Sprintf("body %d ground %d", bodyIndex, groundIndex), func(t *testing.T) {
				t.Parallel()
				scratch := new(Scratch)
				reachable, missed, far := 0, 0, 0
				for seed := uint32(1); seed <= seeds; seed++ {
					g := grounds(seed)[groundIndex]
					random := xorshift(seed * 7919)
					place := func() walk.Position {
						return walk.Position{X: int64(random.next() % (size * 1024)), Y: int64(random.next() % (size * 1024))}
					}
					from := place()
					for !standable(g, body, from) {
						from = place()
					}
					reached := flood(g, w, from)
					for i := range searches {
						to, known := place(), false
						if i%2 == 0 {
							to = reached[random.next()%uint32(len(reached))]
							known = standable(g, body, to)
						}
						path, err := f.Find(context.Background(), g, Query{From: from, To: to}, scratch)
						if err != nil {
							t.Fatal(err)
						}
						end, _ := walkPath(t, f, w, g, from, path)
						if known {
							reachable++
						}
						switch path.Outcome {
						case Reached:
							if between(end, to) > float64(f.Reach()) ||
								int64(g.WalkTile(to.Tile().X, to.Tile().Y).Height)-int64(end.Z) > int64(body.MaxClimb) {
								t.Fatalf("seed %d: the way to %v ends at %v", seed, to, end)
							}
						case Nearest:
							if known {
								missed++
							}
							nearest := math.Inf(1)
							for _, p := range reached {
								nearest = min(nearest, between(p, to))
							}
							// Half a step, and the grain of the search.
							if between(end, to) > nearest+float64(f.Reach())+128 {
								far++
							}
						default:
							t.Fatalf("seed %d: %v", seed, path.Outcome)
						}
					}
				}
				level := grounds(0)[groundIndex].Levels == 1
				thin := body.Radius < 0.1
				if reachable < 50 {
					t.Errorf("only %d goals were known to be reachable", reachable)
				}
				if level && missed > 0 || !thin && missed*20 > reachable {
					t.Errorf("no way to %d of %d reachable goals", missed, reachable)
				}
				if level && far*50 > seeds*searches || !thin && far*20 > seeds*searches {
					t.Errorf("%d of %d searches ended far from the nearest place", far, seeds*searches)
				}
			})
		}
	}
}

// standable says whether a body keeps clear of everything, worked out apart
// from the search.
func standable(g walk.Ground, body walk.Body, p walk.Position) bool {
	radius, at := int64(walk.Units(body.Radius)), p.Tile()
	height := g.WalkTile(at.X, at.Y).Height
	for y := at.Y - 1; y <= at.Y+1; y++ {
		for x := at.X - 1; x <= at.X+1; x++ {
			tile := g.WalkTile(x, y)
			if tile.Solid || int64(tile.Height)-int64(height) > int64(body.MaxClimb) {
				dx, dy := max(x*1024-p.X, 0, p.X-x*1024-1024), max(y*1024-p.Y, 0, p.Y-y*1024-1024)
				if dx*dx+dy*dy < radius*radius {
					return false
				}
			}
			if tile.Radius > 0 {
				dx, dy := p.X-x*1024-512, p.Y-y*1024-512
				if keep := radius + int64(tile.Radius); dx*dx+dy*dy < keep*keep {
					return false
				}
			}
		}
	}
	return true
}

// flood walks everywhere from a place, one step at a time in 16 directions,
// and returns one position for each eighth of a tile it came to.
func flood(g walk.Ground, w walk.Walker, from walk.Position) []walk.Position {
	type cell struct{ x, y int64 }
	seen := map[cell]bool{}
	out := []walk.Position{from}
	for i := 0; i < len(out); i++ {
		for d := range 16 {
			a := float64(d) * math.Pi / 8
			to, _ := w.Step(g, out[i], int32(math.Round(127*math.Cos(a))), int32(math.Round(127*math.Sin(a))))
			c := cell{to.X >> 7, to.Y >> 7}
			if !seen[c] {
				seen[c] = true
				out = append(out, to)
			}
		}
	}
	return out
}

var person = walk.Body{Radius: 0.3, Speed: 0.34, MaxClimb: 12}

// The line between two points of a path keeps the body's distance from
// everything solid, but for the slack that the walker slides round.
func TestPathsKeepClear(t *testing.T) {
	f, _ := newFinder(t, person)
	slimmer := person
	slimmer.Radius -= float64(slack+2) / 1024
	for seed := range uint32(20) {
		g := grounds(seed + 1)[0]
		random := xorshift(seed + 1)
		place := func() walk.Position {
			for {
				p := walk.Position{X: int64(random.next() % (16 * 1024)), Y: int64(random.next() % (16 * 1024))}
				if standable(g, person, p) {
					return p
				}
			}
		}
		for range 20 {
			from := place()
			path, err := f.Find(context.Background(), g, Query{From: from, To: place()}, nil)
			if err != nil {
				t.Fatal(err)
			}
			at := from
			for _, to := range path.Points {
				if !standable(g, person, to) {
					t.Fatalf("seed %d: %v is not clear", seed, to)
				}
				for i := range int64(100) {
					p := walk.Position{X: at.X + (to.X-at.X)*i/100, Y: at.Y + (to.Y-at.Y)*i/100}
					if !standable(g, slimmer, p) {
						t.Fatalf("seed %d: the line from %v to %v is not clear at %v", seed, at, to, p)
					}
				}
				at = to
			}
		}
	}
}

func TestSameFromManyGoroutines(t *testing.T) {
	f, _ := newFinder(t, person)
	g := grounds(3)[1]
	random := xorshift(5)
	var queries []Query
	var want []Path
	for range 40 {
		q := Query{
			From: walk.Position{X: int64(random.next() % (16 * 1024)), Y: int64(random.next() % (16 * 1024))},
			To:   walk.Position{X: int64(random.next() % (16 * 1024)), Y: int64(random.next() % (16 * 1024))},
		}
		path, err := f.Find(context.Background(), g, q, nil)
		if err != nil {
			t.Fatal(err)
		}
		queries, want = append(queries, q), append(want, path)
	}
	var group sync.WaitGroup
	for start := range 8 {
		group.Go(func() {
			scratch := new(Scratch)
			for i := range 3 * len(queries) {
				i = (i*7 + start) % len(queries)
				path, err := f.Find(context.Background(), g, queries[i], scratch)
				if err != nil || path.Outcome != want[i].Outcome || path.Work != want[i].Work || !slices.Equal(path.Points, want[i].Points) {
					t.Errorf("query %d: %v, %v, not %v", i, path, err, want[i])
				}
			}
		})
	}
	group.Wait()
}

func TestAPathDoesNotShareTheScratch(t *testing.T) {
	f, _ := newFinder(t, person)
	g, scratch := grounds(1)[0], new(Scratch)
	find := func(to walk.Position) Path {
		path, err := f.Find(context.Background(), g, Query{From: walk.Position{X: 8000, Y: 8000}, To: to}, scratch)
		if err != nil {
			t.Fatal(err)
		}
		return path
	}
	first := find(walk.Position{X: 1500, Y: 1500})
	kept := slices.Clone(first.Points)
	find(walk.Position{X: 15000, Y: 15000})
	if len(kept) == 0 || !slices.Equal(kept, first.Points) {
		t.Errorf("%v became %v", kept, first.Points)
	}
}

func TestCancelled(t *testing.T) {
	f, _ := newFinder(t, person)
	ctx, cancel := context.WithCancel(context.Background())
	asked := 0
	g := groundFunc(func(x, y int64) walk.Tile {
		if asked++; asked == 5000 {
			cancel()
		}
		// Endless, and the goal is walled in.
		return walk.Tile{Solid: max(abs(x-20), abs(y)) == 2}
	})
	q := Query{To: walk.Position{X: 20*1024 + 512, Y: 512}, Limit: MaxLimit}
	if path, err := f.Find(ctx, g, q, nil); !errors.Is(err, context.Canceled) || path.Points != nil {
		t.Errorf("%v, %v", path, err)
	}
	if asked > 20000 {
		t.Errorf("%d tiles were asked for", asked)
	}
	asked = 0
	if _, err := f.Find(ctx, g, q, nil); !errors.Is(err, context.Canceled) || asked != 0 {
		t.Errorf("%d tiles were asked for, %v", asked, err)
	}
}

// On endless ground with a goal out of reach, only the limit ends a search.
func TestTheLimitBoundsWorkAndMemory(t *testing.T) {
	f, _ := newFinder(t, person)
	// As far away as a goal may be, with a tree so that the way is not straight.
	for _, limit := range []int{1, 100, 1000} {
		asked := 0
		g := groundFunc(func(x, y int64) walk.Tile {
			asked++
			if x == 2 && y == 2 {
				return walk.Tile{Radius: 300}
			}
			return walk.Tile{}
		})
		path, err := f.Find(context.Background(), g, Query{
			From: walk.Position{X: 512, Y: 512}, To: walk.Position{X: 1 << 20, Y: 1 << 20}, Limit: limit,
		}, nil)
		if err != nil || path.Outcome != Limited || path.Work > limit || asked > 200+2*limit {
			t.Errorf("limit %d: %v, %v, asked for %d tiles", limit, path, err, asked)
		}
	}
	for _, limit := range []int{1, 10, 1000, 20000} {
		asked := 0
		g := groundFunc(func(x, y int64) walk.Tile {
			asked++
			return walk.Tile{Solid: max(abs(x-20), abs(y)) == 2}
		})
		scratch := new(Scratch)
		path, err := f.Find(context.Background(), g, Query{To: walk.Position{X: 20*1024 + 512, Y: 512}, Limit: limit}, scratch)
		if err != nil || path.Outcome != Limited || path.Work > limit {
			t.Errorf("limit %d: %v, %v", limit, path, err)
		}
		if asked > 200+2*limit || len(scratch.search.rooms) > 50+limit {
			t.Errorf("limit %d: asked for %d tiles and made %d rooms", limit, asked, len(scratch.search.rooms))
		}
	}
}

// Steps are equally long, so a body can walk past a goal at the edge of a
// ledge. It must not go down there.
func TestStaysOnTheLedge(t *testing.T) {
	g := groundFunc(func(x, y int64) walk.Tile {
		if x >= 4 {
			return walk.Tile{Height: 20}
		}
		return walk.Tile{}
	})
	for _, speed := range []float64{0.2, 0.34, 0.7, 1} {
		body := person
		body.Speed = speed
		f, w := newFinder(t, body)
		reached, all := 0, 0
		for d := int64(0); d < 200; d += 8 {
			for x := int64(6000); x < 6400; x += 32 {
				from, to := walk.Position{X: x, Y: 512}, walk.Position{X: 4096 + d, Y: 512}
				path, err := f.Find(context.Background(), g, Query{From: from, To: to}, nil)
				if err != nil {
					t.Fatal(err)
				}
				end, _ := walkPath(t, f, w, g, from, path)
				if end.Z != 20 || path.Outcome == Limited || between(end, to) > 2*float64(f.Reach()) {
					t.Fatalf("speed %v, from %v to %v: %v, ends at %v", speed, from, to, path, end)
				}
				all++
				if path.Outcome == Reached {
					reached++
				}
			}
		}
		// The others end beside the goal, as checked above.
		if reached*5 < all*2 {
			t.Errorf("speed %v: only %d of %d goals reached", speed, reached, all)
		}
	}
}

// The limit can be met anywhere, also while the walker tries places beside the
// goal to end at. The path must then not lead back to where it started.
func TestALimitedPathDoesNotTurnBack(t *testing.T) {
	g := groundFunc(func(x, y int64) walk.Tile {
		if x >= 4 {
			return walk.Tile{Height: 20, Solid: x == 6 && abs(y) <= 1}
		}
		return walk.Tile{}
	})
	from, to := walk.Position{X: 9000, Y: 512}, walk.Position{X: 4096, Y: 512}
	for _, speed := range []float64{1.0 / 64, 1.0 / 16, 0.34, 1} {
		body := person
		body.Speed = speed
		f, w := newFinder(t, body)
		for limit := 20; limit < 3000; limit += 20 {
			path, err := f.Find(context.Background(), g, Query{From: from, To: to, Limit: limit}, nil)
			if err != nil {
				t.Fatal(err)
			}
			at, next, far := from, 0, 0.0
			for {
				dx, dy, then := f.Steer(path.Points, next, at)
				if next = then; next == len(path.Points) {
					break
				}
				at, _ = w.Step(g, at, dx, dy)
				far = max(far, between(at, from))
			}
			if between(at, from) < far-float64(f.Reach()) {
				t.Fatalf("speed %v, limit %d: %v turns back to %v", speed, limit, path, at)
			}
		}
	}
}

// Near is not there: a goal within half a step can be up on a cliff.
func TestAGoalUpACliffIsNotReachedFromItsFoot(t *testing.T) {
	body := person
	body.Speed = 1
	f, w := newFinder(t, body)
	g := groundFunc(func(x, y int64) walk.Tile {
		return walk.Tile{Height: int32(min(max(x-4, 0), 1) * 1000), Solid: x < 0 || y < 0 || x > 9 || y > 4}
	})
	for _, x := range []int64{1024, 3000, 4720} {
		from := walk.Position{X: x, Y: 512}
		path, err := f.Find(context.Background(), g, Query{From: from, To: walk.Position{X: 5220, Y: 512}}, nil)
		if end, _ := walkPath(t, f, w, g, from, path); err != nil || path.Outcome != Nearest || end.Z != 0 {
			t.Errorf("from %v: %v, %v, ends at %v", from, path, err, end)
		}
	}
}

// Only who jumps down can stand right at the foot of a cliff. That is no reason
// to look everywhere for a way up.
func TestAGoalAtTheFootOfACliff(t *testing.T) {
	f, _ := newFinder(t, person)
	g := groundFunc(func(x, y int64) walk.Tile {
		return walk.Tile{Height: int32(min(max(x-9, 0), 1) * 1000)}
	})
	to := walk.Position{X: 10*1024 - 100, Y: 5000}
	path, err := f.Find(context.Background(), g, Query{From: walk.Position{X: 500, Y: 500}, To: to}, nil)
	if err != nil || path.Outcome != Nearest || path.Work > 500 || between(path.Points[len(path.Points)-1], to) > 300 {
		t.Errorf("from below: %v, %v", path, err)
	}
	path, err = f.Find(context.Background(), g, Query{From: walk.Position{X: 14000, Y: 500}, To: to}, nil)
	if err != nil || path.Outcome != Reached {
		t.Errorf("from above: %v, %v", path, err)
	}
}

func TestWhatIsRefused(t *testing.T) {
	for _, body := range []walk.Body{
		{Radius: 0.3}, {Radius: 0.3, Speed: 1.01}, {Radius: 0.3, Speed: 0.015}, {Radius: 0.3, Speed: math.NaN()},
		{Radius: 0.95, Speed: 0.3}, {Radius: math.NaN(), Speed: 0.3}, {Radius: 0.01, Speed: 0.3},
	} {
		if _, err := New(body); err == nil {
			t.Errorf("%+v was accepted", body)
		}
	}
	f, _ := newFinder(t, person)
	open := groundFunc(func(int64, int64) walk.Tile { return walk.Tile{} })
	at := func(x, y int64) walk.Position { return walk.Position{X: x, Y: y} }
	for _, q := range []Query{
		{From: at(1<<51+1, 0), To: at(1<<51, 0)}, {From: at(0, -1<<51), To: at(0, -1<<51-1)},
		{From: at(math.MinInt64, 0), To: at(math.MaxInt64, 0)},
		{To: at(1024*1024+1, 0)}, {To: at(0, -1024*1024-1)},
		{To: at(5000, 0), Limit: -1}, {To: at(5000, 0), Limit: MaxLimit + 1},
	} {
		if path, err := f.Find(context.Background(), open, q, nil); err == nil {
			t.Errorf("%+v was accepted: %v", q, path)
		}
	}
	if path, err := f.Find(context.Background(), open, Query{To: at(1024*1024, -1024*1024)}, nil); err != nil || path.Outcome != Reached || len(path.Points) != 1 {
		t.Errorf("the farthest goal: %v, %v", path, err)
	}
}

func TestSteer(t *testing.T) {
	f, _ := newFinder(t, person)
	points := []walk.Position{{X: 1000}, {X: 1000, Y: 90}, {X: -1000, Y: 90}}
	for _, test := range []struct {
		next         int
		at           walk.Position
		dx, dy       int32
		followingOne int
	}{
		{0, walk.Position{}, 127, 0, 0},
		{0, walk.Position{X: 500, Y: 1000}, 64, -127, 0},
		{0, walk.Position{X: 1000 - f.Reach() - 1}, 127, 0, 0},
		// Near enough to the first two, so on to the third.
		{0, walk.Position{X: 1000 - f.Reach() + 30}, -127, 6, 2},
		{2, walk.Position{X: -1000, Y: 91}, 0, 0, 3},
		{3, walk.Position{X: 5000}, 0, 0, 3},
		{2, walk.Position{X: 1 << 51, Y: -1 << 51}, -127, 127, 2},
	} {
		dx, dy, next := f.Steer(points, test.next, test.at)
		if dx != test.dx || dy != test.dy || next != test.followingOne {
			t.Errorf("at %v to %d: %d,%d to %d", test.at, test.next, dx, dy, next)
		}
	}
}

func TestProductsAreRoundedByThemselves(t *testing.T) {
	products.Check(t, "nav", 30, "doc.go", "nav.go", "path.go", "room.go", "search.go")
}
