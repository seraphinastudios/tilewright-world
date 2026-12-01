# Movement rule test vectors

`vectors.json` holds test vectors for the reference rule of the profile's
movement limits, [FORMAT.md](../../docs/spec/FORMAT.md) section 5.1, so
that every implementation of the rule can check it judges edges alike. The
Rust implementation in `tilewright-source` (`Movement::step` and
`Movement::edges`) runs them in `crates/tilewright-source/src/movement/tests.rs`.
An expected value that changes is a change of the rule, which needs a
change of section 5.1 first.

## Regenerating

`vectors.json` is generated, never edited. `generate.py`, which needs only
Python's standard library, lists the vectors and computes every expected
value with its own model of section 5.1, apart from the Rust code. Add or
change vectors there, then regenerate the file with:

```sh
python3 fixtures/movement/generate.py > fixtures/movement/vectors.json
```

`tools/validate.sh` fails while the file differs from what the script
writes.

## The vectors

The file has:

- `format`: `tilewright.movement-vectors/1`.
- `chunk_size`: 32, the chunk size of format 1.
- `steps`: single moves. Each has `movement` (`max_step` and `fall_unit`),
  the heights `from` and `to` of two side neighbours, and `expect`: `"step"`,
  `"blocked"` or `{"fall": n}`, the move from `from` to `to`. The optional
  `note` says what the vector is for.
- `planes`: the judged edges of one layer of a plane. Each has:
  - `name`, what the vector is for;
  - `movement`, the profile's `movement`, or `null` for a profile without
    one;
  - `layer`, the layer whose edges are judged;
  - `chunks`, the plane's chunks on any layer. Each has `layer`, `chunk`
    (`[cx, cy]`), and optional lists of chunk-local tiles: `heights`
    (`[x, y, height]`; every other tile is 0, and a listed height of 0 sets
    nothing, as it is the default), `objects` (`[x, y]`, a tile with one
    top-level object), `ground` (`[x, y]`, a tile with a cell set in a
    ground grid) and `zone` (`[x, y]`, a tile with a zone cell set). A tile
    is listed at most once in each list. A chunk none of whose lists sets
    anything holds no content, which is the empty chunk of section 5.1. A
    chunk the plane does not have is missing. The optional `note` says what
    the chunk is for;
  - `expect`: `judged`, the number of judged edges, each counted once, and
    `edges`, every judged edge whose two tiles' heights differ. An edge
    has `a` and `b`, the tiles in plane coordinates, `b` being `a` plus one
    on x or on y; `heights`, the heights of `a` and `b`; and `a_to_b` and
    `b_to_a`, the moves each way, spelled as in `steps`. Every other judged
    edge is level, a step both ways. The order of `edges` is not part of
    the rule.
