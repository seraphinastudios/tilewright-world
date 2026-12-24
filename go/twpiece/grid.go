// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

package twpiece

import (
	"cmp"
	"slices"
)

// Chunks are 32 tiles wide, as pack format 1 requires.
const (
	chunkBits = 5
	chunkSize = 1 << chunkBits
	cells     = chunkSize * chunkSize
)

// flag is what walking and sight need to know about a tile.
type flag uint16

const (
	// hasGround: one can stand on it.
	hasGround flag = 1 << iota
	// hasSquare and hasRound: a body that fills it, or a round one.
	hasSquare
	hasRound
	hasDoor
	hasPassage
	isOpaque
	// hasRoof: a roof lies on it.
	hasRoof
	// isShown: rules send something of it.
	isShown
	// hasSky: its zone has a sky.
	hasSky
	// isExposed: that, and nothing covers it from above.
	isExposed
)

// place is a tile of a grid. The plane is an index.
type place struct {
	plane int32
	layer int32
	x, y  int64
}

type chunkKey struct {
	plane, layer int32
	cx, cy       int64
}

func (p place) key() chunkKey { return chunkKey{p.plane, p.layer, p.x >> chunkBits, p.y >> chunkBits} }
func (p place) tile() int     { return int(p.y&(chunkSize-1))<<chunkBits | int(p.x&(chunkSize-1)) }

func (k chunkKey) place(tile int) place {
	return place{k.plane, k.layer, k.cx<<chunkBits | int64(tile&(chunkSize-1)), k.cy<<chunkBits | int64(tile>>chunkBits)}
}

// Regions of tiles one can stand on.
const (
	regionNone     = 0
	regionOrdinary = 1
	// regionOutside is not reached, but all of it lies under the open sky.
	regionOutside = 2
	// regionRooms is the first hidden room's.
	regionRooms = 3
)

type chunk struct {
	key    chunkKey
	flags  [cells]flag
	region [cells]uint32
	// sent: the ordinary piece holds the tile.
	sent [cells]bool
	// open: the tile belongs to no region, and can be seen from one that
	// is sent.
	open [cells]bool
	// room is the last hidden room whose pieces hold the tile, plus one.
	room [cells]uint32
}

type grid struct {
	// chunks are in the order of the pack.
	chunks []*chunk
	byKey  map[chunkKey]*chunk
	// links are the ways that exits lead, visible ones only.
	links map[place][]place
}

func newGrid() *grid {
	return &grid{byKey: map[chunkKey]*chunk{}, links: map[place][]place{}}
}

func (g *grid) add(key chunkKey) *chunk {
	c := &chunk{key: key}
	g.chunks = append(g.chunks, c)
	g.byKey[key] = c
	return c
}

func (g *grid) at(p place) (*chunk, int) { return g.byKey[p.key()], p.tile() }

func (g *grid) flags(p place) flag {
	if c, tile := g.at(p); c != nil {
		return c.flags[tile]
	}
	return 0
}

// walkable: one can stand there, if need be by opening a door. Passages
// count as walls.
func (f flag) walkable() bool {
	return f&hasGround != 0 && f&(hasSquare|hasRound|hasPassage) == 0
}

// clear: one can see past it.
func (f flag) clear() bool {
	return f&hasGround != 0 && f&(isOpaque|hasPassage|hasDoor) == 0
}

// corner: there is a way past it diagonally, between two such tiles.
func (f flag) corner() bool {
	return f.walkable() || f&hasGround != 0 && f&(hasSquare|hasPassage) == 0
}

var around = [8][2]int64{{1, 0}, {0, 1}, {-1, 0}, {0, -1}, {1, 1}, {-1, 1}, {-1, -1}, {1, -1}}

func (p place) moved(by [2]int64) place { return place{p.plane, p.layer, p.x + by[0], p.y + by[1]} }

// sides are the two tiles that a diagonal step passes between.
func (g *grid) sides(p place, by [2]int64) (flag, flag) {
	return g.flags(p.moved([2]int64{by[0], 0})), g.flags(p.moved([2]int64{0, by[1]}))
}

