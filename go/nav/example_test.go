// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

package nav_test

import (
	"context"
	"fmt"
	"log"

	"github.com/seraphinastudios/tilewright-world/go/nav"
	"github.com/seraphinastudios/tilewright-world/go/walk"
)

// rooms are two rooms of 3 by 4 tiles with a wall and a doorway between them.
type rooms struct{}

func (rooms) WalkTile(x, y int64) walk.Tile {
	outside := x < 0 || x > 6 || y < 0 || y > 3
	return walk.Tile{Solid: outside || x == 3 && y != 3}
}

func Example() {
	body := walk.Body{Radius: 0.3, Speed: 0.34, MaxClimb: 12}
	walker, err := walk.New(body)
	if err != nil {
		log.Fatal(err)
	}
	finder, err := nav.New(body)
	if err != nil {
		log.Fatal(err)
	}

	at := walk.Position{X: 512, Y: 512}
	goal := walk.Position{X: 6*1024 + 512, Y: 512}
	path, err := finder.Find(context.Background(), rooms{}, nav.Query{From: at, To: goal}, nil)
	if err != nil {
		log.Fatal(err)
	}
	fmt.Println(path.Outcome, len(path.Points), "points")

	steps := 0
	for next := 0; ; steps++ {
		var dx, dy int32
		dx, dy, next = finder.Steer(path.Points, next, at)
		if next == len(path.Points) {
			break
		}
		at, _ = walker.Step(rooms{}, at, dx, dy)
	}
	fmt.Println(steps, "steps to tile", at.Tile())
	// Output:
	// reached 4 points
	// 25 steps to tile {6 0}
}
