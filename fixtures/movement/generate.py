#!/usr/bin/env python3
# Copyright 2026 Seraphina Studios
# SPDX-License-Identifier: MIT
"""Writes fixtures/movement/vectors.json to standard output.

A model of the movement rule of docs/spec/FORMAT.md section 5.1, kept apart
from the Rust implementation, computes every expected value. Regenerate
with:

    python3 fixtures/movement/generate.py > fixtures/movement/vectors.json
"""

import json

S = 32
MAXU = 4294967295
I32MIN, I32MAX = -2147483648, 2147483647

def judge(m, a, b):
    d = b - a
    n = abs(d)
    if n <= m["max_step"]:
        return "step"
    if d > 0:
        return "blocked"
    u = m["fall_unit"]
    return {"fall": -(-n // u)}

def edges(case):
    m = case["movement"]
    if m is None:
        return 0, []
    layer = case["layer"]
    tiles = {}
    content = set()
    for c in case["chunks"]:
        if c["layer"] != layer:
            continue
        cx, cy = c["chunk"]
        has = any(h[2] != 0 for h in c.get("heights", [])) or c.get("objects") or c.get("ground") or c.get("zone")
        if not has:
            continue
        content.add((cx, cy))
        for x in range(S):
            for y in range(S):
                tiles[(cx * S + x, cy * S + y)] = 0
        for x, y, h in c.get("heights", []):
            tiles[(cx * S + x, cy * S + y)] = h
    judged = 0
    out = []
    for (x, y), h in tiles.items():
        for b in ((x + 1, y), (x, y + 1)):
            if b in tiles:
                judged += 1
                hb = tiles[b]
                if hb != h:
                    out.append({"a": [x, y], "b": list(b), "heights": [h, hb],
                                "a_to_b": judge(m, h, hb), "b_to_a": judge(m, hb, h)})
    out.sort(key=lambda e: (e["a"][1], e["a"][0], e["b"][1], e["b"][0]))
    return judged, out

EX = {"max_step": 12, "fall_unit": 50}
steps = []
def st(m, f, t, note=None):
    v = {"movement": m, "from": f, "to": t, "expect": judge(m, f, t)}
    if note: v["note"] = note
    steps.append(v)
# Every row of the section 5.1 table, both directions.
for a, b in [(0, 4), (0, 12), (0, 13), (0, 50), (0, 120), (I32MIN, I32MAX)]:
    st(EX, a, b); st(EX, b, a)
st(EX, 7, 7, "level")
st(EX, -5, 7, "climb of 12 across zero")
st(EX, 7, -6, "drop of 13 across zero")
st(EX, 0, -100, "drop of exactly two fall units")
st(EX, 0, -101, "a remainder adds one fall")
Z = {"max_step": 0, "fall_unit": 1}
st(Z, 3, 3, "max_step 0: level is a step")
st(Z, 3, 4, "max_step 0: every climb is blocked")
st(Z, 4, 3, "max_step 0: every drop is a fall")
st(Z, I32MAX, I32MIN, "fall_unit 1: the largest count of falls")
st(Z, I32MIN, I32MAX)
M = {"max_step": MAXU, "fall_unit": 1}
st(M, I32MIN, I32MAX, "max_step 4,294,967,295: no limit")
st(M, I32MAX, I32MIN)
st({"max_step": 0, "fall_unit": MAXU}, I32MAX, I32MIN, "fall_unit 4,294,967,295: one fall")
st({"max_step": 0, "fall_unit": MAXU}, I32MAX, I32MIN + 1, "just under one fall_unit")
st({"max_step": MAXU - 1, "fall_unit": 2}, I32MAX, I32MIN, "max_step one short of the extremes")
st({"max_step": MAXU - 1, "fall_unit": 2}, I32MIN, I32MAX)
st({"max_step": 2147483647, "fall_unit": 2147483648}, 0, I32MIN, "drop of 2^31 over a 2^31 unit")
st({"max_step": 2147483647, "fall_unit": 2147483647}, 0, I32MIN, "drop of 2^31 over 2^31 - 1")

cases = []
def case(name, m, chunks, layer=0):
    j, e = edges({"movement": m, "chunks": chunks, "layer": layer})
    cases.append({"name": name, "movement": m, "layer": layer, "chunks": chunks,
                  "expect": {"judged": j, "edges": e}})

case("example table rows in one chunk", EX, [
    {"layer": 0, "chunk": [0, 0], "heights": [[2, 2, 4], [6, 2, 12], [10, 2, 13], [14, 2, 50], [18, 2, 120],
                                              [2, 6, I32MIN], [3, 6, I32MAX]]}])
case("max_step 0", Z, [
    {"layer": 0, "chunk": [0, 0], "heights": [[1, 1, 1], [5, 5, -1]]}])
case("max_step 4,294,967,295", M, [
    {"layer": 0, "chunk": [0, 0], "heights": [[1, 1, I32MIN], [2, 1, I32MAX]]}])
case("chunk borders, negative chunks included", EX, [
    {"layer": 0, "chunk": [0, 0], "heights": [[31, 0, 0], [0, 31, -30], [0, 5, 20]]},
    {"layer": 0, "chunk": [1, 0], "heights": [[0, 0, 20]]},
    {"layer": 0, "chunk": [0, 1], "objects": [[9, 9]]},
    {"layer": 0, "chunk": [-1, 0], "heights": [[31, 5, 7]]},
    {"layer": 0, "chunk": [-1, -1], "heights": [[31, 31, -200]]}])
case("empty and missing chunks are not judged", EX, [
    {"layer": 0, "chunk": [0, 0], "heights": [[31, 3, 13], [0, 3, -13], [3, 0, 40], [3, 31, 60]]},
    {"layer": 0, "chunk": [1, 0], "heights": [[0, 3, 0]], "note": "present but empty"},
    {"layer": 0, "chunk": [-1, 0], "objects": [[31, 3]], "note": "only an object: content"},
    {"layer": 0, "chunk": [0, -1], "zone": [[0, 0]], "note": "only a zone cell: content"},
    {"layer": 0, "chunk": [2, 0], "ground": [[0, 0]], "note": "only a ground cell: content, but not next to (0, 0)"}])
case("an empty chunk raised by one tile is judged whole", EX, [
    {"layer": 0, "chunk": [0, 0], "heights": [[2, 0, 1]]}])
LAYERS = [
    {"layer": 0, "chunk": [0, 0], "heights": [[4, 4, 4]]},
    {"layer": 1, "chunk": [0, 0], "heights": [[4, 4, 4], [5, 4, 100]]},
    {"layer": 1, "chunk": [1, 0], "heights": [[0, 0, 1]]},
    {"layer": -1, "chunk": [0, 0], "heights": []}]
case("layers are never compared: layer 0", EX, LAYERS, 0)
case("layers are never compared: layer 1", EX, LAYERS, 1)
case("layers are never compared: an empty layer", EX, LAYERS, -1)
case("a profile without movement judges nothing", None, [
    {"layer": 0, "chunk": [0, 0], "heights": [[1, 1, 100]]},
    {"layer": 0, "chunk": [1, 0], "objects": [[0, 0]]}])

doc = {"format": "tilewright.movement-vectors/1", "chunk_size": S, "steps": steps, "planes": cases}
def one(v):
    return json.dumps(v, separators=(", ", ": "))
def lines(items, indent):
    pad = " " * indent
    return "[\n" + ",\n".join(pad + one(i) for i in items) + "\n" + " " * (indent - 2) + "]"
out = ['{', '  "format": "tilewright.movement-vectors/1",', '  "chunk_size": 32,',
       '  "steps": ' + lines(steps, 4) + ',', '  "planes": [']
blocks = []
for c in cases:
    b = ['    {', '      "name": ' + one(c["name"]) + ',', '      "movement": ' + one(c["movement"]) + ',',
         '      "layer": ' + one(c["layer"]) + ',', '      "chunks": ' + lines(c["chunks"], 8) + ',',
         '      "expect": {', '        "judged": ' + one(c["expect"]["judged"]) + ',',
         '        "edges": ' + (lines(c["expect"]["edges"], 10) if c["expect"]["edges"] else "[]"), '      }', '    }']
    blocks.append("\n".join(b))
out.append(",\n".join(blocks))
out += ['  ]', '}']
print("\n".join(out))
