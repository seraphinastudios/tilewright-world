# Path search cases

The cases that every implementation of the search for paths,
[docs/PATHS.md](../../docs/PATHS.md), has to pass exactly. The Go package runs
them in `go/nav/cases_test.go`, the browser module in
`packages/tilewright-pack/test/nav.test.js`.

- `cases.json` is written by hand.
- `expected.json` is what the Go package gives for them. After a change to the
  search, the movement rule or the cases, write it with the command below, and
  read the difference: every changed line is a body that takes another way.

```sh
cd go && go test ./nav -run TestSharedCases -update
```

## `cases.json`

- `bodies`: `radius` and `speed` in tiles, and `max_climb`, by name.
- `tiles`: what the characters in `rows` stand for. `height`, `solid`, `radius` (in
  units) and `extra` (in hundredths) are 0 or false where they are left out.
- `cases`: each has a `body`, the places `from` and `to` in units, `rows` of tiles
  from north to south, the tile `origin` of the first character (0, 0 without
  it), the `limit` (the default one without it), and the `outcome` that is meant
  to come out. Everything around the rows is solid.
- `random_searches`: see below.

## `expected.json`

Both tests follow each path with the steering of the search and the movement
rule.

- `cases`: the `work` done; the `points` of the path as x, y and z; after how many
  `steps` the body is at the end; and where that `end` is, as x, y and z.
- `random_searches`: how many searches had each of the `outcomes` reached, nearest
  and limited, and after every 50 searches a hash over all so far. It is the hash
  of [`fixtures/walk`](../walk/README.md), over the outcome (1, 2 or 3), the work, x,
  y and z of each point, the number of steps, and x and y of the end.

## Random searches

The ground at a tile and `random()` are those of
[`fixtures/walk`](../walk/README.md#random-walks). Where `unwelcome` is not 0, a
tile's extra is `(h >> 16) % 8 * unwelcome`, with the same `h`. Each search takes
four numbers `random() % (span * 1024) - span * 512`: x and y of the start, which
may be inside something, then x and y of the goal.
