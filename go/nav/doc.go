// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Package nav finds paths for the round bodies that package walk moves, over
// one level of one plane: around corners, through narrow gaps, between trees,
// down ledges and up low steps. A walk.Walker with the same body, led by
// [Finder.Steer], gets to the end of every path that [Finder.Find] returns.
//
// Like the movement rule it knows nothing of packs or of any game. The game
// says what blocks, through walk.Ground, for the body that is moving, and may
// say which tiles are unwelcome. The JavaScript module
// @seraphinastudios/tilewright-pack/nav gives the same paths. docs/PATHS.md
// describes the search, and both run the test cases in fixtures/nav.
package nav
