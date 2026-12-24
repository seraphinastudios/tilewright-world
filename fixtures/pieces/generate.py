#!/usr/bin/env python3
# Copyright 2026 Seraphina Studios
# SPDX-License-Identifier: MIT
"""Writes the source tree of a small made-up world with hidden rooms.

usage: generate.py DIRECTORY [--plain]

With --plain, the world has no secrets: every passage is an ordinary wall,
and there is nothing behind it but a roof. Its ordinary pieces must be the same bytes as
those of the world with secrets, or an ordinary piece would tell the two
apart. README.md describes the world.
"""

import json
import pathlib
import sys

SIZE = 32

# '#' is a wall, 'r' solid rock, '~' water and 'R' a roof. D and G are doors,
# T a tree, B a bed, H a lantern, S the foot of a stairwell, and L, U and V are ladders. I is
# an island. Only the world with secrets has: '%', a wall that lets people
# pass; e, a trapdoor nobody sees; o, hidden floor
# with its roof on the same tile; and a, b, c, * and i, the floor of hidden
# rooms, some with a bed, a chest or a lamp, and a hidden island.
STREET = """
................................
..#####################.........
..#......#aaaaa#......#.........
..#......%aaaac#......#....T....
..#.B....#aabaa#......#...T.T...
..#......#aaaaa#......#....T..H.
..####D########%####G##.........
................................
................................
....V.........L.................
................................
.....................S..........
...e............................
................................
................~~~~~.....####..
................~~I~~.....%oo#..
................~~~~~.....####..
................................
"""
UPSTAIRS = """
                                
  RRRRRRRRRRRRRRRRRRRRR         
  RRRRRRRRRRRRRRRRRRRRR         
  RRRRRRRRRRRRRRRRRRRRR         
  RRRRRRRRRRRRRRRRRRRRR         
  RRRRRRRRRRRRRRRRRRRRR         
  RRRRRRRRRRRRRRRRRRRRR         
                                
                                
                                
                                
                     ..         
"""
CAVE = """
rrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrr
rrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrr
rrrr#################rrrrrrrrrrr
rrrr#...~~~~...#aaaa#rrrrrrrrrrr
rrrr#...~~~~...%aa*a#rrrrrrrrrrr
rrrr#..........#aaaa#rrrrrrrrrrr
rrrr####~~~~#########rrrrrrrrrrr
rrrrrrr#~~i~#rrrrrrrrrrrrrrrrrrr
rrrrrrr######rrrrrrrrrrrrrrrrrrr
rrrrrrrrrrrrr###rrrrrrrrrrrrrrrr
rrrrrrrrrrrrr#U#rrrrrrrrrrrrrrrr
rrrrrrrrrrrrr#.#rrrrrrrrrrrrrrrr
rrrrrrrrrrrrr#.###rrrrrrrrrrrrrr
rrrrrrrrrrrrr#.TT#rrrrrrrrrrrrrr
rrrrrrrrrrrrr#...#rrrrrrrrrrrrrr
rrrrrrrrrrrrr#####rrrrrrrrrrrrrr
"""
VAULT = """
aaaa
ac*a
aaaa
"""

