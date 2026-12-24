# Piece fixtures

A made-up world for [pieces](../../docs/spec/PIECE.md) and the rules that cut
it. No game's content is in it.

| File | What it is |
| --- | --- |
| `generate.py` | Writes the world's source tree. The pictures in it are the maps |
| `rules.json` | The piece rules |
| `secrets.twpack` | The world: a street with a house, a cave below, and a vault |
| `plain.twpack` | The same world with walls instead of passages, and nothing behind them but roofs. Its ordinary pieces must be the same bytes |
| `conformance.json` | Pieces for every reader to run: `valid` ones with their names and contents, and `invalid` data, each breaking one rule of the format |

The world has five hidden rooms: one behind a wall of the house, one behind a
wall of the cave, a shed whose roof lies on the same tiles as its floor, a
vault below a trapdoor nobody sees, and an island in the cave's water, which
can be seen and so is reported as open.

In `conformance.json`, `data` is Base64. In a `piece`, `things` are
`[tile, look, z]`, grids hold an index plus one or 0, and a field's value is
the JSON value.

## Changing them

After a change to `generate.py`, `rules.json`, the compiler's output or the
piece format, from the repository root:

```sh
fixtures/pieces/update.sh
(cd go && TILEWRIGHT_UPDATE_PIECE_FIXTURES=1 go test ./twpiece)
```

`tools/validate.sh` runs `update.sh --check`, and the Go tests compare
`conformance.json` with what they would write.
