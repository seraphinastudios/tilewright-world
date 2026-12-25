// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

package sight_test

import (
	"bytes"
	"encoding/json"
	"flag"
	"fmt"
	"os"
	"path/filepath"
	"testing"

	"github.com/seraphinastudios/tilewright-world/go/sight"
)

var update = flag.Bool("update", false, "write fixtures/sight/expected.json")

// The shared cases of fixtures/sight, which the JavaScript twin runs too.
type caseFile struct {
	Format string              `json:"format"`
	Tiles  map[string]caseTile `json:"tiles"`
	Cases  []sightCase         `json:"cases"`
	Random []randomLines       `json:"random_lines"`
}

type caseTile struct {
	Opaque bool `json:"opaque"`
	Ground bool `json:"ground"`
}

// place is a layer, x and y.
type place [3]int64

func (p place) point() sight.Point { return sight.Point{Layer: int32(p[0]), X: p[1], Y: p[2]} }

type sightCase struct {
	Name   string     `json:"name"`
	From   place      `json:"from"`
	To     place      `json:"to"`
	Origin place      `json:"origin"`
	Clear  bool       `json:"clear"`
	Layers [][]string `json:"layers"`
}

type randomLines struct {
	Name        string `json:"name"`
	Seed        uint32 `json:"seed"`
	OpaqueShare uint32 `json:"opaque"`
	GroundShare uint32 `json:"ground"`
	Layers      uint32 `json:"layers"`
	Span        uint32 `json:"span"`
	Grain       uint32 `json:"grain"`
	Origin      place  `json:"origin"`
	Lines       int    `json:"lines"`
}

type expectedFile struct {
	Format string           `json:"format"`
	Random map[string]lines `json:"random_lines"`
}

type lines struct {
	Clear       int      `json:"clear"`
	Checkpoints []uint32 `json:"checkpoints"`
}

func readCases(t *testing.T) caseFile {
	t.Helper()
	data, err := os.ReadFile(filepath.Join("..", "..", "fixtures", "sight", "cases.json"))
	if err != nil {
		t.Fatal(err)
	}
	var file caseFile
	decoder := json.NewDecoder(bytes.NewReader(data))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(&file); err != nil {
		t.Fatal(err)
	}
	if file.Format != "tilewright.sight-cases/1" {
		t.Fatalf("format %q", file.Format)
	}
	return file
}

// grid is the case's layers, with nothing around them.
func (file caseFile) grid(t *testing.T, c sightCase) *grid {
	t.Helper()
	g := drawn()
	for layer, rows := range c.Layers {
		for y, row := range rows {
			for x := range row {
				cell, ok := file.Tiles[row[x:x+1]]
				if !ok {
					t.Fatalf("no tile %q", row[x:x+1])
				}
				at := tile{int32(c.Origin[0]) + int32(layer), c.Origin[1] + int64(x), c.Origin[2] + int64(y)}
				g.opaque[at], g.ground[at] = cell.Opaque, cell.Ground
			}
		}
	}
	return g
}

// The random worlds and lines are described in fixtures/sight/README.md.
func (r randomLines) hash(layer int32, x, y int64) uint32 {
	h := uint32(x)*0x9e3779b1 ^ uint32(y)*0x85ebca77 ^ uint32(layer)*0xc2b2ae3d ^ r.Seed
	h = (h ^ h>>15) * 0x2c1b3c6d
	h = (h ^ h>>12) * 0x297a2d39
	return h ^ h>>15
}

func (r randomLines) Opaque(layer int32, x, y int64) bool {
	return r.hash(layer, x, y)%1000 < r.OpaqueShare
}

func (r randomLines) Ground(layer int32, x, y int64) bool {
	return (r.hash(layer, x, y)>>10)%1000 < r.GroundShare
}

type xorshift uint32

func (s *xorshift) next() uint32 {
	*s ^= *s << 13
	*s ^= *s >> 17
	*s ^= *s << 5
	return uint32(*s)
}

func (r randomLines) run(t *testing.T) lines {
	t.Helper()
	random := xorshift(r.Seed)
	point := func() sight.Point {
		layer := r.Origin[0] + int64(random.next()%r.Layers)
		x := r.Origin[1]*sight.Unit + int64(random.next()%(r.Span*sight.Unit/r.Grain)*r.Grain)
		y := r.Origin[2]*sight.Unit + int64(random.next()%(r.Span*sight.Unit/r.Grain)*r.Grain)
		return place{layer, x, y}.point()
	}
	var grid sight.Grid = r
	var result lines
	hash := uint32(2166136261)
	for i := range r.Lines {
		a, b := point(), point()
		clear := sight.Clear(grid, a, b)
		if sight.Clear(grid, b, a) != clear {
			t.Fatalf("%s: line %d, %v to %v: %v, but not back", r.Name, i+1, a, b, clear)
		}
		var bit uint32
		if clear {
			result.Clear++
			bit = 1
		}
		hash = (hash ^ bit) * 16777619
		if (i+1)%1000 == 0 {
			result.Checkpoints = append(result.Checkpoints, hash)
		}
	}
	return result
}

func TestSharedCases(t *testing.T) {
	file := readCases(t)
	names := map[string]bool{}
	for _, c := range file.Cases {
		if names[c.Name] {
			t.Fatalf("two cases are named %q", c.Name)
		}
		names[c.Name] = true
		t.Run(c.Name, func(t *testing.T) {
			g := file.grid(t, c)
			if got := sight.Clear(g, c.From.point(), c.To.point()); got != c.Clear {
				t.Errorf("there: %v, want %v", got, c.Clear)
			}
			if got := sight.Clear(g, c.To.point(), c.From.point()); got != c.Clear {
				t.Errorf("back: %v, want %v", got, c.Clear)
			}
		})
	}
}

func TestSharedRandomLines(t *testing.T) {
	file := readCases(t)
	got := expectedFile{Format: "tilewright.sight-expected/1", Random: map[string]lines{}}
	for _, r := range file.Random {
		if _, twice := got.Random[r.Name]; twice {
			t.Fatalf("two sets of random lines are named %q", r.Name)
		}
		got.Random[r.Name] = r.run(t)
	}
	data := got.encode(t, file)
	path := filepath.Join("..", "..", "fixtures", "sight", "expected.json")
	if *update {
		if err := os.WriteFile(path, data, 0o644); err != nil {
			t.Fatal(err)
		}
		return
	}
	stored, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(data, stored) {
		t.Errorf("fixtures/sight/expected.json is not what the rule gives; see its README. It gives:\n%s", data)
	}
}

// encode writes the sets in the order of the cases, so that a change is easy
// to read.
func (e expectedFile) encode(t *testing.T, file caseFile) []byte {
	t.Helper()
	compact := func(value any) []byte {
		data, err := json.Marshal(value)
		if err != nil {
			t.Fatal(err)
		}
		return data
	}
	var out bytes.Buffer
	fmt.Fprintf(&out, "{\n  \"format\": %s,\n  \"random_lines\": {", compact(e.Format))
	for i, r := range file.Random {
		if i > 0 {
			out.WriteByte(',')
		}
		l := e.Random[r.Name]
		fmt.Fprintf(&out, "\n    %s: {\n      \"clear\": %d,\n      \"checkpoints\": %s\n    }",
			compact(r.Name), l.Clear, compact(l.Checkpoints))
	}
	out.WriteString("\n  }\n}\n")
	return out.Bytes()
}
