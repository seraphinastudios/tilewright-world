// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

package nav

import (
	"context"
	"testing"

	"github.com/seraphinastudios/tilewright-world/go/walk"
)

// island is a field of 64 by 32 tiles, two chunks, with solid tiles all around
// it, as a browser knows it.
type island struct {
	generated
	solid func(x, y int64) bool
}

func (g island) WalkTile(x, y int64) walk.Tile {
	if x < 0 || y < 0 || x >= 64 || y >= 32 || g.solid != nil && g.solid(x, y) {
		return walk.Tile{Solid: true}
	}
	return g.generated.WalkTile(x, y)
}

type trip struct{ from, to walk.Position }

// trips are ways between places where a body can be, 40 tiles or more apart.
func trips(g walk.Ground, body walk.Body, count int) []trip {
	random := xorshift(77)
	place := func() walk.Position {
		for {
			p := walk.Position{X: int64(random.next() % (64 * 1024)), Y: int64(random.next() % (32 * 1024))}
			if standable(g, body, p) {
				return p
			}
		}
	}
	var out []trip
	for len(out) < count {
		if t := (trip{place(), place()}); between(t.from, t.to) > 40*1024 {
			out = append(out, t)
		}
	}
	return out
}

func BenchmarkFind(b *testing.B) {
	body := walk.Body{Radius: 0.3, Speed: 0.34, MaxClimb: 12}
	forest := generated{Seed: 1, Solid: 12, Things: 12, Levels: 1}
	hills := generated{Seed: 2, Solid: 5, Things: 8, Levels: 3, LevelHeight: 10}
	maze := func(x, y int64) bool { return x%4 == 2 && y != (x/4%2)*31 }
	split := func(x, y int64) bool { return x == 32 }
	for _, bench := range []struct {
		name   string
		ground walk.Ground
	}{
		{"nothing in the way", island{generated: generated{Levels: 1}}},
		{"among walls and trees", island{generated: forest}},
		{"on uneven ground", island{generated: hills}},
		{"back and forth through a maze", island{generated{Levels: 1}, maze}},
		{"no way, all of one chunk searched", island{forest, split}},
	} {
		f, _ := newFinder(b, body)
		ways := trips(bench.ground, body, 200)
		run := func(b *testing.B, i int, scratch *Scratch) Path {
			t := ways[i%len(ways)]
			path, err := f.Find(context.Background(), bench.ground, Query{From: t.from, To: t.to}, scratch)
			if err != nil {
				b.Error(err)
			}
			return path
		}
		b.Run(bench.name, func(b *testing.B) {
			b.ReportAllocs()
			scratch := new(Scratch)
			work, i := 0, 0
			for b.Loop() {
				work += run(b, i, scratch).Work
				i++
			}
			b.ReportMetric(float64(work)/float64(i), "work/op")
		})
	}
	b.Run("among walls and trees, many at once", func(b *testing.B) {
		f, _ := newFinder(b, body)
		g := island{generated: forest}
		ways := trips(g, body, 200)
		b.RunParallel(func(pb *testing.PB) {
			scratch := new(Scratch)
			for i := 0; pb.Next(); i++ {
				t := ways[i%len(ways)]
				if _, err := f.Find(context.Background(), g, Query{From: t.from, To: t.to}, scratch); err != nil {
					b.Error(err)
				}
			}
		})
	})
}