DEFINITIONS = {
    "grass": {"face": "grass", "kind": "ground", "layer": "floor"},
    "stone": {"face": "stone", "kind": "ground", "layer": "floor"},
    "planks": {"base": "stone", "face": "planks"},
    "water": {"face": "water", "kind": "ground", "layer": "floor", "medium": ["water"], "frames": 4, "seconds": 0.25},
    "rock": {"face": "rock", "kind": "wall", "layer": "wall", "solid": True, "opaque": True},
    "wall": {"face": "wall", "kind": "wall", "layer": "wall", "solid": True, "opaque": True},
    # Looks like the wall, but one can walk through it.
    "false_wall": {"base": "wall", "solid": False, "note": "a secret"},
    "roof": {"face": "roof", "kind": "wall", "layer": "roof", "covers": True},
    "door": {"face": "door", "kind": "door", "layer": "wall", "opaque": True},
    "gate": {"face": "gate", "kind": "door", "layer": "wall"},
    "tree": {"face": "tree", "kind": "scenery", "layer": "item", "solid": True, "sway": {"degrees": 2.5, "seconds": 3}},
    "bed": {"face": "bed", "kind": "scenery", "layer": "item"},
    "lamp": {"face": "lamp", "kind": "scenery", "layer": "item", "light": {"strength": 6, "color": "ffd080"}},
    "ladder": {"face": "ladder", "kind": "exit", "layer": "item"},
    "trapdoor": {"face": "trapdoor", "kind": "exit", "layer": "item", "unseen": True},
    "steps": {"face": "steps", "kind": "exit", "layer": "item"},
    "chest": {"face": "chest", "kind": "treasure", "layer": "item"},
    "trap": {"face": "spikes", "kind": "trap", "layer": "item", "unseen": True},
}


def write(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=1) + "\n", encoding="utf-8", newline="\n")


def chunk(plane, layer, picture, floor, secrets, zone=None, height=None):
    """Turns a picture into a chunk. '.' and most objects have the floor."""
    rows = picture.strip("\n").split("\n")
    rows = [row.ljust(SIZE) for row in rows] + [" " * SIZE] * (SIZE - len(rows))
    ground, objects = [], []
    names = {"g": floor, "w": "water", "s": "stone"}

    def put(x, y, proto, **more):
        objects.append({"at": [x, y], "proto": proto, **more})

    for y, row in enumerate(rows):
        cells = ""
        for x, sign in enumerate(row):
            if not secrets:
                sign = {"e": ".", "%": "#", "o": "R", **dict.fromkeys("abc*i", " ")}.get(sign, sign)
            cells += {" ": ".", "R": ".", "~": "w", "r": "s", "i": "g"}.get(sign, "g")
            if sign == "#":
                put(x, y, "wall")
            elif sign == "%":
                put(x, y, "false_wall")
            elif sign == "r":
                put(x, y, "rock")
            elif sign in "Ro":
                put(x, y, "roof")
            elif sign == "D":
                put(x, y, "door", fields={"key": "the brass key", "light": {"strength": 1}})
            elif sign == "G":
                put(x, y, "gate")
            elif sign == "T":
                put(x, y, "tree", z=2)
            elif sign in "Bb":
                put(x, y, "bed", sub_layer=-1)
            elif sign == "c":
                put(x, y, "chest", inventory=[{"proto": "lamp"}])
            elif sign == "*":
                put(x, y, "lamp")
            elif sign == "H":
                put(x, y, "lamp", fields={"face": "lantern", "frames": 2, "seconds": 1.5, "opaque": True})
            elif sign == "L":
                put(x, y, "ladder", portal={"layer": -1, "at": [14, 10]})
            elif sign == "V":
                put(x, y, "ladder", portal={"layer": -1, "at": [5, 4]})
            elif sign == "U":
                put(x, y, "ladder", portal={"anchor": "square"})
                put(x, y, "trap")
            elif sign == "e":
                put(x, y, "trapdoor", portal={"plane": "vault", "layer": 0, "at": [1, 1]})
        ground.append(cells)
    used = {key: value for key, value in names.items() if any(key in row for row in ground)}
    terrain = {}
    if used:
        terrain["floor"] = {"palette": used, "rows": ground}
    if zone:
        terrain["zone"] = {"palette": {"z": zone}, "fill": "z"}
    if height:
        terrain["height"] = {"rows": [[height(x, y) for x in range(SIZE)] for y in range(SIZE)]}
    return {
        "format": "tilewright.chunk/1", "plane": plane, "layer": layer, "chunk": [0, 0],
        "terrain": terrain, "objects": objects,
    }


def fields(**types):
    return {"format": "tilewright.schema/1", "fields": types}


