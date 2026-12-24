// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

package nav

import (
	"math"

	"github.com/seraphinastudios/tilewright-world/go/walk"
)

// slack is how much nearer than its radius the straight line between two
// points of a path may pass something, in units. The walker slides round.
const slack = 16

// trace follows the straight line between two points. It returns what that
// way costs, and whether a body can take it, but for slack.
func (s *search) trace(from, to point) (cost int64, clear bool) {
	x, y := int32(from.x>>10), int32(from.y>>10)
	endX, endY := int32(to.x>>10), int32(to.y>>10)
	dx, dy := float64(to.x-from.x), float64(to.y-from.y)
	length := math.Sqrt(float64(dx*dx) + float64(dy*dy))
	clear = true
	at, px, py := 0.0, float64(from.x), float64(from.y)
	for {
		r := s.room(x, y)
		// Where the line leaves the tile: at the end, or over a side.
		leave, qx, qy := 1.0, float64(to.x), float64(to.y)
		nextX, nextY := x, y
		if x != endX || y != endY {
			acrossX, acrossY := 2.0, 2.0
			sideX, sideY := float64(x*unit), float64(y*unit)
			if x < endX {
				sideX += unit
			}
			if y < endY {
				sideY += unit
			}
			if x != endX {
				acrossX = (sideX - float64(from.x)) / dx
			}
			if y != endY {
				acrossY = (sideY - float64(from.y)) / dy
			}
			if acrossX <= acrossY {
				leave, qx, qy = acrossX, sideX, float64(from.y)+float64(acrossX*dy)
				nextX += sign(endX - x)
			} else {
				leave, qx, qy = acrossY, float64(from.x)+float64(acrossY*dx), sideY
				nextY += sign(endY - y)
			}
		}
		cost += int64(math.Floor(float64(float64((leave-at)*length)*float64(100+r.extra)) + 0.5))
		if clear && !r.open {
			lowX, lowY := float64(x*unit), float64(y*unit)
			clear = s.passes(r, px-lowX, py-lowY, qx-lowX, qy-lowY)
		}
		if x == endX && y == endY {
			return cost, clear
		}
		if !clear && s.query.Extra == nil {
			return cost, false
		}
		at, px, py, x, y = leave, qx, qy, nextX, nextY
	}
}

func sign(v int32) int32 {
	if v < 0 {
		return -1
	}
	return 1
}

// passes says whether a line within a room keeps clear of everything, but
// for slack. Both its ends are in the room.
func (s *search) passes(r *room, px, py, qx, qy float64) bool {
	keep := float64(s.finder.radius - slack)
	for k, mask := 0, r.solid|r.high; mask != 0; k, mask = k+1, mask>>1 {
		if mask&1 == 0 {
			continue
		}
		var start, square float64
		switch k {
		case 1:
			start, square = float64(py*py), min(py, qy)
		case 3:
			start, square = float64(px*px), min(px, qx)
		case 5:
			start, square = float64((unit-px)*(unit-px)), unit-max(px, qx)
		case 7:
			start, square = float64((unit-py)*(unit-py)), unit-max(py, qy)
		case 4:
			return false
		default:
			cx, cy := float64(k%3/2*unit), float64(k/3/2*unit)
			start = float64((cx-px)*(cx-px)) + float64((cy-py)*(cy-py))
			square = lineDistance(cx, cy, px, py, qx, qy)
		}
		if k%2 != 0 {
			square = float64(square * square)
		}
		// Ground that the body has just stepped down from does not count.
		if square < float64(keep*keep) && (r.solid>>k&1 != 0 || start >= float64(keep*keep)) {
			return false
		}
	}
	for _, c := range r.circles[:r.count] {
		keep := float64(c.keep - slack)
		if lineDistance(float64(c.x), float64(c.y), px, py, qx, qy) < float64(keep*keep) {
			return false
		}
	}
	return true
}

// lineDistance is the square of the distance from (cx, cy) to the line from
// (px, py) to (qx, qy).
func lineDistance(cx, cy, px, py, qx, qy float64) float64 {
	dx, dy := qx-px, qy-py
	cx, cy = cx-px, cy-py
	square := float64(dx*dx) + float64(dy*dy)
	along := float64(cx*dx) + float64(cy*dy)
	if along <= 0 {
		return float64(cx*cx) + float64(cy*cy)
	}
	if along >= square {
		return float64((cx-dx)*(cx-dx)) + float64((cy-dy)*(cy-dy))
	}
	across := float64(cx*dy) - float64(cy*dx)
	return float64(across*across) / square
}

