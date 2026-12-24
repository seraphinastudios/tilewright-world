// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

package nav

import (
	"math"

	"github.com/seraphinastudios/tilewright-world/go/walk"
)

// A tile that the search asked the game about. Tiles are counted from the one
// the search starts in.
type tile struct {
	x, y   int32
	height int32
	radius int32
	extra  int32
	solid  bool
	room   int32 // index of its room, or -1
	slot   int32 // where the table holds it
}

// The sides of a room and of a quarter, clockwise. Side i is between the
// corners i and i+1; corner 0 is where west and north meet.
const (
	north = iota
	east
	south
	west
)

// The kinds of openings: those that keep clear of everything; those for a
// body that is still partly on high ground it stepped down from; and the part
// of either next to a corner, over which a body gets from one high tile to
// another across the corner of a low one.
const (
	settled = iota
	loose
	brink
	kinds

	// The kinds that a quarter keeps.
	stored = 2
)

// A round thing or the corner of a square, as seen from a room: where the
// body's centre must not be, a circle around (x, y).
type circle struct {
	x, y, keep int64
}

// A room is a tile a body's centre can be in, with what blocks there. Its
// coordinates are units from the tile's low corner.
type room struct {
	x, y   int32
	height int32
	extra  int32
	// Which of the nine tiles around are solid, and which others are too
	// high to step on. Bit 4 is the tile itself.
	solid, high uint16
	circles     [9]circle
	count       int32
	// Nothing blocks anywhere in the room.
	open bool
	// Some of the tiles around are too high to step on from others.
	steep bool
	// The quarters have been worked out.
	shaped   bool
	quarters [4]quarter
	nodes    [4 * 4 * kinds]node
}

// A quarter of a room, split in its middle. Everything that blocks in a
// quarter reaches into it over a corner, which keeps the shapes simple: each
// side has at most one opening, and whether two openings are connected
// depends only on which corners are.
type quarter struct {
	// The openings of each side: whole units from low to high, along x or
	// y. None if low > high.
	low, high [stored][4]int32
	// Bit 4*i+j says that the openings of sides i and j are connected.
	links [stored]uint16
}

const allLinks = 0xffff

// A node of the search: a quarter entered over one side.
type node struct {
	cost   int64
	parent int32
	x, y   int32 // the place on the side, in units from the start's tile
	state  uint8
}

const (
	unseen = iota
	seen
	done
	banned // the walker did not get here
)

// tileAt returns the index of a tile.
func (s *search) tileAt(x, y int32) int32 {
	if len(s.table) < 2*(len(s.tiles)+1) {
		s.grow()
	}
	slot := s.lookup(x, y)
	if i := s.table[slot]; s.holds(slot, i) {
		return i
	}
	wide, high := s.tileX+int64(x), s.tileY+int64(y)
	given := s.ground.WalkTile(wide, high)
	t := tile{
		x: x, y: y, height: given.Height, solid: given.Solid, room: -1, slot: slot,
		radius: min(max(given.Radius, 0), walk.UnitsPerTile*walk.MaxThingRadius),
	}
	if s.query.Extra != nil {
		t.extra = int32(s.query.Extra(wide, high))
	}
	s.table[slot] = int32(len(s.tiles))
	s.tiles = append(s.tiles, t)
	return int32(len(s.tiles) - 1)
}

// tile returns a tile. It may move the others, so earlier pointers to tiles
// are not to be used after it, and likewise with room.
func (s *search) tile(x, y int32) *tile {
	i := s.tileAt(x, y)
	return &s.tiles[i]
}

func (s *search) room(x, y int32) *room {
	i := s.roomAt(x, y)
	return &s.rooms[i]
}

// holds says whether a slot of the table is in use. What earlier searches
// left there is not, so the table need not be cleared.
func (s *search) holds(slot, i int32) bool {
	return int(i) < len(s.tiles) && s.tiles[i].slot == slot
}

// lookup returns the slot that holds a tile or where it belongs.
func (s *search) lookup(x, y int32) int32 {
	h := uint32(x)*0x9e3779b1 ^ uint32(y)*0x85ebca77
	h ^= h >> 15
	for mask := uint32(len(s.table) - 1); ; h++ {
		slot := int32(h & mask)
		i := s.table[slot]
		if !s.holds(slot, i) || s.tiles[i].x == x && s.tiles[i].y == y {
			return slot
		}
	}
}

func (s *search) grow() {
	s.table = make([]int32, max(256, 2*len(s.table)))
	for i := range s.tiles {
		s.tiles[i].slot = -1
	}
	for i := range s.tiles {
		slot := s.lookup(s.tiles[i].x, s.tiles[i].y)
		s.table[slot], s.tiles[i].slot = int32(i), slot
	}
}

