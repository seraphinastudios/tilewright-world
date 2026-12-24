// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

package nav

import (
	"context"
	"math"

	"github.com/seraphinastudios/tilewright-world/go/walk"
)

// point is a place in units from the low corner of the tile the search
// starts in.
type point struct {
	x, y int64
}

// place is a point of a path that is being made.
type place struct {
	point
	// The node it leads to, or -1 for the goal and the way there from the
	// last node.
	node int32
	// What the path costs up to here.
	cost int64
}

// entry is a node, or the goal, that waits for its turn. Its order is total,
// so the search takes the same way in every language.
type entry struct {
	guess, cost int64
	order       int32
	node        int32 // or -1 for the goal
}

func (e entry) before(o entry) bool {
	if e.guess != o.guess {
		return e.guess < o.guess
	}
	if e.cost != o.cost {
		return e.cost > o.cost
	}
	return e.order < o.order
}

// noCost is more than any path costs.
const noCost = 1 << 52

type search struct {
	ctx          context.Context
	finder       *Finder
	ground       walk.Ground
	query        Query
	tileX, tileY int64 // the tile the search starts in

	table []int32
	tiles []tile
	rooms []room

	from, to, target point
	foot             point // beside a target at the foot of high ground, or the target
	standable        bool  // the search is for the goal itself
	direct           bool  // the way from a seed to the target is to be tried
	seeds            []place
	queue            []entry
	order            int32
	goalCost         int64
	goalParent       int32
	near             []int32

	path, spare, tight []place
	halt               point // where the walker was when follow ended
	missed             bool  // it was at the end, but on the wrong side
	// Places looked at, steps tried out, and how many of those there may be.
	looked, walked, budget int
}

func (s *search) begin(ctx context.Context, f *Finder, ground walk.Ground, query Query) {
	tile := query.From.Tile()
	s.ctx, s.finder, s.ground, s.query = ctx, f, ground, query
	s.tileX, s.tileY = tile.X, tile.Y
	s.from = point{query.From.X - tile.X*unit, query.From.Y - tile.Y*unit}
	s.to = point{query.To.X - tile.X*unit, query.To.Y - tile.Y*unit}
	s.tiles, s.rooms = s.tiles[:0], s.rooms[:0]
	s.looked, s.walked, s.budget = 0, 0, max(query.Limit/2, 1)
}

// end lets go of what belongs to the caller.
func (s *search) end() {
	s.ctx, s.finder, s.ground, s.query = nil, nil, nil, Query{}
}

func (s *search) find() (Path, error) {
	s.target, s.direct = s.to, true
	s.standable = s.free(s.to.x, s.to.y)
	if s.standable {
		if s.within(s.from, s.to) && s.isAt(s.from, s.to) {
			return Path{Outcome: Reached}, nil
		}
		if s.straightAhead() {
			return s.answer(Reached), nil
		}
		if s.walked >= s.budget {
			return s.cut(1), nil
		}
	}
	// If nobody can be at the goal, the search would look everywhere. The
	// nearest place where a body could be ends it earlier.
	if !s.standable {
		s.target = s.placeBeside(s.to, false)
	}
	// The same if only who jumps down from high ground gets there.
	s.foot = s.target
	if s.offered() && !s.settled(s.target.x, s.target.y) {
		s.foot = s.placeBeside(s.target, true)
	}
	for {
		if err := s.ctx.Err(); err != nil {
			return Path{}, err
		}
		outcome, err := s.run()
		if err != nil {
			return Path{}, err
		}
		last := s.goalParent
		if outcome == Reached {
			s.collect(last, s.target)
			if !s.standable {
				outcome = Nearest
				s.approach(s.target, -1)
			}
		} else {
			last = s.nearest()
		}
		s.walkable()
		raw := s.path
		s.straighten()
		stuck := s.follow(s.path)
		if stuck >= 0 && !s.missed && s.walked < s.budget {
			// Straightening went wrong, or the way is one that the walker
			// does not get through.
			s.path = append(s.path[:0], raw...)
			stuck = s.follow(s.path)
		}
		if stuck >= 0 && s.missed && s.walked < s.budget {
			switch s.land() {
			case landed:
				stuck = -1
			case beside:
				stuck = -1
				if outcome == Reached {
					outcome = Nearest
				}
			}
		}
		switch {
		case stuck < 0:
			return s.answer(outcome), nil
		case s.walked >= s.budget:
			return s.cut(stuck), nil
		case s.looked >= s.query.Limit:
			s.stopAt(stuck, s.missed)
			return s.answer(Limited), nil
		case !s.ban(stuck, last) && outcome != Reached:
			s.stopAt(stuck, s.missed)
			return s.answer(outcome), nil
		}
	}
}

