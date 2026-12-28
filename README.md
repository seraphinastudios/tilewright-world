# Tilewright world

Tilewright world is the game-neutral world format and toolkit for isometric and
top-down tile games. Worlds are continuous planes with stacked layers, stored
as 32 × 32 chunks of strict JSONC that review and merge well in git. A
deterministic compiler turns the source tree into one SQLite content pack that
servers, clients, bots and the browser load at startup.

Tilewright is maintained by Seraphina Studios alongside
[tilewright-renderer](https://github.com/seraphinastudios/tilewright-renderer)
and [tilewright-editor](https://github.com/seraphinastudios/tilewright-editor).
Each game describes itself through a game profile, so the toolkit carries no
game-specific code.

## Specifications

- [World format](docs/spec/FORMAT.md): planes, stacked layers, chunks,
  terrain grids, objects with stable uids, zones, portals, anchors,
  stairwells, definitions, typed field schemas with nested lists and
  objects, terrain transitions, and the strict JSONC dialect.
- [Content pack](docs/spec/PACK.md): the SQLite pack and the binary chunk
  encoding.
- [Pieces](docs/spec/PIECE.md): what of a chunk may be sent to players, the
  rules a game cuts its pack by, and how hidden rooms are found.
- [ID diff](docs/spec/DIFF.md): the ID kinds, rename and allowlist rules,
  and the JSON report of `tilewright diff`.
- [Transactions](docs/spec/TRANSACTIONS.md): reviewable edits addressed by
  identity, with structural operations, preconditions, rebasing, a staged
  apply that rolls back on failure, and exact inverses.

All are drafts until format 1.0 is frozen.

## Crates

| Crate | Purpose |
| --- | --- |
| `tilewright-jsonc` | Strict, lossless, bounded JSONC parser with byte spans, span edits and canonical JSON output |
| `tilewright-source` | Loads and validates a source tree into a typed world model, reporting every problem with file, span and a stable code; resolves terrain transitions, and on request indexes every reference with its file and span |
| `tilewright-pack` | Deterministic pack compiler, the `twc1+zstd` chunk codec, and a verifying pack reader |
| `tilewright-diff` | Compares the IDs of two worlds, source trees or packs, and reports removals, additions and renames |
| `tilewright-edit` | Transactions: lossless structural edits, preview within budgets a caller can tighten, rebase, staged apply with rollback, and inverses |
| `tilewright-cli` | The `tilewright` command |
| `tilewright-pack-wasm` | The pack reader for WebAssembly, behind the browser package |

## Go module

[`go/`](go/README.md) is a pure-Go module,
`github.com/seraphinastudios/tilewright-world/go`, whose package `twpack`
reads and verifies packs for Go servers and tools, and whose package
`sight` says whether one point of a world can be seen from another. Its
versions are tags of the form `go/vX.Y.Z`. `twpack` and the Rust reader run
the same conformance fixtures, [`fixtures/packs`](fixtures/packs/README.md).

Its package `twpiece`, and the command `twpieces`, cut a pack into
[pieces](docs/spec/PIECE.md) for players' browsers by rules the game supplies.

## Browser pack reader

[`packages/tilewright-pack`](packages/tilewright-pack/README.md) is the npm
package `@seraphinastudios/tilewright-pack`: the Rust reader compiled to
WebAssembly (`crates/tilewright-pack-wasm`) with a TypeScript-typed ESM API,
for games that read packs in the browser. It runs the same conformance
fixtures. `tools/build-wasm.sh` builds it. Its module
`@seraphinastudios/tilewright-pack/piece`, plain JavaScript, reads
[pieces](docs/spec/PIECE.md).

## Walking

[docs/WALKING.md](docs/WALKING.md) describes a movement rule for round bodies:
along walls, round trees, up and down the ground. The Go package `walk` and
the browser module `@seraphinastudios/tilewright-pack/walk` give the same
results to the last bit, so a browser can move a player at once while the
server decides. They run the same cases, [`fixtures/walk`](fixtures/walk/README.md).

## Paths

[docs/PATHS.md](docs/PATHS.md) describes a search for paths that such a body can
walk: around corners, through narrow gaps and down ledges, or to the nearest
place when there is no way. The Go package `nav` and the browser module
`@seraphinastudios/tilewright-pack/nav` give the same paths. They run the same
cases, [`fixtures/nav`](fixtures/nav/README.md).

## Line of sight

[docs/SIGHT.md](docs/SIGHT.md) describes when one point of a plane can be seen
from another, across layers too. The Go package `sight` and the browser module
`@seraphinastudios/tilewright-pack/sight` always give the same answer. They run the
same cases, [`fixtures/sight`](fixtures/sight/README.md).

## Command line

```sh
cargo run --locked --package tilewright-cli -- validate fixtures/basic
cargo run --locked --package tilewright-cli -- validate --json fixtures/basic
cargo run --locked --package tilewright-cli -- compile fixtures/basic dist
cargo run --locked --package tilewright-cli -- inspect dist/<sha256>.twpack
cargo run --locked --package tilewright-cli -- diff --allow allow.jsonc baseline.twpack fixtures/basic
cargo run --locked --package tilewright-cli -- tx preview edit.jsonc fixtures/basic
cargo run --locked --package tilewright-cli -- tx apply edit.jsonc fixtures/basic undo.jsonc
```

`validate` prints one line per problem (`path:line:column: code: message`), or
a JSON array with `--json`, and a summary of planes, chunks, stairwells and
definitions when the tree is valid. `compile` writes `<sha256>.twpack` atomically and
never replaces a different file. `inspect` verifies a pack and prints its
metadata and counts. `diff` reports the IDs removed, added and renamed
between two worlds, each a source root or a pack, and exits 1 when one was
removed or renamed without the allowlist accepting it. `tx preview` carries
out a transaction in memory and lists the files it would change; `tx
rebase` replays it on the tree as it is and records the new base; `tx
apply` writes its inverse, then applies it: with every guarantee on Linux,
and as a best effort on macOS and Windows, where it is supported only in
trees no one else can change and without access control lists of their
own, and runs only with `--unchecked-access`, which accepts that those
are not checked, as it does on Linux for trees on any file system but
ext2/3/4, XFS, Btrfs, tmpfs, F2FS, ZFS and bcachefs, a container's overlay
root included (keep the tree on a bind-mounted local volume there), and
where it cannot tell the file system, as without a readable `/proc` (see
SECURITY.md and docs/spec/TRANSACTIONS.md section 9).
`fixtures/basic` is a small synthetic world that uses every feature of the
format except terrain transitions, which `fixtures/terrain` shows, and
variants and mixes, which `fixtures/variants` shows.

## Releases

Each merge to `main` is released once the first release exists, as in
the renderer and the editor. A release is an immutable GitHub release
`vX.Y.Z`. It holds the `tilewright` CLI for Linux (x86_64 and ARM64,
static), macOS (Intel and Apple silicon) and Windows x86_64, a source
archive, the browser pack reader's npm tarball and the five public
crates' archives, with `SHA256SUMS` and build provenance attestations. It
also tags the Go module `go/vX.Y.Z`. The release that first carries a crate
version publishes those crates to crates.io at it, from its exact
archives, once crates.io publication is on. Versions stay at 0.x until
format 1.0. See [docs/RELEASING.md](docs/RELEASING.md) for what is
released, how to verify it, and how to turn on npm and crates.io
publication.

## Development

Rust 1.97.1, Go 1.27.2 and, for the browser package's tests, Node.js
26.15.0 are pinned. `tools/validate.sh` also builds the browser package with
the wasm tools that `tools/build-wasm.sh` pins and downloads once.

```sh
tools/validate.sh
```

Where the temporary directory is on a file system publishing does not
check, such as a container's overlay root, `tools/validate.sh` runs its
transaction round trip with `--unchecked-access` and says so; with `CI`
set it does not, so CI shows that an apply needs no consent there.

Development is primarily agent-driven, under maintainer direction, review,
tests and repository validation. Direct human-written code contributions are
welcome under the same controls. Commits and pull-request titles use
Conventional Commits.

## License

MIT. Game content handled by the toolkit keeps its own credits and licenses.
