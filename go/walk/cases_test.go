// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

package walk

import (
	"bytes"
	"encoding/json"
	"flag"
	"fmt"
	"os"
	"path/filepath"
	"testing"
)

var update = flag.Bool("update", false, "write fixtures/walk/expected.json")

// The shared cases of fixtures/walk, which the JavaScript twin runs too.
type caseFile struct {
	Format string              `json:"format"`
	Tiles  map[string]caseTile `json:"tiles"`
	Bodies map[string]caseBody `json:"bodies"`
	Cases  []walkCase          `json:"cases"`
	Random []randomWalk        `json:"random_walks"`
}

type caseTile struct {
	Height int32 `json:"height"`
	Solid  bool  `json:"solid"`
	Radius int32 `json:"radius"`
}

type caseBody struct {
	Radius   float64 `json:"radius"`
	Speed    float64 `json:"speed"`
	MaxClimb uint32  `json:"max_climb"`
}

type walkCase struct {
	Name   string     `json:"name"`
	Note   string     `json:"note"`
	Body   string     `json:"body"`
	Start  [2]int64   `json:"start"`
	Origin [2]int64   `json:"origin"`
	Rows   []string   `json:"rows"`
	Moves  [][3]int32 `json:"moves"`
}

type randomWalk struct {
	Name        string `json:"name"`
	Body        string `json:"body"`
	Seed        uint32 `json:"seed"`
	Solid       uint32 `json:"solid"`
	Things      uint32 `json:"things"`
	Levels      uint32 `json:"levels"`
	LevelHeight uint32 `json:"level_height"`
	Steps       int    `json:"steps"`
}

type expectedFile struct {
	Format string               `json:"format"`
	Cases  map[string][][]int64 `json:"cases"`
	Random map[string]walked    `json:"random_walks"`
}

type walked struct {
	Hash        uint32     `json:"hash"`
	Checkpoints [][3]int64 `json:"checkpoints"`
}

type groundFunc func(x, y int64) Tile

func (f groundFunc) WalkTile(x, y int64) Tile { return f(x, y) }

func readCases(t testing.TB) caseFile {
	t.Helper()
	data, err := os.ReadFile(filepath.Join("..", "..", "fixtures", "walk", "cases.json"))
	if err != nil {
		t.Fatal(err)
	}
	var file caseFile
	decoder := json.NewDecoder(bytes.NewReader(data))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(&file); err != nil {
		t.Fatal(err)
	}
	if file.Format != "tilewright.walk-cases/1" {
		t.Fatalf("format %q", file.Format)
	}
	return file
}

func (file caseFile) walker(t testing.TB, name string) Walker {
	t.Helper()
	body, ok := file.Bodies[name]
	if !ok {
		t.Fatalf("no body %q", name)
	}
	walker, err := New(Body(body))
	if err != nil {
		t.Fatal(err)
	}
	return walker
}

// ground is the case's rows, with solid tiles all around them.
func (file caseFile) ground(c walkCase) groundFunc {
	return func(x, y int64) Tile {
		x, y = x-c.Origin[0], y-c.Origin[1]
		if y < 0 || y >= int64(len(c.Rows)) || x < 0 || x >= int64(len(c.Rows[y])) {
			return Tile{Solid: true}
		}
		return Tile(file.Tiles[c.Rows[y][x:x+1]])
	}
}

func (file caseFile) run(t testing.TB, c walkCase) [][]int64 {
	walker, ground := file.walker(t, c.Body), file.ground(c)
	at := Position{X: c.Start[0], Y: c.Start[1]}
	var steps [][]int64
	for _, move := range c.Moves {
		for range move[2] {
			var touched []TileXY
			at, touched = walker.Step(ground, at, move[0], move[1])
			step := []int64{at.X, at.Y, int64(at.Z)}
			for _, tile := range touched {
				step = append(step, tile.X, tile.Y)
			}
			steps = append(steps, step)
		}
	}
	return steps
}

// tileHash and random are described in fixtures/walk/README.md.
func tileHash(seed uint32, x, y int64) uint32 {
	h := uint32(x)*0x9e3779b1 ^ uint32(y)*0x85ebca77 ^ seed
	h = (h ^ h>>15) * 0x2c1b3c6d
	h = (h ^ h>>12) * 0x297a2d39
	return h ^ h>>15
}

