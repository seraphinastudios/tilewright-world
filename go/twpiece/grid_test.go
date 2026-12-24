// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

package twpiece

import (
	"slices"
	"strings"
	"testing"
)

// signs are the tiles of a drawn grid. A space is a tile with nothing.
var signs = map[rune]flag{
	'.': hasGround,
	'S': hasGround,
	'#': hasGround | hasSquare | isOpaque | isShown,
	'%': hasGround | hasPassage | isOpaque | isShown,
	'D': hasGround | hasDoor | isOpaque | isShown,
	'~': hasGround | hasSquare | isShown,
	'o': hasGround | hasRound | isShown,
	'x': hasGround | hasRound | isOpaque | isShown,
	'^': hasRoof | isShown,
	'A': hasGround | hasRoof | isShown,
	' ': 0,
}

// rows splits a picture that begins on the line after its quote.
func rows(picture string) []string {
	return strings.Split(strings.TrimSuffix(strings.TrimPrefix(picture, "\n"), "\n"), "\n")
}

// drawnGrid has one plane, with layers from 0 up. sky says whether its zone
// has one.
func drawnGrid(t *testing.T, sky bool, layers ...string) (*grid, []place) {
	t.Helper()
	g := newGrid()
	var starts []place
	for layer, picture := range layers {
		for y, row := range rows(picture) {
			for x, sign := range row {
				f, ok := signs[sign]
				if !ok {
					t.Fatalf("unknown sign %q", sign)
				}
				p := place{0, int32(layer), int64(x), int64(y)}
				c := g.byKey[p.key()]
				if c == nil {
					c = g.add(p.key())
				}
				c.flags[p.tile()] = f
				if sign == 'S' {
					starts = append(starts, p)
				}
			}
		}
	}
	g.cover(func(*chunk, int) bool { return sky })
	return g, starts
}

// seen draws a layer again: what an ordinary piece holds as '+', a hidden
// room as 'a', 'b' and so on, and everything else as '-'.
func seen(t *testing.T, g *grid, layer int32, like string) (string, []room) {
	t.Helper()
	var rooms []room
	if err := g.eachRoom(func(r room) error {
		rooms = append(rooms, r)
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	var out strings.Builder
	for y, row := range rows(like) {
		for x := range row {
			c, tile := g.at(place{0, layer, int64(x), int64(y)})
			switch {
			case c.region[tile] >= regionRooms:
				out.WriteRune('a' + rune(c.region[tile]-regionRooms))
			case c.sent[tile]:
				out.WriteByte('+')
			default:
				out.WriteByte('-')
			}
		}
		out.WriteByte('\n')
	}
	return out.String(), rooms
}

func TestRooms(t *testing.T) {
	// links go from a tile of layer 0 to another.
	type link struct{ fromX, fromY, toX, toY int64 }
	tests := []struct {
		name  string
		sky   bool
		links []link
		// in holds the layers; want is layer 0.
		in   []string
		want string
		open []bool
	}{
		{name: "behind a passage", open: []bool{false}, in: []string{`
#########
#S..#...#
#...%...#
#...#...#
#########`}, want: `
+++++----
+++++aaa-
+++++aaa-
+++++aaa-
+++++----`},
		{name: "behind a door", in: []string{`
#######
#S.D..#
#######`}, want: `
+++++++
+++++++
+++++++`},
		{name: "a passage behind a door behind a passage", open: []bool{false, false}, in: []string{`
S%.D.%.`}, want: `
++aaa-b`},
		{name: "rock is left out", in: []string{`
######
###S##
######
######`}, want: `
--+++-
--+++-
--+++-
------`},
		{name: "ground that meets the room at a corner of walls", open: []bool{false}, in: []string{`
S.#..
..#..
##...
.....`}, want: `
+++aa
+++aa
++aaa
aaaaa`},
		{name: "a door at a corner of walls", open: []bool{false}, in: []string{`
S.#.
..#.
##D.
....`}, want: `
+++a
+++a
++aa
aaaa`},
		{name: "a corner made of nothing", open: []bool{false}, in: []string{`
S. .
.. .
  ..`}, want: `
++-a
++-a
--aa`},
		{name: "something opaque in a hidden corner is not a wall", open: []bool{false}, in: []string{`
S.#..
..#..
##x..
.....`}, want: `
+++aa
+++aa
++-aa
aaaaa`},
		{name: "a thick passage", open: []bool{false}, in: []string{`
S%%%.`}, want: `
++--a`},
		{name: "between two trees", in: []string{`
S.o..
..o..
oo...
.....`}, want: `
+++++
+++++
+++++
+++++`},
		{name: "past a tree and a wall one sees, but does not walk", open: []bool{true}, in: []string{`
S.o#
..o.
#o.#
####`}, want: `
++++
+++a
++++
++++`},
		{name: "an island in the water", open: []bool{true}, in: []string{`
#######
#S~~~.#
#~~~~~#
#######`}, want: `
++++++-
+++++a+
+++++++
+++++++`},
		{name: "two banks of hidden water are one room", open: []bool{false, false}, in: []string{`
S%.~~.%.`}, want: `
++a--a-b`},
		{name: "exits lead one way", links: []link{{1, 0, 4, 0}}, in: []string{`
S.# .# .`}, open: []bool{false}, want: `
+++-++-a`},
		{name: "rooms joined by exits, whichever way", links: []link{{7, 0, 4, 0}}, in: []string{`
S.# .# .`}, open: []bool{false}, want: `
+++-a--a`},
		{name: "an exit into rock leads nowhere", links: []link{{1, 0, 2, 0}, {1, 0, 900, 900}}, in: []string{`
S.#.`}, open: []bool{false}, want: `
+++a`},
		{name: "everything under the open sky is sent", sky: true, in: []string{`
S.###..
..###..
..###..`}, want: `
+++++++
+++++++
+++++++`},
		{name: "a room under a roof, and one under a floor", sky: true, open: []bool{false, false}, in: []string{`
S.###.###...
..#.#.#.#...
..###.###...`, `

   ^   .
`}, want: `
++++++++++++
+++a+++b++++
++++++++++++`},
		{name: "part of a room under the open sky", sky: true, open: []bool{true}, in: []string{`
S#####
.#...#
.#####`, `

   ^^
`}, want: `
++++++
++aaa+
++++++`},
		{name: "under a roof on its own tile", sky: true, open: []bool{false}, in: []string{`
S.###
..#A#
..###`}, want: `
+++++
+++a+
+++++`},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			g, starts := drawnGrid(t, test.sky, test.in...)
			for _, l := range test.links {
				from := place{0, 0, l.fromX, l.fromY}
				g.links[from] = append(g.links[from], place{0, 0, l.toX, l.toY})
			}
			g.ordinary(starts)
			got, rooms := seen(t, g, 0, test.in[0])
			if want := strings.TrimLeft(test.want, "\n") + "\n"; got != want {
				t.Errorf("got\n%swant\n%s", got, want)
			}
			var open []bool
			for _, r := range rooms {
				open = append(open, r.open)
			}
			if !slices.Equal(open, test.open) {
				t.Errorf("open rooms %v, want %v", open, test.open)
			}
		})
	}
}