// cut ends a path that is too long to be tried out as a whole where the
// walker got to, on its way to s.path[stuck].
func (s *search) cut(stuck int) Path {
	s.budget = s.query.Limit
	s.stopAt(stuck, true)
	return s.answer(Limited)
}

// stopAt ends the path before the point that the walker did not get to: where
// it halted, if that is wanted and not down a ledge beside the end.
func (s *search) stopAt(stuck int, halt bool) {
	if s.missed && !s.inReach(s.halt, s.path[stuck].point) {
		halt = false
	}
	s.path = s.path[:stuck]
	if halt {
		s.path = append(s.path, place{point: s.halt, node: -1})
		if s.follow(s.path) >= 0 {
			s.path = s.path[:stuck]
		}
	}
}

const (
	nowhere = iota
	beside
	landed
)

// land is for a path whose last step leads too far, such as over a ledge
// next to the goal. Steps are equally long, so it lets the path end a little
// beside the goal, until the body comes to stand within reach of the goal,
// or at least somewhere from where it could walk there.
func (s *search) land() int {
	last := len(s.path) - 1
	end, halt := s.path[last].point, s.halt
	best, bestSquare := end, int64(math.MaxInt64)
	for _, away := range [2]int64{s.finder.reach / 2, s.finder.reach} {
		for _, way := range ways[:8] {
			by := away
			if way[0] != 0 && way[1] != 0 {
				by = away * 3 / 4
			}
			to := point{end.x + int64(way[0])*by, end.y + int64(way[1])*by}
			if !s.settled(to.x, to.y) || !s.canWalk(to, end) {
				continue
			}
			s.path[last].point = to
			if s.follow(s.path) < 0 && s.isAt(s.halt, end) {
				if s.within(s.halt, end) {
					return landed
				}
				if square := squareBetween(s.halt, end); square < bestSquare {
					best, bestSquare = to, square
				}
			}
		}
	}
	s.path[last].point = best
	if best != end {
		return beside
	}
	// As the walk to the end itself left it.
	s.halt, s.missed = halt, true
	return nowhere
}

func (s *search) work() int { return max(s.looked, s.walked) }

func (s *search) answer(outcome Outcome) Path {
	path := Path{Outcome: outcome, Work: s.work()}
	if len(s.path) < 2 {
		return path
	}
	path.Points = make([]walk.Position, 0, len(s.path)-1)
	for _, p := range s.path[1:] {
		path.Points = append(path.Points, walk.Position{
			X: s.tileX*unit + p.x, Y: s.tileY*unit + p.y,
			Z: s.tile(int32(p.x>>10), int32(p.y>>10)).height,
		})
	}
	return path
}

func (s *search) within(a, b point) bool {
	return squareBetween(a, b) <= s.finder.reach*s.finder.reach
}

// isAt says whether a body that stopped near a place has come to it: a way leads
// on from there, and not up a ledge that the body is still partly on.
func (s *search) isAt(at, end point) bool {
	return s.inReach(at, end) && s.canWalk(at, end)
}

// inReach says whether the end is no higher above a body than it can climb.
func (s *search) inReach(at, end point) bool {
	rise := int64(s.tile(int32(end.x>>10), int32(end.y>>10)).height) - int64(s.tile(int32(at.x>>10), int32(at.y>>10)).height)
	return rise <= s.finder.climb
}

