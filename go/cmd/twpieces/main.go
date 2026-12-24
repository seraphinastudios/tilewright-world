// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Command twpieces cuts a content pack into pieces by a game's rules, and
// says how large they are and which rooms are hidden.
//
//	twpieces -rules rules.json [-out DIRECTORY] [-near PLANE,LAYER,X,Y] world.twpack
//
// With -out it writes every piece to DIRECTORY/<name>, and an index.json
// that says where each belongs. The list of hidden rooms and the index name
// the game's secrets.
package main

import (
	"bytes"
	"compress/gzip"
	"context"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"maps"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/seraphinastudios/tilewright-world/go/twpack"
	"github.com/seraphinastudios/tilewright-world/go/twpiece"
)

func main() {
	if err := run(context.Background(), os.Args[1:], os.Stdout, os.Stderr); err != nil {
		if errors.Is(err, flag.ErrHelp) {
			os.Exit(2)
		}
		fmt.Fprintln(os.Stderr, "twpieces:", err)
		os.Exit(1)
	}
}

// reach is how many chunks each way, and layers up and down, -near lists.
const (
	reachChunks = 2
	reachLayers = 6
)

func run(ctx context.Context, arguments []string, out, usage io.Writer) error {
	flags := flag.NewFlagSet("twpieces", flag.ContinueOnError)
	flags.SetOutput(usage)
	flags.Usage = func() {
		fmt.Fprintln(usage, "usage: twpieces -rules rules.json [-out DIRECTORY] [-near PLANE,LAYER,X,Y] world.twpack")
		flags.PrintDefaults()
	}
	rulesPath := flags.String("rules", "", "the game's piece `rules`, a JSON file")
	directory := flags.String("out", "", "write the pieces and index.json to this new `directory`")
	near := flags.String("near", "", "list only what is around this `tile`: PLANE,LAYER,X,Y")
	if err := flags.Parse(arguments); err != nil {
		return err
	}
	if flags.NArg() != 1 || *rulesPath == "" {
		flags.Usage()
		return flag.ErrHelp
	}
	var around *twpiece.Tile
	if *near != "" {
		tile, err := parseTile(*near)
		if err != nil {
			return err
		}
		around = &tile
	}
	document, err := os.ReadFile(*rulesPath)
	if err != nil {
		return err
	}
	rules, err := twpiece.ParseRules(document)
	if err != nil {
		return err
	}
	pack, err := twpack.Open(ctx, flags.Arg(0), twpack.Limits{})
	if err != nil {
		return err
	}
	defer pack.Close()
	if _, err := pack.Verify(ctx, twpack.Limits{}); err != nil {
		return err
	}
	start := time.Now()
	world, err := twpiece.Cut(ctx, pack, rules)
	if err != nil {
		return err
	}
	fmt.Fprintf(out, "cut in %d ms\n", time.Since(start).Milliseconds())
	if *directory != "" {
		if err := write(*directory, world); err != nil {
			return err
		}
	}
	return describe(out, world, around)
}

func parseTile(text string) (twpiece.Tile, error) {
	parts := strings.Split(text, ",")
	if len(parts) != 4 {
		return twpiece.Tile{}, errors.New("a tile is PLANE,LAYER,X,Y")
	}
	layer, errLayer := strconv.ParseInt(parts[1], 10, 32)
	x, errX := strconv.ParseInt(parts[2], 10, 64)
	y, errY := strconv.ParseInt(parts[3], 10, 64)
	return twpiece.Tile{Plane: parts[0], Layer: int32(layer), X: x, Y: y}, errors.Join(errLayer, errX, errY)
}

func isNear(p twpiece.Position, tile *twpiece.Tile) bool {
	return tile == nil || p.Plane == tile.Plane &&
		max(p.Layer-tile.Layer, tile.Layer-p.Layer) <= reachLayers &&
		max(p.CX-tile.X>>5, tile.X>>5-p.CX) <= reachChunks &&
		max(p.CY-tile.Y>>5, tile.Y>>5-p.CY) <= reachChunks
}