// steps calls visit for each neighbour that one can walk to. Diagonally one
// gets between two round bodies, but not past a square one: with one free
// side, there is a way over that side.
func (g *grid) steps(p place, visit func(place)) {
	for _, by := range around {
		to := p.moved(by)
		if !g.flags(to).walkable() {
			continue
		}
		if by[0] != 0 && by[1] != 0 {
			if a, b := g.sides(p, by); !a.corner() || !b.corner() {
				continue
			}
		}
		visit(to)
	}
}

// cover sets isExposed: of the tiles above each other, only the highest
// that has ground or a roof, and those above it, have the sky over them.
func (g *grid) cover(sky func(*chunk, int) bool) {
	order := slices.Clone(g.chunks)
	slices.SortStableFunc(order, func(a, b *chunk) int { return cmp.Compare(b.key.layer, a.key.layer) })
	covered := map[chunkKey]*[cells]bool{}
	for _, c := range order {
		column := c.key
		column.layer = 0
		above := covered[column]
		if above == nil {
			above = &[cells]bool{}
			covered[column] = above
		}
		for tile := range c.flags {
			if sky(c, tile) {
				c.flags[tile] |= hasSky
				if !above[tile] {
					c.flags[tile] |= isExposed
				}
			}
			if c.flags[tile]&(hasGround|hasRoof) != 0 {
				above[tile] = true
			}
		}
	}
}

// holes calls visit for each tile that is left out only because something
// covers it that is left out too. Nobody sees what covers it, so it looks
// like a hole.
func (g *grid) holes(visit func(place)) {
	order := slices.Clone(g.chunks)
	slices.SortStableFunc(order, func(a, b *chunk) int { return cmp.Compare(b.key.layer, a.key.layer) })
	covered := map[chunkKey]*[cells]bool{}
	for _, c := range order {
		column := c.key
		column.layer = 0
		above := covered[column]
		if above == nil {
			above = &[cells]bool{}
			covered[column] = above
		}
		for tile, f := range c.flags {
			sent := c.sent[tile] || f.roofOnly()
			if !sent && !above[tile] && f&hasSky != 0 && f&(isShown|hasGround) != 0 {
				visit(c.key.place(tile))
			}
			if sent && f&(hasGround|hasRoof) != 0 {
				above[tile] = true
			}
		}
	}
}

// roofOnly: when the tile is left out, its roof is sent all the same.
func (f flag) roofOnly() bool { return f&(hasRoof|isExposed) == hasRoof|isExposed }

// underSky: the tile and everything on it can be seen from afar. Ground
// below a roof on the same tile cannot.
func (f flag) underSky() bool {
	return f&isExposed != 0 && f&(hasGround|hasRoof) != hasGround|hasRoof
}

// ordinary finds what can be reached from the starts, and marks it and all
// that is seen from there or lies under the open sky as sent.
func (g *grid) ordinary(starts []place) {
	var found []place
	enter := func(p place) {
		c, tile := g.at(p)
		if c != nil && c.flags[tile].walkable() && c.region[tile] == regionNone {
			c.region[tile] = regionOrdinary
			found = append(found, p)
		}
	}
	for _, start := range starts {
		enter(start)
	}
	for next := 0; next < len(found); next++ {
		p := found[next]
		g.steps(p, enter)
		for _, to := range g.links[p] {
			enter(to)
		}
	}
	for _, c := range g.chunks {
		for tile, f := range c.flags {
			if f.underSky() {
				c.sent[tile] = true
				if c.region[tile] == regionNone && f.clear() {
					found = append(found, c.key.place(tile))
				}
			}
		}
	}
	for _, p := range found {
		c, tile := g.at(p)
		c.sent[tile] = true
	}
	g.see(found, func(c *chunk, tile int) bool {
		marked := !c.sent[tile]
		c.sent[tile] = true
		return marked
	}, func(p place) {
		c, tile := g.at(p)
		c.open[tile] = true
	})
}