// level says whether a body can step between the tiles of two points both ways.
func (s *search) level(a, b point) bool {
	return s.inReach(a, b) && s.inReach(b, a)
}

func squareBetween(a, b point) int64 {
	return (a.x-b.x)*(a.x-b.x) + (a.y-b.y)*(a.y-b.y)
}

// WalkTile answers the walker from what the search already asked the game.
func (s *search) WalkTile(x, y int64) walk.Tile {
	t := s.tile(int32(x-s.tileX), int32(y-s.tileY))
	return walk.Tile{Height: t.height, Solid: t.solid, Radius: t.radius}
}

func (s *search) step(w walk.Walker, at point, dx, dy int32) point {
	to, _ := w.Step(s, walk.Position{X: s.tileX*unit + at.x, Y: s.tileY*unit + at.y}, dx, dy)
	return point{to.X - s.tileX*unit, to.Y - s.tileY*unit}
}

// straightAhead tries the straight way to the goal, which is the best one
// unless some tiles are unwelcome.
func (s *search) straightAhead() bool {
	// The limit bounds how many tiles this looks at too.
	if abs(s.to.x>>10-s.from.x>>10)+abs(s.to.y>>10-s.from.y>>10) > int64(s.query.Limit) {
		return false
	}
	cost, clear := s.trace(s.from, s.to)
	if !clear || s.query.Extra != nil && cost > lengthBetween(s.from, s.to)*100+100 {
		return false
	}
	s.path = append(s.path[:0], place{point: s.from, node: -1}, place{point: s.to, node: -1})
	return s.follow(s.path) < 0
}

// placeBeside looks around a point, up to two tiles away, for the nearest other
// place where a body could be. With clear it must be on the same level and
// clear of high ground. It returns the point itself if there is none.
func (s *search) placeBeside(around point, clear bool) point {
	const grain = 128
	best, bestSquare := around, int64(math.MaxInt64)
	for ring := int64(1); ring <= 2*unit/grain && ring*grain*ring*grain < bestSquare; ring++ {
		for y := -ring; y <= ring; y++ {
			gap := int64(1)
			if y != -ring && y != ring {
				gap = 2 * ring
			}
			for x := -ring; x <= ring; x += gap {
				p := point{around.x + x*grain, around.y + y*grain}
				if square := squareBetween(p, around); square < bestSquare && s.free(p.x, p.y) && (!clear || s.settled(p.x, p.y) && s.level(p, around)) {
					best, bestSquare = p, square
				}
			}
		}
	}
	return best
}

// guess is the least that the way from a point to the target costs, near
// enough: along the eight directions, without anything in between.
func (s *search) guess(x, y int64) int64 {
	dx, dy := abs(x-s.target.x), abs(y-s.target.y)
	return 100*max(dx, dy) + 42*min(dx, dy)
}

func lengthBetween(a, b point) int64 {
	return int64(math.Floor(math.Sqrt(float64(squareBetween(a, b))) + 0.5))
}

func (s *search) push(e entry) {
	s.order++
	e.order = s.order
	i := len(s.queue)
	s.queue = append(s.queue, e)
	for i > 0 {
		up := (i - 1) / 2
		if !e.before(s.queue[up]) {
			break
		}
		s.queue[i] = s.queue[up]
		i = up
	}
	s.queue[i] = e
}

func (s *search) pop() entry {
	top := s.queue[0]
	last := len(s.queue) - 1
	e := s.queue[last]
	s.queue = s.queue[:last]
	if last == 0 {
		return top
	}
	i := 0
	for {
		down := 2*i + 1
		if down >= last {
			break
		}
		if down+1 < last && s.queue[down+1].before(s.queue[down]) {
			down++
		}
		if !s.queue[down].before(e) {
			break
		}
		s.queue[i] = s.queue[down]
		i = down
	}
	s.queue[i] = e
	return top
}

const perRoom = 4 * 4 * kinds

func nodeOf(room int32, quarter, side, kind int) int32 {
	return room*perRoom + int32(quarter*4*kinds+side*kinds+kind)
}

func (s *search) node(i int32) *node {
	return &s.rooms[i/perRoom].nodes[i%perRoom]
}