// roomAt returns the index of a tile's room.
func (s *search) roomAt(x, y int32) int32 {
	own := s.tileAt(x, y)
	if i := s.tiles[own].room; i >= 0 {
		return i
	}
	index := int32(len(s.rooms))
	if int(index) < cap(s.rooms) {
		s.rooms = s.rooms[:index+1]
		s.rooms[index] = room{}
	} else {
		s.rooms = append(s.rooms, room{})
	}
	s.tiles[own].room = index
	r := &s.rooms[index]
	r.x, r.y = x, y
	r.height, r.extra = s.tiles[own].height, s.tiles[own].extra
	lowest, highest := int64(r.height), int64(r.height)
	for k := range 9 {
		dx, dy := int64(k%3-1), int64(k/3-1)
		t := s.tile(x+int32(dx), y+int32(dy))
		if t.solid {
			r.solid |= 1 << k
		} else {
			lowest, highest = min(lowest, int64(t.height)), max(highest, int64(t.height))
		}
		if !t.solid && int64(t.height)-int64(r.height) > s.finder.climb {
			r.high |= 1 << k
		}
		if t.radius > 0 {
			c := circle{x: dx*unit + half, y: dy*unit + half, keep: s.finder.radius + int64(t.radius)}
			awayX, awayY := abs(dx)*half, abs(dy)*half
			if awayX*awayX+awayY*awayY < c.keep*c.keep {
				r.circles[r.count] = c
				r.count++
			}
		}
	}
	r.steep = highest-lowest > s.finder.climb
	r.open = r.solid == 0 && r.high == 0 && r.count == 0
	return index
}

// squareDistance is the square of the distance from a point of a room to the
// tile k around it.
func squareDistance(k int, x, y int64) int64 {
	var dx, dy int64
	switch k % 3 {
	case 0:
		dx = x
	case 2:
		dx = unit - x
	}
	switch k / 3 {
	case 0:
		dy = y
	case 2:
		dy = unit - y
	}
	return dx*dx + dy*dy
}

// clearOf says whether a point keeps its distance from the tiles of a mask.
func (s *search) clearOf(mask uint16, x, y int64) bool {
	for k := 0; mask != 0; k, mask = k+1, mask>>1 {
		if mask&1 != 0 && squareDistance(k, x, y) < s.finder.radius*s.finder.radius {
			return false
		}
	}
	return true
}

// free says whether a body can be at a point, in units from the start's
// tile. It may still be partly on high ground.
func (s *search) free(x, y int64) bool {
	r := s.room(int32(x>>10), int32(y>>10))
	if r.open {
		return true
	}
	x, y = x&(unit-1), y&(unit-1)
	if !s.clearOf(r.solid, x, y) {
		return false
	}
	for _, c := range r.circles[:r.count] {
		if dx, dy := x-c.x, y-c.y; dx*dx+dy*dy < c.keep*c.keep {
			return false
		}
	}
	return true
}

// settled says whether a body can be at a point and stay clear of high ground
// too.
func (s *search) settled(x, y int64) bool {
	return s.free(x, y) && s.clearOf(s.room(int32(x>>10), int32(y>>10)).high, x&(unit-1), y&(unit-1))
}

// shape works out a room's quarters.
func (s *search) shape(r *room) {
	r.shaped = true
	for q := range r.quarters {
		quarter := &r.quarters[q]
		s.shapeQuarter(r, quarter, int64(q&1)*half, int64(q>>1)*half, settled, r.solid|r.high)
		if r.high == 0 {
			quarter.low[loose], quarter.high[loose] = quarter.low[settled], quarter.high[settled]
			quarter.links[loose] = quarter.links[settled]
		} else {
			s.shapeQuarter(r, quarter, int64(q&1)*half, int64(q>>1)*half, loose, r.solid)
		}
	}
}

