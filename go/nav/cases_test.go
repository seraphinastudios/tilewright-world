// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

package nav

import (
	"bytes"
	"context"
	"encoding/json"
	"flag"
	"fmt"
	"os"
	"path/filepath"
	"testing"

	"github.com/seraphinastudios/tilewright-world/go/walk"
)

var update = flag.Bool("update", false, "write fixtures/nav/expected.json")

// The shared cases of fixtures/nav, which the JavaScript twin runs too.
type caseFile struct {
	Format string              `json:"format"`
	Tiles  map[string]caseTile `json:"tiles"`
	Bodies map[string]caseBody `json:"bodies"`
	Cases  []navCase           `json:"cases"`
	Random []randomSearch      `json:"random_searches"`
}

type caseTile struct {
	Height int32  `json:"height"`
	Solid  bool   `json:"solid"`
	Radius int32  `json:"radius"`
	Extra  uint16 `json:"extra"`
}

type caseBody struct {
	Radius   float64 `json:"radius"`
	Speed    float64 `json:"speed"`
	MaxClimb uint32  `json:"max_climb"`
}

type navCase struct {
	Name    string   `json:"name"`
	Outcome string   `json:"outcome"`
	Body    string   `json:"body"`
	From    [2]int64 `json:"from"`
	To      [2]int64 `json:"to"`
	Limit   int      `json:"limit"`
	Origin  [2]int64 `json:"origin"`
	Rows    []string `json:"rows"`
}

type randomSearch struct {
	Name        string `json:"name"`
	Body        string `json:"body"`
	Seed        uint32 `json:"seed"`
	Solid       uint32 `json:"solid"`
	Things      uint32 `json:"things"`
	Levels      uint32 `json:"levels"`
	LevelHeight uint32 `json:"level_height"`
	Unwelcome   uint32 `json:"unwelcome"`
	Span        uint32 `json:"span"`
	Limit       int    `json:"limit"`
	Searches    int    `json:"searches"`
}

type expectedFile struct {
	Format string              `json:"format"`
	Cases  map[string]found    `json:"cases"`
	Random map[string]searched `json:"random_searches"`
}

type found struct {
	Work   int        `json:"work"`
	Points [][3]int64 `json:"points"`
	Steps  int        `json:"steps"`
	End    [3]int64   `json:"end"`
}

type searched struct {
	Outcomes [3]int   `json:"outcomes"`
	Hashes   []uint32 `json:"hashes"`
}

func readCases(t testing.TB) caseFile {
	t.Helper()
	data, err := os.ReadFile(filepath.Join("..", "..", "fixtures", "nav", "cases.json"))
	if err != nil {
		t.Fatal(err)
	}
	var file caseFile
	decoder := json.NewDecoder(bytes.NewReader(data))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(&file); err != nil {
		t.Fatal(err)
	}
	if file.Format != "tilewright.nav-cases/1" {
		t.Fatalf("format %q", file.Format)
	}
	return file
}

func (file caseFile) body(t testing.TB, name string) walk.Body {
	t.Helper()
	body, ok := file.Bodies[name]
	if !ok {
		t.Fatalf("no body %q", name)
	}
	return walk.Body(body)
}

// tile is a tile of the case's rows, with solid tiles all around them.
func (file caseFile) tile(c navCase, x, y int64) caseTile {
	x, y = x-c.Origin[0], y-c.Origin[1]
	if y < 0 || y >= int64(len(c.Rows)) || x < 0 || x >= int64(len(c.Rows[y])) {
		return caseTile{Solid: true}
	}
	return file.Tiles[c.Rows[y][x:x+1]]
}

func (file caseFile) run(t testing.TB, c navCase, scratch *Scratch) found {
	t.Helper()
	finder, walker := newFinder(t, file.body(t, c.Body))
	ground := groundFunc(func(x, y int64) walk.Tile {
		tile := file.tile(c, x, y)
		return walk.Tile{Height: tile.Height, Solid: tile.Solid, Radius: tile.Radius}
	})
	from := walk.Position{X: c.From[0], Y: c.From[1]}
	path, err := finder.Find(context.Background(), ground, Query{
		From: from, To: walk.Position{X: c.To[0], Y: c.To[1]}, Limit: c.Limit,
		Extra: func(x, y int64) uint16 { return file.tile(c, x, y).Extra },
	}, scratch)
	if err != nil {
		t.Fatal(err)
	}
	if path.Outcome.String() != c.Outcome {
		t.Errorf("%s: %v, not %s", c.Name, path.Outcome, c.Outcome)
	}
	result := found{Work: path.Work, Points: [][3]int64{}}
	for _, p := range path.Points {
		result.Points = append(result.Points, [3]int64{p.X, p.Y, int64(p.Z)})
	}
	end, steps := walkPath(t, finder, walker, ground, from, path)
	result.Steps, result.End = steps, [3]int64{end.X, end.Y, int64(end.Z)}
	return result
}