// run searches from the start. Reached means that the way to the target ends
// with s.goalParent.
func (s *search) run() (Outcome, error) {
	for i := range s.rooms {
		for n := range s.rooms[i].nodes {
			if node := &s.rooms[i].nodes[n]; node.state != banned {
				node.state = unseen
			}
		}
	}
	s.queue, s.order = s.queue[:0], 0
	s.goalCost, s.goalParent = noCost, 0
	s.plant()
	for i, seed := range s.seeds {
		s.leave(int32(-1 - i))
		if s.direct && s.offered() && s.canWalk(seed.point, s.target) {
			extra := s.tile(int32(seed.x>>10), int32(seed.y>>10)).extra
			s.offerGoal(int32(-1-i), seed.cost+lengthBetween(seed.point, s.target)*int64(100+extra))
		}
	}
	goalX, goalY := int32(s.target.x>>10), int32(s.target.y>>10)
	goalQuarter := int32(quarterOf(s.target))
	footX, footY := int32(s.foot.x>>10), int32(s.foot.y>>10)
	footQuarter := int32(quarterOf(s.foot))
	before, enough := s.looked, math.MaxInt
	for len(s.queue) > 0 {
		e := s.pop()
		if e.node < 0 {
			if e.cost == s.goalCost {
				return Reached, nil
			}
			continue
		}
		n := s.node(e.node)
		if n.state != seen || n.cost != e.cost {
			continue
		}
		if s.looked >= s.query.Limit {
			return Limited, nil
		}
		if s.looked >= enough {
			return Nearest, nil
		}
		s.looked++
		if s.looked%1024 == 0 {
			if err := s.ctx.Err(); err != nil {
				return 0, err
			}
		}
		n.state = done
		r := &s.rooms[e.node/perRoom]
		if s.foot != s.target && enough == math.MaxInt && r.x == footX && r.y == footY && e.node%perRoom/(4*kinds) == footQuarter {
			// Below the high ground the search is done. The way over it and
			// down to the goal may take as long again, and a little.
			enough = s.looked + (s.looked - before) + 256
		}
		if s.offered() && r.x == goalX && r.y == goalY && e.node%perRoom/(4*kinds) == goalQuarter {
			at := point{int64(n.x), int64(n.y)}
			if s.canWalk(at, s.target) {
				s.offerGoal(e.node, e.cost+lengthBetween(at, s.target)*int64(100+r.extra))
			}
		}
		s.expand(e.node)
	}
	return Nearest, nil
}

// offered says whether there is a place to search for. Around a goal deep in
// a wall there is none.
func (s *search) offered() bool { return s.standable || s.target != s.to }

func (s *search) offerGoal(parent int32, cost int64) {
	if cost < s.goalCost {
		s.goalCost, s.goalParent = cost, parent
		s.push(entry{guess: cost, cost: cost, node: -1})
	}
}

func quarterOf(p point) int {
	return int(p.x>>9&1 | p.y>>9&1<<1)
}

var ways = [16][2]int32{
	{1, 0}, {0, 1}, {-1, 0}, {0, -1}, {1, 1}, {-1, 1}, {-1, -1}, {1, -1},
	{2, 1}, {1, 2}, {-1, 2}, {-2, 1}, {-2, -1}, {-1, -2}, {1, -2}, {2, -1},
}

// plant finds where the search begins: at the start, or, if the body is too
// near to something there, because a door closed on it, wherever it can walk
// straight out.
func (s *search) plant() {
	s.seeds = append(s.seeds[:0], place{point: s.from, node: -1})
	if s.free(s.from.x, s.from.y) {
		return
	}
	for _, way := range ways {
		at := s.from
		for range 2 * unit / probeUnits {
			next := s.step(s.finder.probe, at, way[0], way[1])
			if next == at {
				break
			}
			at = next
			if s.free(at.x, at.y) {
				s.seeds = append(s.seeds, place{point: at, node: -1, cost: lengthBetween(s.from, at) * 100})
				break
			}
		}
	}
}