func (r randomWalk) WalkTile(x, y int64) Tile {
	h := tileHash(r.Seed, x, y)
	tile := Tile{Height: int32((h >> 20) % r.Levels * r.LevelHeight)}
	switch kind := h % 100; {
	case kind < r.Solid:
		tile.Solid = true
	case kind < r.Solid+r.Things:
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

// walk calls visit for every step of the walk.
func (r randomWalk) walk(walker Walker, visit func(i int, from, to Position, dx, dy int32, touched []TileXY)) {
	random := xorshift(r.Seed)
	var at Position
	var dx, dy int32
	var left uint32
	var ground Ground = r
	for i := range r.Steps {
		if i%500 == 0 {
			at.X = int64(random.next()%65536) - 32768
			at.Y = int64(random.next()%65536) - 32768
		}
		if left == 0 {
			dx = int32(random.next()%255) - 127
			dy = int32(random.next()%255) - 127
			left = 1 + random.next()%40
		}
		left--
		to, touched := walker.Step(ground, at, dx, dy)
		visit(i, at, to, dx, dy, touched)
		at = to
	}
}

func (r randomWalk) run(walker Walker) walked {
	result := walked{Hash: 2166136261}
	add := func(value int64) {
		result.Hash = (result.Hash ^ uint32(value)) * 16777619
	}
	r.walk(walker, func(i int, _, to Position, _, _ int32, touched []TileXY) {
		add(to.X)
		add(to.Y)
		add(int64(to.Z))
		for _, tile := range touched {
			add(tile.X)
			add(tile.Y)
		}
		if (i+1)%1000 == 0 {
			result.Checkpoints = append(result.Checkpoints, [3]int64{to.X, to.Y, int64(to.Z)})
		}
	})
	return result
}

func TestSharedCases(t *testing.T) {
	file := readCases(t)
	got := expectedFile{
		Format: "tilewright.walk-expected/1",
		Cases:  map[string][][]int64{},
		Random: map[string]walked{},
	}
	for _, c := range file.Cases {
		if _, twice := got.Cases[c.Name]; twice {
			t.Fatalf("two cases are named %q", c.Name)
		}
		got.Cases[c.Name] = file.run(t, c)
	}
	for _, r := range file.Random {
		if _, twice := got.Random[r.Name]; twice {
			t.Fatalf("two random walks are named %q", r.Name)
		}
		got.Random[r.Name] = r.run(file.walker(t, r.Body))
	}
	data := got.encode(t, file)
	path := filepath.Join("..", "..", "fixtures", "walk", "expected.json")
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
	if bytes.Equal(data, stored) {
		return
	}
	var want expectedFile
	if err := json.Unmarshal(stored, &want); err != nil {
		t.Fatal(err)
	}
	for name, steps := range got.Cases {
		if g, w := fmt.Sprint(steps), fmt.Sprint(want.Cases[name]); g != w {
			t.Errorf("%s:\n got %s\nwant %s", name, g, w)
		}
	}
	for name, r := range got.Random {
		w := want.Random[name]
		for i, checkpoint := range r.Checkpoints {
			if i >= len(w.Checkpoints) || checkpoint != w.Checkpoints[i] {
				t.Errorf("%s: differs between step %d and %d", name, i*1000, (i+1)*1000)
				break
			}
		}
	}
	t.Error("fixtures/walk/expected.json is not what the rule gives; see its README")
}

// encode writes one step or checkpoint list per line, in the order of the
// cases, so that a change is easy to read.
func (e expectedFile) encode(t testing.TB, file caseFile) []byte {
	t.Helper()
	compact := func(value any) []byte {
		data, err := json.Marshal(value)
		if err != nil {
			t.Fatal(err)
		}
		return data
	}
	var out bytes.Buffer
	fmt.Fprintf(&out, "{\n  \"format\": %s,\n  \"cases\": {", compact(e.Format))
	for i, c := range file.Cases {
		if i > 0 {
			out.WriteByte(',')
		}
		fmt.Fprintf(&out, "\n    %s: [", compact(c.Name))
		for j, step := range e.Cases[c.Name] {
			if j > 0 {
				out.WriteByte(',')
			}
			fmt.Fprintf(&out, "\n      %s", compact(step))
		}
		out.WriteString("\n    ]")
	}
	out.WriteString("\n  },\n  \"random_walks\": {")
	for i, r := range file.Random {
		if i > 0 {
			out.WriteByte(',')
		}
		w := e.Random[r.Name]
		fmt.Fprintf(&out, "\n    %s: {\n      \"hash\": %d,\n      \"checkpoints\": %s\n    }",
			compact(r.Name), w.Hash, compact(w.Checkpoints))
	}
	out.WriteString("\n  }\n}\n")
	return out.Bytes()
}
