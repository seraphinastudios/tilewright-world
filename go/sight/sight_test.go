// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

package sight_test

import (
	"fmt"
	"math"
	"math/rand/v2"
	"testing"

	"github.com/seraphinastudios/tilewright-world/go/sight"
)

type tile struct {
	layer int32
	x, y  int64
}

type grid struct {
	opaque, ground map[tile]bool
	asked          int
}

func (g *grid) Opaque(layer int32, x, y int64) bool {
	g.asked++
	return g.opaque[tile{layer, x, y}]
}

func (g *grid) Ground(layer int32, x, y int64) bool {
	return g.ground[tile{layer, x, y}]
}

// drawn reads layers from the lowest, 0, up. '#' is opaque with ground, '.'
// has ground, ' ' has none.
func drawn(layers ...[]string) *grid {
	g := &grid{opaque: map[tile]bool{}, ground: map[tile]bool{}}
	for layer, rows := range layers {
		for y, row := range rows {
			for x, cell := range row {
				at := tile{int32(layer), int64(x), int64(y)}
				g.opaque[at] = cell == '#'
				g.ground[at] = cell != ' '
			}
		}
	}
	return g
}

// at is a point given in tiles, which must be a whole number of units.
func at(layer int32, x, y float64) sight.Point {
	return sight.Point{Layer: layer, X: int64(x * sight.Unit), Y: int64(y * sight.Unit)}
}

func TestClear(t *testing.T) {
	flat := []string{
		".....",
		"..#..",
		".....",
		"...#.",
		"..#..",
	}
	tests := []struct {
		name string
		grid *grid
		a, b sight.Point
		want bool
	}{
		{"same point", drawn(flat), at(0, 0.5, 0.5), at(0, 0.5, 0.5), true},
		{"open row", drawn(flat), at(0, 0.5, 0.5), at(0, 4.5, 0.5), true},
		{"wall between", drawn(flat), at(0, 0.5, 1.5), at(0, 4.5, 1.5), false},
		{"wall between, in a column", drawn(flat), at(0, 2.5, 0.5), at(0, 2.5, 2.5), false},
		{"onto the wall", drawn(flat), at(0, 0.5, 1.5), at(0, 2.5, 1.5), true},
		{"out of the wall", drawn(flat), at(0, 2.5, 1.5), at(0, 2.5, 3.5), true},
		{"both in the wall", drawn(flat), at(0, 2.1, 1.5), at(0, 2.9, 1.5), true},
		{"diagonal through a wall", drawn(flat), at(0, 1.5, 0.5), at(0, 4.5, 3.5), false},
		{"touching the corner of one wall", drawn(flat), at(0, 0.5, 2.5), at(0, 2.5, 0.5), true},
		{"between two walls at a corner", drawn(flat), at(0, 2.5, 3.5), at(0, 3.5, 4.5), false},
		{"a hair inside that corner", drawn(flat),
			sight.Point{X: 512, Y: 2561}, sight.Point{X: 2561, Y: 512}, false},
		{"along the edge of a wall", drawn(flat), at(0, 0.5, 1), at(0, 4.5, 1), true},
		{"along the edge between two walls", drawn([]string{"...", ".#.", ".#.", "..."}), at(0, 0.5, 2), at(0, 2.5, 2), false},
		{"along an edge, walls left and then right", drawn([]string{".#..", "..#."}), at(0, 0.5, 1), at(0, 3.5, 1), false},
		{"along an edge, room to change sides", drawn([]string{".#...", "...#."}), at(0, 0.5, 1), at(0, 4.5, 1), true},

		{"up, ground above both", drawn([]string{"...."}, []string{"...."}), at(0, 0.5, 0.5), at(1, 3.5, 0.5), false},
		{"up to a balcony", drawn([]string{"...."}, []string{"   ."}), at(0, 0.5, 0.5), at(1, 3.5, 0.5), true},
		{"from under a roof", drawn([]string{"...."}, []string{".. ."}), at(0, 0.5, 0.5), at(1, 3.5, 0.5), true},
		{"from deep under a roof", drawn([]string{"....."}, []string{"... ."}), at(0, 0.5, 0.5), at(1, 4.5, 0.5), false},
		{"wall on the higher layer", drawn([]string{"....."}, []string{"   #."}), at(0, 0.5, 0.5), at(1, 4.5, 0.5), false},
		{"wall on the lower layer, below the line", drawn([]string{"...#."}, []string{"    ."}), at(0, 0.5, 0.5), at(1, 4.5, 0.5), true},
		{"wall on the lower layer, in its way", drawn([]string{".#..."}, []string{"    ."}), at(0, 0.5, 0.5), at(1, 4.5, 0.5), false},
		{"straight up through a hole", drawn([]string{"."}, []string{" "}, []string{" "}), at(0, 0.5, 0.5), at(2, 0.2, 0.5), true},
		{"straight up into ground", drawn([]string{"."}, []string{" "}, []string{"."}), at(0, 0.5, 0.5), at(2, 0.5, 0.5), false},
		{"up exactly at an edge, before a wall", drawn([]string{"..#."}, []string{"  #."}), at(0, 0.5, 0.5), at(1, 3.5, 0.5), false},
		{"up exactly at an edge, over a wall", drawn([]string{"..#."}, []string{"   ."}), at(0, 0.5, 0.5), at(1, 3.5, 0.5), true},
		{"up exactly at an edge, after passing under ground", drawn([]string{"...."}, []string{" . ."}), at(0, 0.5, 0.5), at(1, 3.5, 0.5), true},

		{"up to a corner between two walls", drawn([]string{".#", "#."}), at(0, 0.5, 0.5), at(0, 1, 1), true},
		{"a hair past that corner", drawn([]string{".#", "#."}), at(0, 0.5, 0.5), sight.Point{X: 1025, Y: 1025}, false},
		{"straight up on a corner, no hole", drawn([]string{"..", ".."}, []string{"..", ".."}), at(0, 1, 1), at(1, 1, 1), false},
		{"straight up on a corner, hole at one side", drawn([]string{"..", ".."}, []string{" .", ".."}), at(0, 1, 1), at(1, 1, 1), true},
		{"straight up on a corner, hole at the other", drawn([]string{"..", ".."}, []string{". ", ".."}), at(0, 1, 1), at(1, 1, 1), true},
		{"straight up on a corner, through two different holes", drawn([]string{"..", ".."}, []string{" .", ".."}, []string{". ", ".."}),
			at(0, 1, 1), at(2, 1, 1), true},
		{"straight up on a corner, no way between the holes", drawn([]string{"..", ".."}, []string{" #", "##"}, []string{". ", ".."}),
			at(0, 1, 1), at(2, 1, 1), false},
		{"straight up on a corner, wall above the hole", drawn([]string{"..", ".."}, []string{"  ", "  "}, []string{"##", "#."}),
			at(0, 1, 1), at(2, 1, 1), false},

		{"negative tiles", drawn(flat), at(-3, -7.5, -2.5), at(-3, 3.5, -9.5), true},
		{"as far as allowed", drawn(flat), at(9, 0.5, 0.5), at(9, 0.5+sight.MaxTiles, 0.5), true},
		{"further than allowed", drawn(flat), at(9, 0.5, 0.5), at(9, 1.5+sight.MaxTiles, 0.5), false},
		{"more layers than allowed", drawn(), at(9, 0.5, 0.5), at(10+sight.MaxLayers, 0.5, 0.5), false},
		{"no overflow", drawn(), sight.Point{Layer: math.MinInt32, X: math.MinInt64, Y: math.MaxInt64},
			sight.Point{Layer: math.MaxInt32, X: math.MaxInt64, Y: math.MinInt64}, false},
		{"at the end of the numbers", drawn(), sight.Point{X: math.MinInt64, Y: math.MaxInt64},
			sight.Point{X: math.MinInt64 + 4096, Y: math.MaxInt64 - 4096}, true},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			if got := sight.Clear(test.grid, test.a, test.b); got != test.want {
				t.Errorf("there: %v, want %v", got, test.want)
			}
			if got := sight.Clear(test.grid, test.b, test.a); got != test.want {
				t.Errorf("back: %v, want %v", got, test.want)
			}
		})
	}
}