// leave puts the openings around a seed into the queue, as expand does for a
// node. The seed is somewhere in its quarter, so the walker tries the ways.
func (s *search) leave(seed int32) {
	from := s.seeds[-1-seed]
	index := s.roomAt(int32(from.x>>10), int32(from.y>>10))
	if s.rooms[index].solid>>4&1 != 0 {
		return
	}
	q := quarterOf(from.point)
	for side := range 4 {
		for kind := range kinds {
			if to, ok := s.opening(index, q, side, kind, loose); ok && s.canWalk(from.point, to) {
				s.enter(index, q, side, kind, to, seed,
					from.cost+lengthBetween(from.point, to)*int64(100+s.rooms[index].extra))
			}
		}
	}
}

// opening returns the place where a body goes through an opening: its
// middle. A body that is loose has more of them than one that is settled.
// There is none where it would be the same as that of another kind.
func (s *search) opening(index int32, q, side, kind, body int) (point, bool) {
	r := &s.rooms[index]
	if !r.shaped && !r.open {
		s.shape(r)
	}
	x0, y0 := int64(q&1)*half, int64(q>>1)*half
	low, high := y0, y0+half
	if side == north || side == south {
		low, high = x0, x0+half
	}
	if !r.open {
		quarter := &r.quarters[q]
		of := kind
		if kind == brink {
			of = body
		}
		low, high = int64(quarter.low[of][side]), int64(quarter.high[of][side])
	}
	if low > high {
		return point{}, false
	}
	middle := (low + high) >> 1
	switch kind {
	case loose:
		if r.high == 0 || low == int64(r.quarters[q].low[settled][side]) && high == int64(r.quarters[q].high[settled][side]) {
			return point{}, false
		}
	case brink:
		if !r.steep {
			return point{}, false
		}
		// The tile behind the side, and the one beyond the corner next to
		// it, which has to be too high to step on from there.
		x, y := int32(q&1)*2-1, int32(q>>1)*2-1
		var behind int32
		corner := x0 * 2
		if side == north || side == south {
			if (side == south) != (y > 0) {
				return point{}, false
			}
			behind = s.tileAt(r.x, r.y+y)
		} else {
			if (side == east) != (x > 0) {
				return point{}, false
			}
			behind, corner = s.tileAt(r.x+x, r.y), y0*2
		}
		beyond := s.tile(r.x+x, r.y+y)
		there := int64(s.tiles[behind].height)
		near := s.finder.radius - 1
		switch {
		case body == loose && there-int64(r.height) > s.finder.climb:
			// Up again. Other high ground farther along the side may leave
			// only the part next to the corner.
			near = unit - s.finder.radius
		case beyond.solid || int64(beyond.height)-there <= s.finder.climb:
			return point{}, false
		}
		if abs(middle-corner) <= near {
			return point{}, false
		}
		if corner == 0 {
			high = min(high, near)
		} else {
			low = max(low, unit-near)
		}
		if low > high {
			return point{}, false
		}
		middle = (low + high) >> 1
	}
	at := point{int64(r.x) * unit, int64(r.y) * unit}
	switch side {
	case north:
		return point{at.x + middle, at.y + y0}, true
	case south:
		return point{at.x + middle, at.y + y0 + half}, true
	case west:
		return point{at.x + x0, at.y + middle}, true
	}
	return point{at.x + x0 + half, at.y + middle}, true
}

// expand goes on from a node to the other openings of its quarter.
func (s *search) expand(id int32) {
	index, rest := id/perRoom, int(id%perRoom)
	q, side := rest/(4*kinds), rest/kinds%4
	from := *s.node(id)
	r := &s.rooms[index]
	if !r.shaped && !r.open {
		s.shape(r)
	}
	at := point{int64(from.x), int64(from.y)}
	x, y := at.x-int64(r.x)*unit, at.y-int64(r.y)*unit
	kind, links := settled, uint16(allLinks)
	if r.high != 0 && !s.clearOf(r.high, x, y) {
		kind = loose
	}
	if !r.open {
		links = r.quarters[q].links[kind]
	}
	weight := int64(100 + r.extra)
	for other := range 4 {
		if other == side || links>>(4*side+other)&1 == 0 {
			continue
		}
		for k := range kinds {
			if k == loose && kind == settled {
				continue
			}
			to, ok := s.opening(index, q, other, k, kind)
			if !ok || kind == loose && !s.staysOff(&s.rooms[index], at, to) {
				continue
			}
			s.enter(index, q, other, k, to, id, from.cost+lengthBetween(at, to)*weight)
		}
	}
}