// see marks what can be seen from the given tiles and cannot be stood on:
// up to and including the first wall, closed door or tile without ground.
// mark returns false for a tile that is not to be looked past, because that
// was done before. Tiles one can stand on are not marked, but given to past.
func (g *grid) see(from []place, mark func(*chunk, int) bool, past func(place)) {
	queue := slices.Clone(from)
	for len(queue) > 0 {
		p := queue[len(queue)-1]
		queue = queue[:len(queue)-1]
		for _, by := range around {
			to := p.moved(by)
			c, tile := g.at(to)
			if c == nil || c.flags[tile]&(isShown|hasGround) == 0 {
				continue
			}
			f := c.flags[tile]
			wall := f&hasPassage != 0 || f&(isOpaque|hasSquare) == isOpaque|hasSquare && f&hasDoor == 0
			if !wall && by[0] != 0 && by[1] != 0 {
				// Between two walls that meet at a corner nothing is seen
				// but the wall that closes the corner.
				if a, b := g.sides(p, by); !a.clear() && !b.clear() {
					continue
				}
			}
			if f.walkable() && f&hasDoor == 0 {
				past(to)
				continue
			}
			if mark(c, tile) && f.clear() {
				queue = append(queue, to)
			}
		}
	}
}

// room is a hidden room.
type room struct {
	// tiles are those one can stand on that no ordinary piece holds.
	tiles []place
	// open: one of them can be seen from an ordinary place.
	open bool
	// passages are the tiles of passages that border on it, and those
	// that go on from them.
	passages []place
	// chunks are those that hold a tile of the room's pieces.
	chunks map[*chunk]bool
}

// eachRoom divides what can be walked on and is not reached into rooms, and
// calls visit for each while its tiles are marked in chunk.room. What
// belongs together is what one can walk to without a passage or hidden
// exit, whichever way exits lead, and what can be seen from there. A part
// of a room may lie under the open sky, and is sent.
func (g *grid) eachRoom(visit func(room) error) error {
	unreached := func(p place) bool {
		c, tile := g.at(p)
		return c != nil && c.region[tile] != regionOrdinary && c.flags[tile].walkable()
	}
	both := map[place][]place{}
	for from, list := range g.links {
		for _, to := range list {
			if unreached(from) && unreached(to) {
				both[from] = append(both[from], to)
				both[to] = append(both[to], from)
			}
		}
	}
	rooms := uint32(0)
	for _, c := range g.chunks {
		for tile, f := range c.flags {
			if c.region[tile] != regionNone || !f.walkable() {
				continue
			}
			region := regionRooms + rooms
			r := room{chunks: map[*chunk]bool{}}
			hold := func(c *chunk, tile int) bool {
				if c.room[tile] == rooms+1 {
					return false
				}
				c.room[tile] = rooms + 1
				r.chunks[c] = true
				if c.flags[tile]&hasPassage != 0 {
					r.passages = append(r.passages, c.key.place(tile))
				}
				return true
			}
			var found []place
			enter := func(p place) {
				c, tile := g.at(p)
				if c == nil || c.region[tile] != regionNone || !c.flags[tile].walkable() {
					return
				}
				c.region[tile] = region
				found = append(found, p)
				if !c.sent[tile] {
					hold(c, tile)
					r.open = r.open || c.open[tile]
					r.tiles = append(r.tiles, p)
				}
			}
			// What lies in an ordinary piece is not looked past, and only
			// its walls are held as well.
			mark := func(c *chunk, tile int) bool {
				if c.sent[tile] && c.flags[tile].clear() {
					return false
				}
				return hold(c, tile)
			}
			enter(c.key.place(tile))
			walked, seen := 0, 0
			for walked < len(found) || seen < len(r.tiles) {
				for ; walked < len(found); walked++ {
					g.steps(found[walked], enter)
					for _, to := range both[found[walked]] {
						enter(to)
					}
				}
				from := r.tiles[seen:]
				seen = len(r.tiles)
				g.see(from, mark, enter)
			}
			if len(r.tiles) == 0 {
				for _, p := range found {
					c, tile := g.at(p)
					c.region[tile] = regionOutside
				}
				continue
			}
			// A passage may be several tiles thick.
			for next := 0; next < len(r.passages); next++ {
				for _, by := range around {
					if c, tile := g.at(r.passages[next].moved(by)); c != nil && c.flags[tile]&hasPassage != 0 {
						hold(c, tile)
					}
				}
			}
			rooms++
			if err := visit(r); err != nil {
				return err
			}
		}
	}
	return nil
}
