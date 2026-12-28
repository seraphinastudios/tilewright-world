// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use super::{Edge, Move};
use crate::{Chunk, Grid, Movement, Object, Plane, PlaneKind, load};
use std::{collections::BTreeMap, path::Path};
use tilewright_jsonc::{Document, Limits, Value};

fn fixture(path: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(path)
}

fn integer(value: &Value) -> i64 {
    value.as_i64().expect("an integer")
}

fn pair(value: &Value) -> [i64; 2] {
    let items = value.as_array().expect("a pair");
    assert_eq!(items.len(), 2);
    [integer(&items[0]), integer(&items[1])]
}

fn read_movement(value: &Value) -> Option<Movement> {
    if matches!(value, Value::Null { .. }) {
        return None;
    }
    let field = |key| u32::try_from(integer(value.get(key).expect(key))).expect("a u32");
    Some(Movement {
        max_step: field("max_step"),
        fall_unit: field("fall_unit"),
    })
}

fn read_move(value: &Value) -> Move {
    match value.as_str() {
        Some("step") => Move::Step,
        Some("blocked") => Move::Blocked,
        Some(other) => panic!("unknown move {other}"),
        None => {
            Move::Fall(u32::try_from(integer(value.get("fall").expect("fall"))).expect("a u32"))
        }
    }
}

/// The tiles a vector chunk lists under `key`, as cell indices.
fn cells(chunk: &Value, key: &str) -> Vec<(usize, Option<i32>)> {
    chunk
        .get(key)
        .and_then(Value::as_array)
        .unwrap_or_default()
        .iter()
        .map(|tile| {
            let items = tile.as_array().expect("a tile");
            let x = usize::try_from(integer(&items[0])).unwrap();
            let y = usize::try_from(integer(&items[1])).unwrap();
            assert!(x < 32 && y < 32);
            let height = items.get(2).map(|h| i32::try_from(integer(h)).unwrap());
            (y * 32 + x, height)
        })
        .collect()
}

fn marked(cells: &[(usize, Option<i32>)]) -> Grid {
    let mut grid = Grid {
        palette: Vec::new(),
        cells: vec![0; 32 * 32],
    };
    if !cells.is_empty() {
        grid.palette.push("x".to_owned());
        for (index, _) in cells {
            grid.cells[*index] = 1;
        }
    }
    grid
}

fn object(index: usize) -> Object {
    Object {
        uid: None,
        at: Some([
            u16::try_from(index % 32).unwrap(),
            u16::try_from(index / 32).unwrap(),
        ]),
        proto: "thing".to_owned(),
        variant: None,
        layer: None,
        sub_layer: 0,
        z: 0,
        fields: Vec::new(),
        portal: None,
        inventory: Vec::new(),
        custom: None,
    }
}

fn read_plane(chunks: &Value) -> Plane {
    let mut plane = Plane {
        id: "vectors".to_owned(),
        title: None,
        kind: PlaneKind::Shared,
        chunk_size: 32,
        default_zone: None,
        canonical: String::new(),
        zones: BTreeMap::new(),
        anchors: BTreeMap::new(),
        stairwells: BTreeMap::new(),
        chunks: BTreeMap::new(),
    };
    for chunk in chunks.as_array().expect("chunks") {
        let layer = i32::try_from(integer(chunk.get("layer").unwrap())).unwrap();
        let [cx, cy] = pair(chunk.get("chunk").unwrap());
        let mut heights = vec![0; 32 * 32];
        for (index, height) in cells(chunk, "heights") {
            heights[index] = height.expect("a height");
        }
        let built = Chunk {
            path: String::new(),
            ground: vec![marked(&cells(chunk, "ground"))],
            heights,
            zones: marked(&cells(chunk, "zone")),
            objects: cells(chunk, "objects")
                .into_iter()
                .map(|(index, _)| object(index))
                .collect(),
        };
        assert!(plane.chunks.insert((layer, cx, cy), built).is_none());
    }
    plane
}