// staysOff says whether a body that is partly on high ground does not get
// onto other high ground on its way between two points of a room.
func (s *search) staysOff(r *room, from, to point) bool {
	low := point{int64(r.x) * unit, int64(r.y) * unit}
	for k, mask := 0, r.high; mask != 0; k, mask = k+1, mask>>1 {
		if mask&1 != 0 && s.clearOf(1<<k, from.x-low.x, from.y-low.y) && !s.clearOf(1<<k, to.x-low.x, to.y-low.y) {
			return false
		}
	}
	return true
}

// enter offers a way through an opening of a quarter into the one behind it.
func (s *search) enter(index int32, q, side, kind int, at point, parent int32, cost int64) {
	r := &s.rooms[index]
	x, y, behind := r.x, r.y, q^1
	if side == north || side == south {
		behind = q ^ 2
	}
	into := index
	switch {
	case side == north && q < 2:
		y--
	case side == south && q >= 2:
		y++
	case side == west && q&1 == 0:
		x--
	case side == east && q&1 == 1:
		x++
	}
	if x != r.x || y != r.y {
		t := s.tile(x, y)
		// Only a body that is partly on high ground can get onto such ground.
		if t.solid || kind == settled && int64(t.height)-int64(r.height) > s.finder.climb {
			return
		}
		into = s.roomAt(x, y)
		r = &s.rooms[index]
	}
	id := nodeOf(into, behind, side^2, kind)
	n := s.node(id)
	if n.state == done || n.state == banned || n.state == seen && n.cost <= cost {
		return
	}
	// Whoever came out of there over this very place need not go back.
	if back := s.node(nodeOf(index, q, side, kind)); r.high == 0 && s.rooms[into].high == 0 &&
		(back.state == seen || back.state == done) && back.cost <= cost {
		return
	}
	*n = node{cost: cost, parent: parent, x: int32(at.x), y: int32(at.y), state: seen}
	s.push(entry{guess: cost + s.guess(at.x, at.y), cost: cost, node: id})
}

// canWalk says whether a body gets from one point to another nearby, sliding
// along what is in the way.
func (s *search) canWalk(from, to point) bool {
	if max(abs(from.x-to.x), abs(from.y-to.y)) > unit {
		return false
	}
	if _, clear := s.trace(from, to); clear {
		return true
	}
	_, ok := s.probe(from, to, nil)
	return ok
}

// probe walks from one point to another nearby in small steps. It appends
// where it came through to trail, if that is not nil.
func (s *search) probe(from, to point, trail *[]place) (point, bool) {
	at, best := from, squareBetween(from, to)
	for left := patience / 4; ; {
		if best <= (probeUnits/2+2)*(probeUnits/2+2) {
			return at, true
		}
		dx, dy := direction(to.x-at.x, to.y-at.y)
		next := s.step(s.finder.probe, at, dx, dy)
		if next == at {
			return at, false
		}
		at = next
		if square := squareBetween(at, to); square < best {
			best, left = square, patience/4
		} else if left--; left == 0 {
			return at, false
		}
		if trail != nil {
			*trail = append(*trail, place{point: at})
		}
	}
}

// collect puts the way over a node to an end into s.path, start first.
func (s *search) collect(last int32, end point) {
	path := append(s.path[:0], place{point: end, node: -1})
	for last >= 0 {
		n := s.node(last)
		path = append(path, place{point: point{int64(n.x), int64(n.y)}, node: last})
		last = n.parent
	}
	seed := s.seeds[-1-last]
	path = append(path, place{point: seed.point, node: -1})
	if seed.point != s.from {
		path = append(path, place{point: s.from, node: -1})
	}
	for i, j := 0, len(path)-1; i < j; i, j = i+1, j-1 {
		path[i], path[j] = path[j], path[i]
	}
	s.path = path
}

