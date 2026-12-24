// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

package walk_test

import (
	"fmt"
	"log"

	"github.com/seraphinastudios/tilewright-world/go/walk"
)

// room is a room of 4 by 4 tiles with a tree in it.
type room struct{}

func (room) WalkTile(x, y int64) walk.Tile {
	if x < 0 || x > 3 || y < 0 || y > 3 {
		return walk.Tile{Solid: true}
	}
	if x == 2 && y == 1 {
		return walk.Tile{Radius: walk.Units(0.35)}
	}
	return walk.Tile{}
}

func Example() {
	walker, err := walk.New(walk.Body{Radius: 0.3, Speed: 0.34, MaxClimb: 12})
	if err != nil {
		log.Fatal(err)
	}
	at := walk.Position{X: 1024, Y: 1200}
	for range 8 {
		var touched []walk.TileXY
		at, touched = walker.Step(room{}, at, 1, 0)
		fmt.Println(at.X, at.Y, touched)
	}
	// Output:
	// 1372 1200 []
	// 1720 1200 []
	// 2010 1162 [{2 1}]
	// 2181 989 [{2 1}]
	// 2481 875 [{2 1}]
	// 2829 871 [{2 1}]
	// 3177 871 []
	// 3525 871 []
}