// A wall between an ordinary place and a hidden room belongs to both, and
// the room's far walls only to the room.
func TestSharedWall(t *testing.T) {
	g, starts := drawnGrid(t, false, `
#######
#S.%..#
#######`)
	g.ordinary(starts)
	if err := g.eachRoom(func(r room) error {
		for x, want := range map[int64][2]bool{0: {true, false}, 3: {true, true}, 6: {false, true}} {
			c, tile := g.at(place{0, 0, x, 1})
			if got := [2]bool{c.sent[tile], c.room[tile] == 1}; got != want {
				t.Errorf("tile %d is held by the ordinary piece and the room's: %v, want %v", x, got, want)
			}
		}
		return nil
	}); err != nil {
		t.Fatal(err)
	}
}

// Every tile of a thick passage is in some piece, so that a player sees what
// they walk through.
func TestThickPassage(t *testing.T) {
	g, starts := drawnGrid(t, false, "S%%%.")
	g.ordinary(starts)
	if err := g.eachRoom(func(r room) error {
		c, _ := g.at(place{})
		if got := c.room[:5]; !slices.Equal(got, []uint32{0, 1, 1, 1, 1}) {
			t.Errorf("the room holds %v", got)
		}
		return nil
	}); err != nil {
		t.Fatal(err)
	}
}

// A hidden loft covers a yard. That leaves a hole, which is reported.
func TestHoles(t *testing.T) {
	yard, loft := "S.##.", "    ."
	for _, test := range []struct {
		name string
		loft bool
		want []place
	}{{"nothing above", false, nil}, {"a loft without a sky", true, []place{{0, 0, 4, 0}}}} {
		layers := []string{yard}
		if test.loft {
			layers = append(layers, loft)
		}
		g, starts := drawnGrid(t, false, layers...)
		g.cover(func(c *chunk, _ int) bool { return c.key.layer == 0 })
		g.ordinary(starts)
		var got []place
		g.holes(func(p place) { got = append(got, p) })
		if !slices.Equal(got, test.want) {
			t.Errorf("%s: holes %v, want %v", test.name, got, test.want)
		}
	}
}
