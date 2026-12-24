# Tilewright pieces, version 1

Status: draft.

A content pack ([PACK.md](PACK.md)) holds everything about a world, traps,
keys and secret doors included, so it cannot be given to players. A **piece**
is what may be given: how one chunk of the world looks and what blocks the way
there, cut from a pack by rules that the game supplies. A server cuts its pack
when it starts and hands pieces out as players come near; a browser draws them.

This document defines the format of a piece, the rules, and how hidden rooms
are found. The Go package `twpiece` cuts, writes and reads pieces, and the
browser module `@seraphinastudios/tilewright-pack/piece` reads them.

## 1. What a piece says

- For each ground layer, what each tile's ground is like.
- The height of each tile's ground, and the zone it is in, by the zone fields
  the rules let through.
- Things on tiles: how each looks, its height above the ground, and whether it
  fills the tile, has a round body or none, stops sight, or is a roof.

It does not say where it belongs, and holds no definition IDs, zone names,
object uids, exits' destinations or count of what was left out. A tile that was
left out is the same as an empty one. The same chunk content therefore gives
the same bytes, and a piece in a player's cache stays right for as long as its
name is asked for.

A piece's **name** is the first 16 bytes of the SHA-256 of its data, written as
32 lowercase hexadecimal digits. The data is not compressed; that is left to
whatever carries it.

## 2. Format

Integers are LEB128 varints of at most 64 bits, in the fewest bytes that hold
them; **signed** ones are zigzag-encoded and fit 32 bits. `u8` is a byte.
An **index + 1** is 0 for none.

```text
piece      = "TWPC" u8(version = 1) u8(chunk size, 1 to 255) u8(ground layers)
             strings zones looks ground heights zone-grid things
strings    = count { length bytes }
zones      = count { fields }
looks      = count { tag layer sub-layer u8(flags) fields }
ground     = { look index + 1 for every tile } for every ground layer
heights    = { signed for every tile }
zone-grid  = { zone index + 1 for every tile }
things     = count { tile step, look index, signed z }
fields     = count { name value }
```

Tiles are numbered row by row: `y * chunk size + x`.

**Strings** are UTF-8, each once, in ascending order of their bytes. Other
parts name them by index.

**Looks.** `tag` and `layer` are string indexes + 1, of strings that are not
empty. The tag is a word from the
rules; the layer is a render layer of the game's profile. `sub-layer` is signed
and fits 16 bits. The flags:

| Bits | Meaning |
| --- | --- |
| 0–1 | Body: 0 none, 1 fills the tile, 2 round. 3 is not allowed |
| 2 | Stops sight |
| 3 | Is a roof |
| 4 | Drawn only for a viewer on its own layer |
| 5–7 | 0 |

**Fields** are ordered by name index, each name once; a name is not empty. A
value is a `u8` and what follows it:

| Byte | Value |
| --- | --- |
| 0, 1 | false, true |
| 2 | An integer, 0 or more: a varint |
| 3 | An integer below 0: its magnitude, a varint |
| 4 | Any other number: a little-endian IEEE 754 double |
| 5 | A string: its index |

Integers lie within ±(2^53 − 1). A double is finite, and is not a whole number
in that range, so that a number has one form.

**Things** are ordered by tile; on one tile they lie in the order of the pack.
`tile step` is the difference from the previous thing's tile, or the tile
itself for the first.

## 3. Limits and reading

| Limit | Value |
| --- | --- |
| Piece | 1 MiB |
| Strings, looks, zones | 65,536 each |
| Things | 262,144 |
| String | 1,024 bytes |
| Fields of a look or zone | 64 |
| Ground layers | 8 |

A reader refuses data that breaks any rule above, that ends early, or that goes
on after the last thing. It checks a count against the bytes that are left
before it takes memory for it. A string that nothing uses is allowed, and so are
equal looks and equal zones; cutting makes none. A reader refuses every other version.

Every reader runs
[`fixtures/pieces/conformance.json`](../../fixtures/pieces/README.md).

## 4. Rules

The rules are a strict JSON document from the game. Tilewright knows no kinds
of object and no numbers of its own. `fixtures/pieces/rules.json` is an example.