/// Runs `fixtures/movement/vectors.json`, which other implementations
/// share (its README).
#[test]
fn vectors() {
    let text = std::fs::read_to_string(fixture("movement/vectors.json")).unwrap();
    let document = Document::parse(text, &Limits::default()).unwrap();
    let root = document.root();
    assert_eq!(
        root.get("format").and_then(Value::as_str),
        Some("tilewright.movement-vectors/1")
    );
    assert_eq!(root.get("chunk_size").map(integer), Some(32));

    let steps = root.get("steps").and_then(Value::as_array).unwrap();
    assert!(!steps.is_empty());
    for vector in steps {
        let movement = read_movement(vector.get("movement").unwrap()).unwrap();
        let from = i32::try_from(integer(vector.get("from").unwrap())).unwrap();
        let to = i32::try_from(integer(vector.get("to").unwrap())).unwrap();
        let expected = read_move(vector.get("expect").unwrap());
        assert_eq!(
            movement.step(from, to),
            expected,
            "{movement:?} {from} -> {to}"
        );
    }

    let planes = root.get("planes").and_then(Value::as_array).unwrap();
    assert!(!planes.is_empty());
    let mut profile = load(&fixture("basic")).unwrap().profile().clone();
    for vector in planes {
        let name = vector.get("name").and_then(Value::as_str).unwrap();
        let movement = read_movement(vector.get("movement").unwrap());
        let layer = i32::try_from(integer(vector.get("layer").unwrap())).unwrap();
        let plane = read_plane(vector.get("chunks").unwrap());
        let expect = vector.get("expect").unwrap();
        let judged = usize::try_from(integer(expect.get("judged").unwrap())).unwrap();
        let mut expected: Vec<Edge> = expect
            .get("edges")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .map(|edge| {
                let heights = pair(edge.get("heights").unwrap());
                Edge {
                    a: pair(edge.get("a").unwrap()),
                    b: pair(edge.get("b").unwrap()),
                    heights: heights.map(|height| i32::try_from(height).unwrap()),
                    a_to_b: read_move(edge.get("a_to_b").unwrap()),
                    b_to_a: read_move(edge.get("b_to_a").unwrap()),
                }
            })
            .collect();

        profile.movement = movement;
        let edges: Vec<Edge> = profile.movement_edges(&plane, layer).collect();
        if let Some(movement) = movement {
            assert_eq!(edges, movement.edges(&plane, layer).collect::<Vec<_>>());
        }
        assert_eq!(edges.len(), judged, "{name}: judged edges");
        let mut unique = edges
            .iter()
            .map(|edge| (edge.a, edge.b))
            .collect::<Vec<_>>();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), judged, "{name}: an edge came twice");
        let mut uneven: Vec<Edge> = Vec::new();
        for edge in edges {
            let along = [edge.b[0] - edge.a[0], edge.b[1] - edge.a[1]];
            assert!(along == [1, 0] || along == [0, 1], "{name}: {edge:?}");
            if edge.heights[0] == edge.heights[1] {
                assert_eq!((edge.a_to_b, edge.b_to_a), (Move::Step, Move::Step));
            } else {
                uneven.push(edge);
            }
        }
        let key = |edge: &Edge| (edge.a[1], edge.a[0], edge.b[1], edge.b[0]);
        uneven.sort_by_key(key);
        expected.sort_by_key(key);
        assert_eq!(uneven, expected, "{name}");
    }
}

/// `step` against a wide-integer statement of the rule.
#[test]
fn step_matches_the_rule() {
    let heights = [
        i32::MIN,
        i32::MIN + 1,
        -1_000_000,
        -51,
        -50,
        -13,
        -12,
        -1,
        0,
        1,
        12,
        13,
        49,
        50,
        51,
        1_000_000,
        i32::MAX - 1,
        i32::MAX,
    ];
    let limits = [0, 1, 12, 13, 50, u32::MAX / 2, u32::MAX - 1, u32::MAX];
    for max_step in limits {
        for fall_unit in limits.iter().copied().filter(|unit| *unit > 0) {
            let movement = Movement {
                max_step,
                fall_unit,
            };
            for from in heights {
                for to in heights {
                    let d = i128::from(to) - i128::from(from);
                    let expected = if d.abs() <= i128::from(max_step) {
                        Move::Step
                    } else if d > 0 {
                        Move::Blocked
                    } else {
                        let unit = i128::from(fall_unit);
                        Move::Fall(u32::try_from((-d + unit - 1) / unit).unwrap())
                    };
                    assert_eq!(movement.step(from, to), expected);
                }
            }
        }
    }
}