// approach goes on from the end of s.path as near to the goal as a body gets
// by going straight at it.
func (s *search) approach(at point, node int32) {
	from := len(s.path)
	s.closer(at, &s.path)
	for i := from; i < len(s.path); i++ {
		s.path[i].node = node
	}
}

// closer returns the place that approach gets to, at most two tiles away. It
// appends where it came through to trail, if that is not nil.
func (s *search) closer(at point, trail *[]place) point {
	for range 2 * unit / probeUnits {
		if at == s.to {
			break
		}
		dx, dy := direction(s.to.x-at.x, s.to.y-at.y)
		next := s.step(s.finder.probe, at, dx, dy)
		// Creeping along a wall gains next to nothing.
		if squareBetween(next, s.to) >= squareBetween(at, s.to) || squareBetween(next, at) < creep*creep {
			break
		}
		at = next
		if trail != nil {
			*trail = append(*trail, place{point: at})
		}
	}
	return at
}

// nearest puts the way to the place nearest to the goal, of all that the
// search came to, into s.path, and returns the last node of it.
func (s *search) nearest() int32 {
	best, bestSquare, last := s.from, int64(math.MaxInt64), int32(-1)
	for i, seed := range s.seeds {
		if square := squareBetween(seed.point, s.to); square < bestSquare {
			best, bestSquare, last = seed.point, square, int32(-1-i)
		}
	}
	// The place may be within a quarter. So look into those that have a part
	// nearer than the nearest opening: a few, the nearest first.
	const few = 16
	s.near = s.near[:0]
	each := func(visit func(id int32, n *node)) {
		for i := range s.rooms {
			for j := range s.rooms[i].nodes {
				if n := &s.rooms[i].nodes[j]; n.state == done {
					visit(int32(i*perRoom+j), n)
				}
			}
		}
	}
	each(func(id int32, n *node) {
		at := point{int64(n.x), int64(n.y)}
		if square := squareBetween(at, s.to); square < bestSquare {
			best, bestSquare, last = at, square, id
		}
	})
	each(func(id int32, _ *node) {
		square := s.quarterDistance(id)
		if square >= bestSquare || len(s.near) == few && square >= s.quarterDistance(s.near[few-1]) {
			return
		}
		if len(s.near) < few {
			s.near = append(s.near, id)
		}
		i := len(s.near) - 1
		for ; i > 0 && square < s.quarterDistance(s.near[i-1]); i-- {
			s.near[i] = s.near[i-1]
		}
		s.near[i] = id
	})
	bestSquare = squareBetween(s.closer(best, nil), s.to)
	for _, id := range s.near {
		n := s.node(id)
		at := point{int64(n.x), int64(n.y)}
		if square := squareBetween(s.closer(at, nil), s.to); square < bestSquare {
			best, bestSquare, last = at, square, id
		}
	}
	s.collect(last, best)
	s.approach(best, -1)
	return last
}

// quarterDistance is the square of the distance from the goal to the quarter
// that a node leads into.
func (s *search) quarterDistance(id int32) int64 {
	r, q := &s.rooms[id/perRoom], int64(id%perRoom/(4*kinds))
	x, y := int64(r.x)*unit+q&1*half, int64(r.y)*unit+q>>1*half
	return squareBetween(s.to, point{min(max(s.to.x, x), x+half), min(max(s.to.y, y), y+half)})
}

// ban excludes the node before which the walker got stuck on its way to
// s.path[stuck], so that the next search finds another way. It returns false
// if the way led over no node.
func (s *search) ban(stuck int, last int32) bool {
	for ; stuck < len(s.path); stuck++ {
		if id := s.path[stuck].node; id >= 0 {
			s.node(id).state = banned
			return true
		}
	}
	if last < 0 {
		s.direct = false
		return false
	}
	s.node(last).state = banned
	return true
}