| Member | Meaning |
| --- | --- |
| `format` | `"tilewright.piece-rules/1"` |
| `inherits` | The field in which a definition names the one it takes other fields from |
| `kind` | The field by which the report counts objects. It decides nothing |
| `layer_field` | The field in which a definition names its render layer, for objects that do not set one |
| `defaults` | What a missing field means. A field with its default value is not sent |
| `starts` | The tiles where people begin; at least one |
| `show` | What is sent, as `{"when", "tag", "fields"}`. The first that matches counts. **What none matches stays out** |
| `bodies` | What blocks the way, as `{"when", "is"}`, where `is` is `none`, `square` or `round`. The first that matches counts |
| `opaque` | What stops sight |
| `ground` | Objects one can stand on. Ground layers always are |
| `doors` | What can be opened: people pass it, whatever body it has |
| `passages` | What looks like a wall and lets people pass |
| `hidden_exits` | Exits nobody sees. An exit or stairwell that is not sent is one in any case |
| `roofs` | What covers the places below it |
| `zones` | `fields`: the zone properties sent. `open_sky`: which zones have the sky above them |

A field is named by its path, such as `light.strength`. Its value is the
object's own, else that of its definition, else of the nearest definition that
one inherits from, else the default. A **condition** maps fields to a value or
a list of values, and matches when each field has one of them; a field that
holds a list matches when one of its items does. `null` stands for a field that
is missing. `opaque` and the lists after it in the table are lists of
conditions, one of which must match. A condition names at least one field, and at least one
value for each: an empty one would match everything. No member is given twice.

Rules cover the ground layers too, whose definitions are matched in the same
way. Water that nobody can wade through needs a body, or it counts as a way.

Cutting fails, rather than leave a secret half hidden, when

- a passage would not be sent, for the gap would show, or
- a hidden exit would be sent.

A passage is sent as if it filled its tile. Its fields are sent as they are, so
rules must not send the one that tells it from a wall. A passage is
reported when its tile is like none that holds an ordinary wall: the same
ground, zone and things.

## 5. Hidden rooms

A **hidden room** is a place that people can stand on, but cannot reach from
the starts without a passage or a hidden exit.

1. **Reached.** From the starts, one walks to neighbouring tiles that have
   ground and no body, through doors, and along visible exits and the ends of
   stairwells in the directions they lead. A diagonal step needs both tiles
   beside it to have ground, and no body that fills them unless it is a door. Passages count as walls.
2. **Seen.** From there one sees over ground that cannot be walked on, up to
   the first tile that stops sight, the first door, or the end of the ground.
   Between two walls that meet at a corner, only what closes the corner is
   seen: something opaque that fills its tile.
3. **Under the open sky.** What has no ground or roof on a higher layer above
   it, in a zone with a sky, can be seen from afar, hidden or not.

Ordinary pieces hold these tiles. Of any other tile they hold only a roof under
the open sky, with the tile's height and zone: a hole in it would show that
something is there. Solid rock that nobody sees is left out for the same reason.

The rest of what people can stand on are the hidden rooms. A room is what
hangs together by walking, by exits in either direction, or by sight. It has
pieces of its own, with its tiles and what is seen from them. Where one of
them and an ordinary piece of the same chunk both hold a tile, they hold the
same things, except that the ordinary one may hold only its roof: **the room's
tile replaces the ordinary one**.

A server must tell a player nothing of a room they have not found, not even
its pieces' names.

Rooms marked **open** can be seen from an ordinary place over ground that
cannot be walked on, such as an island in a lake. That place is left out like
any other, so either the content or the rules want a second look.

## 6. What ordinary pieces do not give away

Take a world, and the same world with walls in place of its passages and
without what lies in its hidden rooms, except roofs, heights and zones. Both
have the same ordinary pieces, byte for byte. The fixtures check this.

The content can still give a room away. Cutting reports what it can:

- A passage on a tile like that of no ordinary wall.
- A place below the open sky that is left out because something above that is
  left out too covers it, such as a hidden room. It looks like a hole.
- A room that can be seen from an ordinary place.

It also reports passages more than two tiles thick, whose middle is in no
piece.

It does not notice these:

- A height or zone of a hidden floor that differs from what is around it, below
  a roof on the same tiles.
- A passage whose height differs from that of the walls beside it.
- A wall inside a hidden room that closes a corner of an ordinary one.
- Empty space between corridors, where a room would fit.
