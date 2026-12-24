// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Package walk moves round bodies over the tiles of a plane: along walls,
// around round things such as trees, and up and down the ground, one step at
// a time. A game server and its browser client can run the same rule, so that
// a player moves at once and the server still decides: the JavaScript
// module @seraphinastudios/tilewright-pack/walk gives the same results to
// the last bit. docs/WALKING.md describes the rule, and both run the test
// cases in fixtures/walk.
//
// The rule knows nothing of packs. The game says what blocks, through
// [Ground], for the body that is moving.
package walk