func TestCenter(t *testing.T) {
	if got, want := sight.Center(2, -1, 3), at(2, -0.5, 3.5); got != want {
		t.Errorf("Center = %v, want %v", got, want)
	}
}

// meets reports how a stretch of a line meets a square, by clipping it: the
// inside of the square, or only its edge or a corner. The stretch is from
// n0/d to n1/d of the line from (ax, ay) to (bx, by), and everything is
// exact in whole numbers scaled by d.
func meets(ax, ay, bx, by, n0, n1, d, x, y int64) (inside, touches bool) {
	sx, sy := ax*d+(bx-ax)*n0, ay*d+(by-ay)*n0
	ex, ey := ax*d+(bx-ax)*n1, ay*d+(by-ay)*n1
	left, right := x*sight.Unit*d, (x+1)*sight.Unit*d
	top, bottom := y*sight.Unit*d, (y+1)*sight.Unit*d
	if max(sx, ex) < left || min(sx, ex) > right || max(sy, ey) < top || min(sy, ey) > bottom {
		return false, false
	}
	// Which side of the line each corner of the square is on.
	low, high := int64(math.MaxInt64), int64(math.MinInt64)
	for _, corner := range [4][2]int64{{left, top}, {right, top}, {left, bottom}, {right, bottom}} {
		side := (ex-sx)*(corner[1]-sy) - (ey-sy)*(corner[0]-sx)
		low, high = min(low, side), max(high, side)
	}
	if low > 0 || high < 0 {
		return false, false
	}
	overlaps := max(sx, ex) > left && min(sx, ex) < right && max(sy, ey) > top && min(sy, ey) < bottom
	if sx == ex && sy == ey {
		return overlaps, true
	}
	return overlaps && low < 0 && high > 0, true
}

