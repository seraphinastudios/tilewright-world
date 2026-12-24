// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Package twpiece cuts a content pack into pieces that a game may send to
// its players' browsers (docs/spec/PIECE.md in
// github.com/seraphinastudios/tilewright-world).
//
// A pack holds everything about a world: traps, keys, hidden exits. A piece
// holds what one chunk looks like and what blocks the way there, and only
// what the game's Rules allow. An object that no rule lists stays out.
//
// Cut also finds the hidden rooms: places that people can stand on, but that
// cannot be reached from where they begin without a passage in a wall or a
// hidden exit. They are left out of the ordinary pieces and get pieces of
// their own, and nothing in an ordinary piece says that they exist.
//
//	rules, err := twpiece.ParseRules(document)
//	if err != nil {
//		return err
//	}
//	world, err := twpiece.Cut(ctx, pack, rules)
//	if err != nil {
//		return err
//	}
//	for _, placed := range world.Pieces {
//		serve(placed.Name.String(), world.Data(placed.Name))
//	}
//
// Like package twpack, it is used after Pack.Verify has accepted the pack.
package twpiece
