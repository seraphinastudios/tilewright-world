# Walking

One rule for moving a round body over the tiles of a plane, in two languages
that give the same result to the last bit:

| Where | What |
| --- | --- |
| Go, for servers | [`go/walk`](../go/walk), `github.com/seraphinastudios/tilewright-world/go/walk` |
| JavaScript with TypeScript types, for browsers | `@seraphinastudios/tilewright-pack/walk`, a module of its own without WebAssembly |
| Shared cases | [`fixtures/walk`](../fixtures/walk/README.md) |

With it a browser can move the player's body at once while the server decides:
as long as both know the same about what blocks, they agree, and nothing has to
be corrected.

The rule is no part of the world format or the pack. It does not read packs, and
a game may move differently. The profile's movement limits
([FORMAT.md](spec/FORMAT.md) section 5.1) are for analysis tools; a game that
uses both would normally give `max_step` as the highest climb.

[PATHS.md](PATHS.md) describes the search for paths that a body can walk by this
rule, and [SIGHT.md](SIGHT.md) the line of sight between two positions.

## Try it

```sh
python3 -m http.server --bind 127.0.0.1 8000
```

Run it in the root of a checkout and open
<http://127.0.0.1:8000/examples/walk/>. A circle walks between walls, trees,
steps and doors, with sliders for the sizes and the speed.

## Use it

```go
walker, err := walk.New(walk.Body{Radius: 0.3, Speed: 0.34, MaxClimb: 12})
at, touched := walker.Step(ground, at, 127, 0) // one step to the east
```

```js
import { Walker } from "@seraphinastudios/tilewright-pack/walk";

const walker = new Walker({ radius: 0.3, speed: 0.34, maxClimb: 12 });
at = walker.step(ground, at, 127, 0); // one step to the east
```

The game supplies the sizes and what blocks. These values are examples, for a
person at 20 steps a second:

| Input | Example | Bounds |
| --- | --- | --- |
| Radius of the body, in tiles | 0.3, passes an opening of 0.6 | 1/16 to 0.9 |
| Speed, in tiles per step | 0.34, which is 6.8 tiles a second | more than 0, at most 8 |
| Highest climb, in the world's height units | 12 | 0 to 2^32 - 1 |
| Radius of a round thing, in units | `units(0.35)` for a tree | up to half a tile |

Both sides have to use the same numbers. `6.8 / 20` and `0.34` may differ in the
last bit, so send or share the number itself.

**What blocks** comes from the game, tile by tile: the height of the ground,
whether the tile is solid, and the radius of the round thing in its middle.
Because the game answers for the body that is moving, doors, barriers for some
people, and tiles whose data has not arrived (solid) need nothing more. A step
returns the tiles that were in the way, so a game can open a door that is
touched; it is open for the next step.

## The rule

**Positions.** A tile is 1024 units long, and a position is a whole number of
units, at every moment. Tile (10, 5) holds x from 10 up to but not including 11
tiles. Lengths in tiles are rounded to the nearest unit, halves upwards: a
radius of 0.3 is 307 units.

**What a body keeps clear of.** Its centre stays at least its radius away from

- every solid tile, as a full square;
- every tile whose ground is more than the highest climb above the ground
  under the centre, as a full square;
- every round thing, plus the thing's own radius.

Only the nine tiles around the centre count. The comparison is made with whole
numbers and so is exact.

**Too near already.** A body can be nearer than that, because a door closed on it
or the game put it there. Then it may not get any nearer to that thing, but may
move away and along it, so it gets out and does not walk through. Only a body
whose centre is within 1/64 of a tile of the thing's middle may come out on
either side.

A body that stepped down from high ground is still partly on it: that ground
does not block until the body has left it completely. So nobody is caught
between a ledge and a tree at its foot.

**Height.** Z is the height of the ground of the tile under the centre. It
changes at once from tile to tile; gliding between heights is left to the
drawing. A drop may be of any size.

**One step.**

1. The direction is two whole numbers. Only the direction counts, so every step
   is equally long. (0, 0) stands still.
2. The way is cut into equal stretches of at most 32 units, less than the
   smallest radius. That is why no speed leads through a wall or a corner.
3. For each stretch, the body moves straight on. If it is too near to
   something, it is pushed straight away from the one it is deepest in, up to
   8 times. This makes it slide.
4. It takes the nearest of the four whole positions around that point at which it
   keeps every distance. If there is none, it stays where it was.
5. A step that would end behind where it began, against its direction, does not
   move the body. Neither does one that would end exactly beside it after touching
   two tiles or more. So a body that is wedged between two things rests.

The fraction that rounding took off is kept from stretch to stretch and dropped
at the end of the step. A free step is therefore within one unit of its exact
length, and a speed below half a unit per step does not move at all.

Running exactly at the middle of a round thing stops the body; anywhere beside the
middle it slides round, slowly at first.

## The same on every processor

- Only `+`, `-`, `*`, `/`, square root and floor are used, which IEEE 754 and both
  languages define to the last bit.
- Go may join a product and a sum into one operation that rounds only once,
  and does so on ARM. JavaScript never does. So the Go code rounds every
  product by itself, `float64(a * b)`. A test reads the source with its types and
  fails where one is not. The shared cases alone would not notice: positions are whole
  units, which hides nearly all differences this small.
- Coordinates are computed from the tile in which the step begins, so the
  result does not depend on where on the plane that is.

Validation runs the cases in both languages on x86-64 Linux and on an ARM Mac.

## Time

One step at the example values on one core of a Ryzen 9 9950X3D, with
other programs running:

| | Go | Node 26 |
| --- | --- | --- |
| Open ground | 0.2 µs | 0.3 µs |
| Among walls and trees | 0.6 µs | 1.2 µs |
| In the thick of it, 60 % of the tiles blocked | 1.2 µs | 1.7 µs |

The time grows with the speed. `go test ./walk -run '^$' -bench Step` measures
the Go side; the test page shows the browser's own time.