func describe(out io.Writer, world *twpiece.World, around *twpiece.Tile) error {
	var ordinary, hidden []twpiece.Name
	for _, placed := range world.Pieces {
		if isNear(placed.Position, around) {
			ordinary = append(ordinary, placed.Name)
		}
	}
	type entry struct {
		index int
		room  twpiece.Room
	}
	var rooms []entry
	tiles := 0
	for i, room := range world.Rooms {
		if !slices.ContainsFunc(room.Pieces, func(p twpiece.Placed) bool { return isNear(p.Position, around) }) {
			continue
		}
		rooms = append(rooms, entry{i, room})
		tiles += room.Tiles
		for _, placed := range room.Pieces {
			hidden = append(hidden, placed.Name)
		}
	}
	if err := sizes(out, "ordinary", world, ordinary); err != nil {
		return err
	}
	if err := sizes(out, "hidden rooms'", world, hidden); err != nil {
		return err
	}
	fmt.Fprintf(out, "hidden rooms: %d, with %d tiles to stand on\n", len(rooms), tiles)
	for _, e := range rooms {
		note := ""
		if e.room.Open {
			note = ", can be seen from outside"
		}
		fmt.Fprintf(out, "  room %d at %s: %d tiles, %d pieces%s\n", e.index, tileText(e.room.First), e.room.Tiles, len(e.room.Pieces), note)
	}
	report := &world.Report
	fmt.Fprintf(out, "in the whole pack: %d tiles to stand on, %d reached, %d passages, %d tiles left out\n",
		report.Walkable, report.Reached, report.Passages, report.LeftOut)
	fmt.Fprintln(out, "objects by kind, sent of all:")
	for _, kind := range slices.Sorted(maps.Keys(report.Kinds)) {
		count := report.Kinds[kind]
		fmt.Fprintf(out, "  %s: %d of %d\n", kind, count.Shown, count.All)
	}
	for _, field := range report.UnusedFields {
		fmt.Fprintf(out, "warning: the rules name the field %s, which nothing in the pack has\n", field)
	}
	for _, tile := range report.Telltales {
		fmt.Fprintf(out, "warning: the tile of the passage at %s is like that of no wall\n", tileText(tile))
	}
	for _, tile := range report.BlockedExits {
		fmt.Fprintf(out, "warning: the exit at %s is on a tile nobody can stand on, or leads to one\n", tileText(tile))
	}
	for _, tile := range report.Gaps {
		fmt.Fprintf(out, "warning: the passage at %s is in no piece, being too thick\n", tileText(tile))
	}
	if count := len(report.Holes); count > 0 {
		fmt.Fprintf(out, "warning: %d tiles below the open sky are left out because of something above them that is left out too, the first at %s\n",
			count, tileText(report.Holes[0]))
	}
	return nil
}

func tileText(t twpiece.Tile) string {
	return fmt.Sprintf("%s,%d,%d,%d", t.Plane, t.Layer, t.X, t.Y)
}

// sizes describes pieces; each content counts once in the total, as a
// browser fetches it once.
func sizes(out io.Writer, what string, world *twpiece.World, names []twpiece.Name) error {
	places := len(names)
	slices.SortFunc(names, func(a, b twpiece.Name) int { return bytes.Compare(a[:], b[:]) })
	names = slices.Compact(names)
	if len(names) == 0 {
		fmt.Fprintf(out, "%s pieces: none\n", what)
		return nil
	}
	var plain, packed []int
	for _, name := range names {
		data := world.Data(name)
		var buffer bytes.Buffer
		writer := gzip.NewWriter(&buffer)
		if _, err := writer.Write(data); err != nil {
			return err
		}
		if err := writer.Close(); err != nil {
			return err
		}
		plain, packed = append(plain, len(data)), append(packed, buffer.Len())
	}
	fmt.Fprintf(out, "%s pieces: %d places, %d different\n", what, places, len(names))
	for _, list := range []struct {
		name  string
		sizes []int
	}{{"plain", plain}, {"gzip", packed}} {
		slices.Sort(list.sizes)
		sum := 0
		for _, size := range list.sizes {
			sum += size
		}
		at := func(percent int) int { return list.sizes[(len(list.sizes)-1)*percent/100] }
		fmt.Fprintf(out, "  %s bytes: half up to %d, 95%% up to %d, largest %d, together %d\n", list.name, at(50), at(95), at(100), sum)
	}
	return nil
}

type indexPiece struct {
	Name  string `json:"name"`
	Plane string `json:"plane"`
	Layer int32  `json:"layer"`
	CX    int64  `json:"cx"`
	CY    int64  `json:"cy"`
}

type indexRoom struct {
	First  twpiece.Tile `json:"first"`
	Tiles  int          `json:"tiles"`
	Open   bool         `json:"open"`
	Pieces []indexPiece `json:"pieces"`
}

type index struct {
	Pieces []indexPiece `json:"pieces"`
	Rooms  []indexRoom  `json:"rooms"`
}

func write(directory string, world *twpiece.World) error {
	if err := os.Mkdir(directory, 0o755); err != nil {
		return err
	}
	contents := index{Rooms: []indexRoom{}}
	list := func(placed []twpiece.Placed) ([]indexPiece, error) {
		out := []indexPiece{}
		for _, p := range placed {
			out = append(out, indexPiece{p.Name.String(), p.Plane, p.Layer, p.CX, p.CY})
			if err := os.WriteFile(filepath.Join(directory, p.Name.String()), world.Data(p.Name), 0o644); err != nil {
				return nil, err
			}
		}
		return out, nil
	}
	var err error
	if contents.Pieces, err = list(world.Pieces); err != nil {
		return err
	}
	for _, room := range world.Rooms {
		pieces, err := list(room.Pieces)
		if err != nil {
			return err
		}
		contents.Rooms = append(contents.Rooms, indexRoom{room.First, room.Tiles, room.Open, pieces})
	}
	data, err := json.MarshalIndent(contents, "", "  ")
	if err != nil {
		return err
	}
	return os.WriteFile(filepath.Join(directory, "index.json"), append(data, '\n'), 0o644)
}