#[test]
fn a_fall_unit_of_zero_counts_as_one() {
    let movement = Movement {
        max_step: 0,
        fall_unit: 0,
    };
    assert_eq!(movement.step(5, 2), Move::Fall(3));
}

#[test]
fn content() {
    let empty = Chunk {
        path: String::new(),
        ground: vec![Grid {
            palette: vec!["x".to_owned()],
            cells: vec![0; 32 * 32],
        }],
        heights: vec![0; 32 * 32],
        zones: Grid::default(),
        objects: Vec::new(),
    };
    assert!(!empty.has_content());
    let mut raised = empty.clone();
    raised.heights[5] = -1;
    assert!(raised.has_content());
    let mut zoned = empty.clone();
    zoned.zones.cells = vec![1];
    assert!(zoned.has_content());
    let mut painted = empty.clone();
    painted.ground[0].cells[0] = 1;
    assert!(painted.has_content());
    let mut placed = empty;
    placed.objects.push(object(0));
    assert!(placed.has_content());
}

/// A chunk at the end of the 64-bit range counts as missing, and nothing
/// overflows next to it.
#[test]
fn chunks_beyond_the_coordinate_range() {
    let mut plane = read_plane(&Value::Array {
        items: Vec::new(),
        span: tilewright_jsonc::Span { start: 0, end: 0 },
    });
    let mut raised = Chunk {
        path: String::new(),
        ground: Vec::new(),
        heights: vec![0; 32 * 32],
        zones: Grid::default(),
        objects: Vec::new(),
    };
    raised.heights[0] = 1;
    // The last chunks whose tiles have 64-bit coordinates, each with a
    // chunk with content just past it, which must neither be judged nor
    // overflow the coordinates of an edge into it.
    let high = i64::MAX / 32;
    let low = i64::MIN / 32;
    let last = high - 1;
    for (cx, cy) in [
        (last, 0),
        (high, 0),
        (high + 1, 0),
        (high, high),
        (high, high + 1),
        (low, 0),
        (low - 1, 0),
        (0, low - 1),
        (i64::MAX, 0),
        (0, i64::MIN),
    ] {
        plane.chunks.insert((0, cx, cy), raised.clone());
    }
    let movement = Movement {
        max_step: 0,
        fall_unit: 1,
    };
    let edges: Vec<Edge> = movement.edges(&plane, 0).collect();
    // The four chunks in range are judged whole, and so is the border
    // between the two that touch; the others are not.
    assert_eq!(edges.len(), 4 * 2 * 32 * 31 + 32);
    assert_eq!(edges.iter().map(|edge| edge.a[0]).min(), Some(i64::MIN));
    assert_eq!(edges.iter().map(|edge| edge.b[1]).max(), Some(i64::MAX));
    let border = (last + 1) * 32;
    assert!(
        edges
            .iter()
            .any(|edge| edge.a == [border - 1, 0] && edge.b == [border, 0])
    );
    assert_eq!(edges.iter().map(|edge| edge.b[0]).max(), Some(i64::MAX));
}

/// The loaded fixture's profile holds `movement`, and its edges are those
/// of `Movement::edges`.
#[test]
fn loaded_world() {
    let world = load(&fixture("basic")).unwrap();
    let movement = world.profile().movement.unwrap();
    for plane in world.planes().values() {
        let layers: std::collections::BTreeSet<i32> =
            plane.chunks.keys().map(|(layer, _, _)| *layer).collect();
        for layer in layers {
            let edges: Vec<Edge> = world.profile().movement_edges(plane, layer).collect();
            assert_eq!(edges, movement.edges(plane, layer).collect::<Vec<_>>());
            let judged = plane
                .chunks
                .range((layer, i64::MIN, i64::MIN)..=(layer, i64::MAX, i64::MAX))
                .filter(|(_, chunk)| chunk.has_content())
                .count();
            assert!(edges.len() >= judged * 2 * 32 * 31);
        }
    }
}
