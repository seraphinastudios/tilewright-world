# Movement rule cases

The cases that every implementation of the movement rule,
[docs/WALKING.md](../../docs/WALKING.md), has to pass to the last bit. The Go
package runs them in `go/walk/cases_test.go`, the browser module in
`packages/tilewright-pack/test/walk.test.js`.

- `cases.json` is written by hand.
- `expected.json` is what the Go package gives for them. After a change to the
  rule or the cases, write it with the command below, and read the difference:
  every changed line is a body that ends up somewhere else.

```sh
cd go && go test ./walk -run TestSharedCases -update
```

A change of `expected.json` for a case that did not change is a change of the
rule. A server and a client with different rules correct each other all the
time, so games have to be told.

## `cases.json`

- `bodies`: `radius` and `speed` in tiles, and `max_climb`, by name.
- `tiles`: what the characters in `rows` stand for. `height`, `solid` and
  `radius` (in units) are 0 or false where they are left out.
- `cases`: each has a `body`, a `start` in units, `rows` of tiles from north to
  south, the tile `origin` of the first character (0, 0 without it), and
  `moves`: a direction x and y, and for how many steps. Everything around the
  rows is solid. `note` is for the reader.
- `random_walks`: see below.

## `expected.json`

- `cases`: after every step x, y and z, then x and y of each tile touched.
- `random_walks`: x, y and z after every 1000 steps, and a hash over the same
  numbers as above of every step: 32-bit FNV-1a, but over whole numbers taken
  modulo 2^32 instead of bytes.

## Random walks

All arithmetic is on unsigned 32-bit numbers. The ground at the tile (x, y):

```text
h = x * 0x9e3779b1 ^ y * 0x85ebca77 ^ seed
h = (h ^ h >> 15) * 0x2c1b3c6d
h = (h ^ h >> 12) * 0x297a2d39
h = h ^ h >> 15
height = (h >> 20) % levels * level_height
solid  = h % 100 < solid
radius = 1 + (h >> 8) % 512   if solid <= h % 100 < solid + things, otherwise 0
```

`random()` is xorshift32 (13, 17, 5), starting from `seed`. Before every 500th
step, the first included, the body is put at x = `random() % 65536 - 32768`, then y likewise, which
may be inside something. When the direction has run out, as at the start, it becomes
x = `random() % 255 - 127`, then y likewise, for `1 + random() % 40` steps.