func (s *search) shapeQuarter(r *room, quarter *quarter, x0, y0 int64, kind int, squares uint16) {
	x1, y1 := x0+half, y0+half
	low := [4]int64{x0, y0, x0, y0}
	high := [4]int64{x1, y1, x1, y1}
	corners := [4][2]int64{{x0, y0}, {x1, y0}, {x1, y1}, {x0, y1}}
	// For each corner that is blocked, the corners that hang together with
	// it, as bits.
	var joined [4]uint8
	join := func(mask uint8) {
		for range 2 {
			for c := range 4 {
				if mask>>c&1 != 0 {
					mask |= joined[c]
				}
			}
		}
		for c := range 4 {
			if mask>>c&1 != 0 {
				joined[c] = mask
			}
		}
	}

	radius := s.finder.radius
	// Tiles beside the room block a strip along it.
	if squares>>1&1 != 0 && y0 < radius {
		low[east], low[west] = max(low[east], radius), max(low[west], radius)
		low[north] = x1 + 1
		mask := uint8(0b0011)
		if y1 < radius {
			low[south], mask = x1+1, 0b1111
		}
		join(mask)
	}
	if squares>>7&1 != 0 && unit-y1 < radius {
		high[east], high[west] = min(high[east], unit-radius), min(high[west], unit-radius)
		low[south] = x1 + 1
		mask := uint8(0b1100)
		if unit-y0 < radius {
			low[north], mask = x1+1, 0b1111
		}
		join(mask)
	}
	if squares>>3&1 != 0 && x0 < radius {
		low[north], low[south] = max(low[north], radius), max(low[south], radius)
		low[west] = y1 + 1
		mask := uint8(0b1001)
		if x1 < radius {
			low[east], mask = y1+1, 0b1111
		}
		join(mask)
	}
	if squares>>5&1 != 0 && unit-x1 < radius {
		high[north], high[south] = min(high[north], unit-radius), min(high[south], unit-radius)
		low[east] = y1 + 1
		mask := uint8(0b0110)
		if unit-x0 < radius {
			low[west], mask = y1+1, 0b1111
		}
		join(mask)
	}

	// Tiles that meet the room at a corner, and round things, block a
	// circle around a point outside the quarter or on its edge.
	var circles [13]circle
	var masks [13]uint8
	count := 0
	add := func(c circle) {
		mask := uint8(0)
		for i, corner := range corners {
			if dx, dy := corner[0]-c.x, corner[1]-c.y; dx*dx+dy*dy < c.keep*c.keep {
				mask |= 1 << i
			}
		}
		if mask == 0 {
			return
		}
		circles[count], masks[count] = c, mask
		count++
		join(mask)
		for side := range 4 {
			along, across := c.x, corners[side][1]-c.y
			if side == east || side == west {
				along, across = c.y, corners[side][0]-c.x
			}
			left := c.keep*c.keep - across*across
			if left <= 0 {
				continue
			}
			reach := rootUp(left)
			from, to := x0, x1
			if side == east || side == west {
				from, to = y0, y1
			}
			if along <= from {
				low[side] = max(low[side], along+reach)
			}
			if along >= to {
				high[side] = min(high[side], along-reach)
			}
		}
	}
	for k, c := range [9]circle{0: {0, 0, radius}, 2: {unit, 0, radius}, 6: {0, unit, radius}, 8: {unit, unit, radius}} {
		if c.keep != 0 && squares>>k&1 != 0 {
			add(c)
		}
	}
	for _, c := range r.circles[:r.count] {
		add(c)
	}

	// A side without an opening joins its corners. Two circles can also
	// meet in the middle of the quarter.
	for side := range 4 {
		if low[side] > high[side] {
			join(1<<side | 1<<((side+1)%4))
		}
	}
	for i := range count {
		for j := range i {
			a, b := circles[i], circles[j]
			if masks[i]&masks[j] != 0 || joined[firstBit(masks[i])]&masks[j] != 0 {
				continue
			}
			dx, dy := b.x-a.x, b.y-a.y
			square := dx*dx + dy*dy
			if square >= (a.keep+b.keep)*(a.keep+b.keep) {
				continue
			}
			// Where they meet either crosses a side, which has been seen
			// above, or lies wholly within the quarter or outside it. So
			// one point of it tells.
			part := square + a.keep*a.keep - b.keep*b.keep
			x, y := 2*square*a.x+dx*part, 2*square*a.y+dy*part
			if x >= 2*square*x0 && x <= 2*square*x1 && y >= 2*square*y0 && y <= 2*square*y1 {
				join(masks[i] | masks[j])
			}
		}
	}

	for side := range 4 {
		quarter.low[kind][side], quarter.high[kind][side] = int32(low[side]), int32(high[side])
	}
	links := uint16(0)
	link := func(i, j int, apart bool) {
		if !apart && low[i] <= high[i] && low[j] <= high[j] {
			links |= 1<<(4*i+j) | 1<<(4*j+i)
		}
	}
	for side := range 4 {
		// What hangs together from one end of the way between two sides to
		// the other separates them.
		corner := (side + 1) % 4
		link(side, corner, joined[corner]&^(1<<corner) != 0)
	}
	link(north, south, (joined[1]|joined[2])&0b1001 != 0)
	link(east, west, (joined[2]|joined[3])&0b0011 != 0)
	quarter.links[kind] = links
}

func firstBit(mask uint8) int {
	for i := range 4 {
		if mask>>i&1 != 0 {
			return i
		}
	}
	return 0
}

// rootUp is the smallest whole number whose square is at least v.
func rootUp(v int64) int64 {
	root := int64(math.Sqrt(float64(v)))
	for root*root < v {
		root++
	}
	for root > 0 && (root-1)*(root-1) >= v {
		root--
	}
	return root
}
