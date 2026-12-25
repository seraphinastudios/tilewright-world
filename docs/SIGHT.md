# Line of sight

One rule for whether one point of a plane can be seen from another, in two
languages that always give the same answer:

| Where | What |
| --- | --- |
| Go, for servers | [`go/sight`](../go/sight), `github.com/seraphinastudios/tilewright-world/go/sight` |
| JavaScript with TypeScript types, for browsers | `@seraphinastudios/tilewright-pack/sight`, a module of its own without WebAssembly |
| Shared cases | [`fixtures/sight`](../fixtures/sight/README.md) |

With it a browser can show at once what the server will decide, such as whether
a target can be hit. The rule is no part of the world format or the pack, and it
does not read packs: the game says which tiles are opaque and which have ground.

## Use it

```go
if sight.Clear(grid, sight.Point{Layer: 0, X: at.X, Y: at.Y}, sight.Center(0, 12, 7)) {
```

```js
import { center, isClear } from "@seraphinastudios/tilewright-pack/sight";

const grid = {
  opaque: (layer, x, y) => isWallOrClosedDoor(layer, x, y),
  ground: (layer, x, y) => hasGround(layer, x, y),
};
if (isClear(grid, { layer: 0, x: at.x, y: at.y }, center(0, 12, 7))) {
```

A point is a layer and a position in units, 1024 to a tile, as
[WALKING.md](WALKING.md) has them. So the position of a body can be used as it is.
It may lie anywhere in its tile.

Both sides agree as long as both know the same about the tiles. What to answer
for tiles that have not arrived is up to the game.

## The rule

- The line runs straight from point to point, not from tile to tile. An opaque
  tile is a full square on its layer, and it interrupts a line that runs
  through it.
- The tiles the two points are in never count as opaque. So whoever stands in a
  doorway, and a lever on a wall, can be seen.
- Where the line meets only the edge or the corner between tiles, it may pass
  through any of the tiles that touch there. It touches the corner of one opaque
  tile without being interrupted, but does not slip through between two that meet
  at a corner. A point that lies exactly on an edge or corner is seen from
  every tile that touches it there.
- Between two layers the line rises evenly, and changes layer halfway between
  one and the next: with one layer of difference in the middle of the line, with
  two after a quarter and three quarters. Where it changes, the higher layer
  must have no ground.

It is the same both ways: whoever sees someone is seen by them.

## Limits

A line may be up to 1024 tiles long along x and along y, and cross up to 1024
layers. A longer one is never clear. A game's range of sight is far shorter,
and the game checks it first.

Go takes every point its types hold. The browser module throws a `RangeError`
for a layer that is not a whole 32-bit number, and for a position that is not a
whole number within ±(2^53 - 1), the range in which a double holds each one.
`center` takes tiles less than 2^43 from the origin, which are the ones whose
middle is in that range.

## The same on every processor

Go computes in whole numbers. JavaScript computes the same ones as doubles, and
nothing is ever rounded: the largest product is of two lengths of at most 2^20
units. There are no fractions, so what [WALKING.md](WALKING.md) says about
products that Go joins with a sum does not matter here. Validation runs the
cases in both languages on x86-64 Linux and on an ARM Mac.

## Time

One line on one layer, up to 18 tiles along x and along y, on a Ryzen 9 9950X3D
with other programs running: 0.25 µs in Go and 0.4 to 0.7 µs in Node 26.
`go test ./sight -run '^$' -bench Clear` measures the Go side.
