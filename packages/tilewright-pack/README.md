# @seraphinastudios/tilewright-pack

Reads and verifies Tilewright content packs ([PACK.md](../../docs/spec/PACK.md))
in the browser and in Node. It is the Rust pack reader of
[tilewright-world](https://github.com/seraphinastudios/tilewright-world),
compiled to WebAssembly with SQLite and zstd, behind a small JavaScript API.
The rules, bounds and error codes are the Rust reader's own, so a pack
reads the same here, in Rust and in Go. It reads packs; the Rust crates
compile them.

```js
import { initialize, openPack, PackError } from "@seraphinastudios/tilewright-pack";

await initialize();
const digest = "e803c54e5772bb7e3767469ae7105b969204ae3e28a5ad410e6be5ba65f15767";
const response = await fetch(`/packs/${digest}.twpack`);
const pack = openPack(new Uint8Array(await response.arrayBuffer()), { digest });
try {
  pack.verify();
  const profile = JSON.parse(pack.profile());
  for (const plane of pack.planes()) {
    for (const layer of pack.layers(plane.id)) {
      for (const { cx, cy } of pack.chunkKeys(plane.id, layer)) {
        const chunk = pack.chunk(plane.id, layer, cx, cy);
        const palette = Array.from(chunk.palette, (id) => pack.string(id));
        console.log(plane.id, layer, cx, cy, palette, chunk.objects.length, "objects");
      }
    }
  }
  console.log(profile.render_layers, Array.from(pack.definitions("proto")).length, "prototypes");
} catch (error) {
  if (error instanceof PackError) {
    console.error(error.code, error.message); // such as pack.digest
  }
  throw error;
} finally {
  pack.close();
}
```

## Pieces

`@seraphinastudios/tilewright-pack/piece` is a separate module of plain
JavaScript, which loads no WebAssembly. It reads pieces, the part of a chunk
that a server sends to players ([PIECE.md](../../docs/spec/PIECE.md)), and
refuses data that is not valid.

```js
import { decodePiece, pieceName } from "@seraphinastudios/tilewright-pack/piece";

const response = await fetch(`/pieces/${name}`);
const data = new Uint8Array(await response.arrayBuffer());
if ((await pieceName(data)) !== name) throw new Error("not the piece asked for");
const piece = decodePiece(data);
for (const { tile, look, z } of piece.things) {
  const x = tile % piece.chunkSize;
  const y = Math.floor(tile / piece.chunkSize);
  console.log(x, y, z, piece.looks[look].body, piece.looks[look].fields.get("image"));
}
```

[`examples/piece`](../../examples/piece/index.html) is a test page that draws a
piece in plain shapes.

## Walking

`@seraphinastudios/tilewright-pack/walk` is a separate module of plain
JavaScript, which loads no WebAssembly. It moves round bodies over tiles with the
same results to the last bit as the Go package `walk`, so a browser can move a
player at once while the server decides. See
[WALKING.md](../../docs/WALKING.md).

## Paths

`@seraphinastudios/tilewright-pack/nav` is another module of plain JavaScript. It
finds paths for the bodies that `walk` moves, such as from a player to where they
clicked, and gives the same ones as the Go package `nav`. See
[PATHS.md](../../docs/PATHS.md).

## Line of sight

`@seraphinastudios/tilewright-pack/sight` is a module of plain JavaScript that says
whether one point can be seen from another, anywhere in their tiles and on
different layers. It always gives the same answer as the Go package `sight`. See
[SIGHT.md](../../docs/SIGHT.md).

## Loading the module

`initialize()` loads the WebAssembly module once and returns a promise.
Without an argument it fetches `wasm/tilewright_pack_bg.wasm` from beside
`index.js` through `new URL(..., import.meta.url)`, which browsers and
bundlers such as Vite and webpack resolve. The module is also exported as
`@seraphinastudios/tilewright-pack/tilewright_pack.wasm`, for a bundler to
emit as an asset, and `initialize` takes its URL, a `Response`, its bytes
or a compiled `WebAssembly.Module`. Serve it as `application/wasm` so the
browser compiles it while it downloads.

In Node, pass the bytes:

```js
import { readFile } from "node:fs/promises";
import { initializeSync } from "@seraphinastudios/tilewright-pack";

const wasm = new URL(import.meta.resolve("@seraphinastudios/tilewright-pack/tilewright_pack.wasm"));
initializeSync(await readFile(wasm));
```

The module is about 1.1 MB, 0.5 MB gzipped: most of it is SQLite.

## Opening a pack

`openPack(bytes, options)` takes the pack as a `Uint8Array`, an
`ArrayBuffer` or any view of one, copies it into the module's memory,
hashing it as it goes, and checks its size, identity, schema and metadata.
Changing `bytes` afterwards does not change the pack. Options:

- `digest`: the SHA-256 the bytes must have, as 64 lowercase hex digits,
  usually the pack's file name. `verify()` compares it, as the other readers
  compare a pack file's name. `pack.digest()` returns the bytes' digest
  without a full verification.
- `maxPackBytes`: the pack size limit, 8 GiB by default. A larger pack is
  rejected before any of it is copied.

The module's memory grows to hold each open pack and does not shrink, so
`close()` packs you are done with; a pack that is garbage collected is
released too.

## Reading

Reads are synchronous. Each checks the shape and bounds of what it loads and
throws a `PackError` with the code of the rule a stored value breaks; a read
of something the pack does not have returns `undefined`. Listings, the
plural methods below, are iterators that read a page at a time in key
order: 64 rows, or fewer once their keys and documents reach 1 MiB. Walking
a large table therefore holds one page; use `Array.from` for an array. Whether the
targets a row names exist (a chunk's strings, a zone's parent, the chunk a
uid's row names) is what `verify()` checks.

| Method | Returns |
| --- | --- |
| `summary()` | Row counts |
| `meta(key)` | A `meta` value |
| `profile()`, `layerHeight()` | The stored profile as canonical JSON, and its `layer_height`, after checking the profile |
| `string(id)` | An interned string: chunks reference strings by ID |
| `plane(id)`, `planes()` | Planes, with their documents as canonical JSON |
| `layers(plane)`, `chunkKeys(plane, layer)` | The layers of a plane that have chunks, and their chunk positions |
| `chunk(plane, layer, cx, cy, limits?)` | A decoded chunk: palette, ground, height and zone grids as typed arrays, and objects |
| `zone(plane, id)`, `zones(plane)` | Zones |
| `anchor(plane, id)`, `anchors(plane)` | Anchors |
| `stairwell(plane, id, limits?)`, `stairwells(plane, limits?)`, `stairwellStep(plane, layer, x, y)` | Stairwells and the step on a tile |
| `definition(type, id)`, `definitions(type?)` | Definitions, with their documents as canonical JSON |
| `objectLocation(uid)`, `object(uid, limits?)` | Where the object with a uid is, and the object itself |
| `verify(limits?)` | Checks the whole pack and returns its row counts; `limits` has `maxPackBytes` and `maxDecodedBytes`, the decoded-byte budget |
| `digest()` | The SHA-256 of the pack's bytes |

A record holds at most 16 MiB, which can encode about a million small
objects or fields, and a chunk read builds JavaScript values for each. So
`chunk`, and `object`, which reads the object's chunk, fail with
`pack.decode_budget` when the chunk holds more than `limits.maxEntries`
entries, objects with inventories included and their fields: 65,536 by
default. The count is taken in a first pass that holds one object at a
time, before anything is built. Stairwell reads keep to the same budget for
their steps, of which a stored document can list about a quarter of a
million.

Verification decodes every chunk, on the calling thread, and compression
lets a small pack decode to thousands of times its size. So its
decoded-byte budget, `limits.maxDecodedBytes`, is 256 MiB by default here,
not the other readers' 8 GiB; a larger pack fails with
`pack.decode_budget` until you raise it, best in a worker.

`index.d.ts` describes every value. Numeric arguments are integers, and
checked: a layer is a 32-bit integer, a position a safe integer or a bigint.
Integers come back as numbers. The exceptions are an integer field and a
portal position: an unverified pack can store one past ±(2^53 − 1), and it
then comes back as a bigint rather than losing precision. A pack that
verifies has none.

## Errors

`PackError.code` is one of the stable codes of
[PACK.md](../../docs/spec/PACK.md) section 4, such as `pack.chunk_record` or
`pack.digest`. Bytes in memory never fail with `pack.io` or
`pack.not_a_file`, and a pack too large for the module's memory fails with
`pack.sqlite`. Invalid arguments throw `TypeError`, as does a key longer
than 1,048,576 characters, which no valid pack has.

A call into the module that fails other than by rejecting a pack, such as
a trap from running out of memory (a `WebAssembly.RuntimeError`) or a
failed host operation, leaves the module's state unknown: that call throws
the error, and every later call throws until the page or process loads the
module again.
Packs are not freed into the stopped module either, whether closed or
collected. A module whose start traps while loading stops the same way;
a download or compilation that fails can be tried again.

## Building

From a checkout of tilewright-world:

```sh
tools/build-wasm.sh
cd packages/tilewright-pack && npm test
```

`tools/build-wasm.sh` needs the pinned Rust toolchain, which includes the
`wasm32-unknown-unknown` target. It downloads the release archives of the
pinned wasi-sdk (clang, for SQLite and zstd) and `wasm-bindgen` once, checks
their SHA-256 digests on every run before unpacking them, and writes
`wasm/`. The tests run the shared conformance fixtures,
`fixtures/packs`, against the module, as the Rust and Go readers run them.
`scripts/licenses.mjs` regenerates `THIRD_PARTY_LICENSES.md`, and
`tools/validate.sh` fails while it is not current. The file names no
versions, so a dependency update needs no regeneration unless it changes
which crates are compiled in or a license text or expression. The one
exception is a crate compiled in at several versions with different license
texts: its headings name those versions, so bumping one of them changes the
file.

## License

MIT. `THIRD_PARTY_LICENSES.md` lists the licenses of the code compiled into
the module: SQLite (public domain), Zstandard (BSD-3-Clause), parts of musl
and a printf (MIT), the Rust standard library and Rust crates.