// ground is described in fixtures/nav/README.md.
func (r randomSearch) ground() generated {
	return generated{Seed: r.Seed, Solid: r.Solid, Things: r.Things, Levels: r.Levels, LevelHeight: r.LevelHeight}
}

func (r randomSearch) run(t testing.TB, body walk.Body) searched {
	t.Helper()
	finder, walker := newFinder(t, body)
	random, ground, scratch := xorshift(r.Seed), r.ground(), new(Scratch)
	var extra func(x, y int64) uint16
	if r.Unwelcome > 0 {
		extra = func(x, y int64) uint16 { return uint16((ground.hash(x, y) >> 16) % 8 * r.Unwelcome) }
	}
	place := func() walk.Position {
		x := int64(random.next()%(r.Span*1024)) - int64(r.Span*512)
		return walk.Position{X: x, Y: int64(random.next()%(r.Span*1024)) - int64(r.Span*512)}
	}
	var result searched
	hash := uint32(2166136261)
	add := func(value int64) { hash = (hash ^ uint32(value)) * 16777619 }
	for i := range r.Searches {
		from, to := place(), place()
		path, err := finder.Find(context.Background(), ground, Query{From: from, To: to, Extra: extra, Limit: r.Limit}, scratch)
		if err != nil {
			t.Fatal(err)
		}
		if path.Work > r.Limit {
			t.Errorf("%s: work %d for a limit of %d", r.Name, path.Work, r.Limit)
		}
		result.Outcomes[path.Outcome-1]++
		end, steps := walkPath(t, finder, walker, ground, from, path)
		add(int64(path.Outcome))
		add(int64(path.Work))
		for _, p := range path.Points {
			add(p.X)
			add(p.Y)
			add(int64(p.Z))
		}
		add(int64(steps))
		add(end.X)
		add(end.Y)
		if (i+1)%50 == 0 {
			result.Hashes = append(result.Hashes, hash)
		}
	}
	return result
}

func TestSharedCases(t *testing.T) {
	file := readCases(t)
	got := expectedFile{
		Format: "tilewright.nav-expected/1",
		Cases:  map[string]found{},
		Random: map[string]searched{},
	}
	scratch := new(Scratch)
	for _, c := range file.Cases {
		if _, twice := got.Cases[c.Name]; twice {
			t.Fatalf("two cases are named %q", c.Name)
		}
		got.Cases[c.Name] = file.run(t, c, scratch)
	}
	for _, r := range file.Random {
		if _, twice := got.Random[r.Name]; twice {
			t.Fatalf("two random searches are named %q", r.Name)
		}
		got.Random[r.Name] = r.run(t, file.body(t, r.Body))
	}
	data := got.encode(t, file)
	path := filepath.Join("..", "..", "fixtures", "nav", "expected.json")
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
	for name, path := range got.Cases {
		if g, w := fmt.Sprint(path), fmt.Sprint(want.Cases[name]); g != w {
			t.Errorf("%s:\n got %s\nwant %s", name, g, w)
		}
	}
	for name, r := range got.Random {
		if g, w := fmt.Sprint(r), fmt.Sprint(want.Random[name]); g != w {
			t.Errorf("%s:\n got %s\nwant %s", name, g, w)
		}
	}
	t.Error("fixtures/nav/expected.json is not what the search gives; see its README")
}

// encode writes one path or list of hashes per line, in the order of the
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
		fmt.Fprintf(&out, "\n    %s:\n      %s", compact(c.Name), compact(e.Cases[c.Name]))
	}
	out.WriteString("\n  },\n  \"random_searches\": {")
	for i, r := range file.Random {
		if i > 0 {
			out.WriteByte(',')
		}
		fmt.Fprintf(&out, "\n    %s:\n      %s", compact(r.Name), compact(e.Random[r.Name]))
	}
	out.WriteString("\n  }\n}\n")
	return out.Bytes()
}
