# Line of sight cases

The cases that every implementation of the line of sight,
[docs/SIGHT.md](../../docs/SIGHT.md), has to pass. The Go package runs them in
`go/sight/cases_test.go`, the browser module in
`packages/tilewright-pack/test/sight.test.js`. Both run every line in both
directions, which has to give the same answer.

- `cases.json` is written by hand, answers included.
- `expected.json` is what the Go package gives for the random lines. After a
  change to the rule or the random lines, write it with the command below.

```sh
cd go && go test ./sight -run TestSharedRandomLines -update
```

A change of `expected.json` for random lines that did not change is a change of
the rule. A server and a client with different rules disagree about who is seen,
so games have to be told.

## `cases.json`

- `tiles`: what the characters in `layers` stand for. `opaque` and `ground` are
  false where they are left out.
- `cases`: the points `from` and `to`, each a layer, x and y in units; whether
  the line is `clear`; and the world as `layers` from the lowest up, each with
  rows of tiles from north to south. `origin` is the layer, x and y of the first
  character (0, 0, 0 without it). Everything around has no ground and is not
  opaque.
- `random_lines`: see below.

## `expected.json`

For each set of random lines, how many are `clear`, and after every 1000 lines a
hash over all so far: 32-bit FNV-1a, but over a 1 for each line that is clear and
a 0 for each other one instead of bytes.

## Random lines

All arithmetic is on unsigned 32-bit numbers. The tile (x, y) of a layer:

```text
h = x * 0x9e3779b1 ^ y * 0x85ebca77 ^ layer * 0xc2b2ae3d ^ seed
h = (h ^ h >> 15) * 0x2c1b3c6d
h = (h ^ h >> 12) * 0x297a2d39
h = h ^ h >> 15
is opaque   if h % 1000 < opaque
has ground  if (h >> 10) % 1000 < ground
```

`random()` is xorshift32 (13, 17, 5), starting from `seed`. Each line takes six
numbers, for the layer, x and y of its first point and then of its second:

```text
layer = random() % layers
x, y  = random() % (span * 1024 / grain) * grain
```

`origin`, a layer and a tile x and y, is added to them where it is given.