def main():
    root = pathlib.Path(sys.argv[1])
    secrets = "--plain" not in sys.argv[2:]
    write(root / "world.jsonc", {
        "format": "tilewright.world/1", "profile": "profile/profile.jsonc",
        "planes": ["town", "vault"] if secrets else ["town"],
    })
    write(root / "profile/profile.jsonc", {
        "format": "tilewright.profile/1", "id": "pieces", "version": "1.0.0",
        "projection": {"kind": "isometric", "tile_width": 48, "tile_height": 24},
        "render_layers": ["floor", "mask", "item", "wall", "roof"], "ground_layers": ["floor", "mask"],
        "definition_types": {"proto": {"schema": "schema/proto.jsonc"}},
        "object_fields": "schema/object.jsonc", "zone_properties": "schema/zone.jsonc", "layer_height": 50,
    })
    boolean, integer, number, text = ({"type": name} for name in ("boolean", "integer", "number", "string"))
    light = {"type": "object", "fields": {"strength": integer, "color": text}}
    write(root / "profile/schema/proto.jsonc", fields(
        base={"type": "reference", "target": "proto"}, face=text, kind=text, layer=text, note=text,
        solid=boolean, opaque=boolean, covers=boolean, unseen=boolean, frames=integer, seconds=number,
        medium={"type": "list", "items": text}, light=light,
        sway={"type": "object", "fields": {"degrees": number, "seconds": number}},
    ))
    write(root / "profile/schema/object.jsonc", fields(
        key=text, light=light, face=text, frames=integer, seconds=number, opaque=boolean,
    ))
    write(root / "profile/schema/zone.jsonc", fields(sky=boolean, music=text, daylight=integer))
    for name, values in DEFINITIONS.items():
        write(root / f"defs/proto/{name}.jsonc", {
            "format": "tilewright.def/1", "type": "proto", "id": name, "fields": values,
        })
    for plane in ("town", "vault") if secrets else ("town",):
        write(root / f"planes/{plane}/plane.jsonc", {
            "format": "tilewright.plane/1", "id": plane, "title": plane, "kind": "shared", "chunk_size": SIZE,
            **({"default_zone": "town"} if plane == "town" else {}),
        })
    write(root / "planes/town/zones.jsonc", {"format": "tilewright.zones/1", "zones": [
        {"id": "town", "name": "Town", "properties": {"sky": True, "music": "calm", "daylight": 100}},
        {"id": "caves", "parent": "town", "name": "Caves", "properties": {"sky": False, "daylight": -5}},
    ]})
    write(root / "planes/town/anchors.jsonc", {
        "format": "tilewright.anchors/1", "anchors": [{"id": "square", "layer": 0, "at": [14, 8]}],
    })
    write(root / "planes/town/stairwells.jsonc", {"format": "tilewright.stairwells/1", "stairwells": [
        {"id": "lookout", "steps": [
            {"layer": 0, "at": [21, 11], "proto": "steps"}, {"layer": 1, "at": [22, 11], "proto": "steps"},
        ]},
        # Its upper end is in a chunk with nothing else, and nobody can stand there.
        {"id": "ledge", "steps": [
            {"layer": 0, "at": [31, 13], "proto": "steps"}, {"layer": 1, "at": [32, 13], "proto": "steps"},
        ]},
    ]})
    layers = root / "planes/town/layers"
    write(layers / "0/0_0.jsonc", chunk("town", 0, STREET, "grass", secrets, height=lambda x, y: max(0, y - 14) * 3))
    write(layers / "1/0_0.jsonc", chunk("town", 1, UPSTAIRS, "planks", secrets))
    write(layers / "-1/0_0.jsonc", chunk("town", -1, CAVE, "stone", secrets, zone="caves"))
    if secrets:
        write(root / "planes/vault/layers/0/0_0.jsonc", chunk("vault", 0, VAULT, "stone", secrets))


if __name__ == "__main__":
    main()