// walkable replaces the bends within a quarter, which the search takes as
// straight, with the way the walker takes there, and works out the costs.
func (s *search) walkable() {
	path := append(s.spare[:0], s.path[0])
	for i := 1; i < len(s.path); i++ {
		p := s.path[i]
		if _, clear := s.trace(s.path[i-1].point, p.point); !clear {
			from := len(path)
			s.probe(s.path[i-1].point, p.point, &path)
			for j := from; j < len(path); j++ {
				path[j].node = p.node
			}
		}
		path = append(path, p)
	}
	path[0].cost = 0
	for i := 1; i < len(path); i++ {
		cost, _ := s.trace(path[i-1].point, path[i].point)
		path[i].cost = path[i-1].cost + cost
	}
	s.path, s.spare = path, s.path
}

// straighten takes out the points of s.path that are not needed, and draws
// the others tight around the corners. The path as it was stays in memory
// that s.path no longer uses.
func (s *search) straighten() {
	s.tight = s.pull(s.path, s.tight[:0])
	for range 2 {
		s.tighten(s.tight)
		s.spare = s.pull(s.tight, s.spare[:0])
		s.tight, s.spare = s.spare, s.tight
	}
	s.path, s.tight = s.tight, s.path
}

// pull appends to out the points of the path that remain when each is
// followed by the farthest one it can be joined to by a straight line,
// looking 1, 2, 4 and so on points ahead.
func (s *search) pull(path, out []place) []place {
	out = append(out, path[0])
	joins := func(i, j int) bool {
		cost, clear := s.trace(path[i].point, path[j].point)
		return clear && (s.query.Extra == nil || cost <= path[j].cost-path[i].cost)
	}
	for i := 0; i < len(path)-1; {
		best, wrong := i+1, len(path)
		for ahead := 2; i+ahead < len(path); ahead *= 2 {
			if !joins(i, i+ahead) {
				wrong = i + ahead
				break
			}
			best = i + ahead
		}
		for wrong-best > 1 {
			middle := (best + wrong) / 2
			if joins(i, middle) {
				best = middle
			} else {
				wrong = middle
			}
		}
		out = append(out, path[best])
		i = best
	}
	return out
}

// tighten moves each point between the first and the last as near to the
// line between its neighbours as it can be, and works out the costs again.
func (s *search) tighten(path []place) {
	for i := 1; i < len(path)-1; i++ {
		before, here, after := path[i-1].point, path[i].point, path[i+1].point
		dx, dy := float64(after.x-before.x), float64(after.y-before.y)
		square := float64(dx*dx) + float64(dy*dy)
		if square == 0 {
			continue
		}
		part := (float64(float64(here.x-before.x)*dx) + float64(float64(here.y-before.y)*dy)) / square
		part = min(max(part, 0), 1)
		moveX := float64(before.x-here.x) + float64(part*dx)
		moveY := float64(before.y-here.y) + float64(part*dy)
		legs := int64(noCost)
		if s.query.Extra != nil {
			one, _ := s.trace(before, here)
			two, _ := s.trace(here, after)
			legs = one + two
		}
		good, size := 0.0, 0.5
		for range 6 {
			share := good + size
			size /= 2
			to := point{
				here.x + int64(math.Floor(float64(moveX*share)+0.5)),
				here.y + int64(math.Floor(float64(moveY*share)+0.5)),
			}
			if !s.free(to.x, to.y) {
				continue
			}
			one, clear := s.trace(before, to)
			if !clear {
				continue
			}
			two, clear := s.trace(to, after)
			if clear && one+two <= legs {
				good, path[i].point = share, to
			}
		}
	}
	for i := 1; i < len(path); i++ {
		cost, _ := s.trace(path[i-1].point, path[i].point)
		path[i].cost = path[i-1].cost + cost
	}
}

// follow lets the walker follow a path as Steer leads it. It returns the
// index of the point the walker does not get to, or -1 if it gets to the end.
// It does not if it stops near the end but on the wrong side, as below a ledge.
func (s *search) follow(path []place) int {
	at := s.from
	s.missed = false
	for next := 1; next < len(path); next++ {
		to := path[next].point
		best, left := int64(math.MaxInt64), patience
		for !s.within(at, to) {
			if s.walked >= s.budget || left == 0 || s.walked%1024 == 1023 && s.ctx.Err() != nil {
				s.halt = at
				return next
			}
			if square := squareBetween(at, to); square < best {
				best, left = square, patience
			} else {
				left--
			}
			s.walked++
			dx, dy := direction(to.x-at.x, to.y-at.y)
			at = s.step(s.finder.walker, at, dx, dy)
		}
	}
	s.halt = at
	if last := len(path) - 1; !s.isAt(at, path[last].point) {
		s.missed = true
		return last
	}
	return -1
}

var _ walk.Ground = (*search)(nil)