// TestAgainstClipping compares the walk along the line with another way to
// get the answer: every tile of the area, clipped against the line. Where
// the line meets only an edge or corner, clipping gives bounds: what blocks
// inside a tile blocks, and what touches nothing is clear.
func TestAgainstClipping(t *testing.T) {
	const size, layers = 7, 3
	random := rand.New(rand.NewPCG(1, 2))
	exact, bounded := 0, 0
	for range 60000 {
		g := &grid{opaque: map[tile]bool{}, ground: map[tile]bool{}}
		for layer := range int32(layers) {
			for y := range int64(size) {
				for x := range int64(size) {
					g.opaque[tile{layer, x, y}] = random.IntN(6) == 0
					g.ground[tile{layer, x, y}] = random.IntN(4) == 0
				}
			}
		}
		// Coarse positions meet edges and corners often, fine ones rarely.
		grain := []int64{1, 256, 512}[random.IntN(3)]
		point := func() sight.Point {
			place := func() int64 { return random.Int64N((size*sight.Unit)/grain) * grain }
			return sight.Point{Layer: random.Int32N(layers), X: place(), Y: place()}
		}
		a, b := point(), point()
		got := sight.Clear(g, a, b)
		if back := sight.Clear(g, b, a); back != got {
			t.Fatalf("%v to %v: %v, but back %v", a, b, got, back)
		}
		changes := int64(max(a.Layer-b.Layer, b.Layer-a.Layer))
		step := int32(1)
		if b.Layer < a.Layer {
			step = -1
		}
		blocked, touched := false, false
		d := max(2*changes, 1)
		for k := int64(0); k <= changes; k++ {
			layer := a.Layer + int32(k)*step
			n0, n1 := max(2*k-1, 0), min(2*k+1, d)
			for y := range int64(size) {
				for x := range int64(size) {
					in, touch := meets(a.X, a.Y, b.X, b.Y, n0, n1, d, x, y)
					end := layer == a.Layer && x == a.X>>10 && y == a.Y>>10 || layer == b.Layer && x == b.X>>10 && y == b.Y>>10
					if g.opaque[tile{layer, x, y}] && !end {
						blocked, touched = blocked || in, touched || touch
					}
					if k < changes && g.ground[tile{max(layer, layer+step), x, y}] {
						in, touch = meets(a.X, a.Y, b.X, b.Y, n1, n1, d, x, y)
						blocked, touched = blocked || in, touched || touch
					}
				}
			}
		}
		if blocked && got {
			t.Fatalf("%v to %v is clear, but runs through something", a, b)
		}
		if !touched && !got {
			t.Fatalf("%v to %v is not clear, but touches nothing", a, b)
		}
		if blocked == touched {
			exact++
		} else {
			bounded++
		}
	}
	if exact < 30000 || bounded < 1000 {
		t.Errorf("%d lines decided exactly and %d by bounds: too few to mean much", exact, bounded)
	}
}

// The longest line meets a bounded number of tiles.
func TestAsksLittle(t *testing.T) {
	g := drawn()
	if !sight.Clear(g, at(0, 0.5, 0.5), at(sight.MaxLayers, sight.MaxTiles, sight.MaxTiles)) {
		t.Fatal("an empty world is clear")
	}
	if limit := 8 * (2*sight.MaxTiles + sight.MaxLayers); g.asked > limit {
		t.Errorf("asked about %d tiles, more than %d", g.asked, limit)
	}
}

func ExampleClear() {
	g := drawn([]string{
		".....",
		".###.",
		".....",
	})
	street := sight.Center(0, 0, 0)
	fmt.Println(sight.Clear(g, street, sight.Center(0, 4, 0)))
	fmt.Println(sight.Clear(g, street, sight.Center(0, 4, 2)))
	// Output:
	// true
	// false
}

type field [64 * 64]bool

func (f *field) Opaque(_ int32, x, y int64) bool { return f[(y&63)*64+x&63] }
func (f *field) Ground(int32, int64, int64) bool { return true }

func BenchmarkClear(b *testing.B) {
	random := rand.New(rand.NewPCG(1, 2))
	f := &field{}
	for i := range f {
		f[i] = random.IntN(25) == 0
	}
	type pair struct{ a, b sight.Point }
	pairs := make([]pair, 4096)
	for i := range pairs {
		a := sight.Point{X: random.Int64N(64 * sight.Unit), Y: random.Int64N(64 * sight.Unit)}
		pairs[i] = pair{a, sight.Point{X: a.X + random.Int64N(36*sight.Unit) - 18*sight.Unit, Y: a.Y + random.Int64N(36*sight.Unit) - 18*sight.Unit}}
	}
	for i := 0; b.Loop(); i++ {
		p := pairs[i%len(pairs)]
		sight.Clear(f, p.a, p.b)
	}
}
