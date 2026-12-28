// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use super::{
    FieldValue, LoadOptions, ObjectLocation, Overlay, PlaneKind, Portal, Projection,
    StairwellDirection, StairwellStep, load, load_edited, load_with,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

mod create;
mod index;
mod needs;
mod next;
mod revision;
mod variants;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/basic")
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// A writable copy of the fixture.
fn workspace() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    copy_tree(&fixture(), directory.path());
    directory
}

fn edit(root: &Path, path: &str, from: &str, to: &str) {
    let file = root.join(path);
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains(from), "{path} does not contain {from:?}");
    fs::write(file, text.replacen(from, to, 1)).unwrap();
}

/// Loads `root` and returns `(code, path, line)` for every diagnostic.
fn problems(root: &Path) -> Vec<(&'static str, String, usize)> {
    load(root)
        .expect_err("the tree must be rejected")
        .into_iter()
        .map(|diagnostic| (diagnostic.code, diagnostic.path, diagnostic.line))
        .collect()
}

fn has(problems: &[(&'static str, String, usize)], code: &str, path: &str) -> bool {
    problems
        .iter()
        .any(|(found, found_path, _)| *found == code && found_path == path)
}

const CHUNK: &str = "planes/overworld/layers/0/0_0.jsonc";

#[test]
fn the_fixture_loads_with_every_feature() {
    let world = load(&fixture()).unwrap_or_else(|diagnostics| {
        panic!(
            "{}",
            diagnostics
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        )
    });
    assert_eq!(world.profile.id, "example");
    assert_eq!(
        world.profile.projection,
        Projection::Isometric {
            tile_width: 48,
            tile_height: 24
        }
    );
    assert_eq!(world.profile.ground_layers, ["floor", "mask"]);
    assert_eq!(world.profile.layer_height, Some(50));
    assert_eq!(world.planes.len(), 2);
    assert_eq!(world.definitions.len(), 12);
    let recipe = &world.definitions[&("recipe".to_owned(), "chest".to_owned())];
    assert_eq!(
        recipe.fields,
        [
            ("output".to_owned(), FieldValue::String("chest".to_owned())),
            (
                "ingredients".to_owned(),
                FieldValue::Json(
                    "[{\"item\":\"wall\",\"count\":2},{\"item\":\"coin\",\"count\":5}]".to_owned()
                )
            )
        ]
    );

    let overworld = &world.planes["overworld"];
    assert_eq!(overworld.kind, PlaneKind::Shared);
    assert_eq!(overworld.zones.len(), 3);
    assert_eq!(overworld.zones["village"].parent.as_deref(), Some("island"));
    assert_eq!(overworld.anchors["cave.entrance"].layer, -1);
    assert_eq!(
        overworld.chunks.keys().copied().collect::<Vec<_>>(),
        [(-1, 0, 0), (0, -1, 0), (0, 0, 0), (1, 0, 0)]
    );
    assert_eq!(world.planes["vault"].kind, PlaneKind::Instanced);

    let chunk = &overworld.chunks[&(0, 0, 0)];
    assert_eq!(chunk.ground[0].value(0), Some("sand"));
    assert_eq!(chunk.ground[0].value(1), Some("grass"));
    assert_eq!(chunk.ground[1].value(5 * 32 + 10), Some("edge_n"));
    assert_eq!(chunk.ground[1].value(0), None);
    assert_eq!(chunk.heights[12 * 32 + 12], 32);
    assert_eq!(chunk.zones.value(9 * 32 + 9), Some("village"));
    assert_eq!(chunk.objects.len(), 6);
    assert_eq!(
        chunk.objects[1].fields[1],
        (
            "tags".to_owned(),
            FieldValue::Json("[\"ruin\",\"north\"]".to_owned())
        )
    );
    let chest = &chunk.objects[4];
    assert_eq!(chest.at, Some([2, 2]));
    assert_eq!(chest.inventory.len(), 2);
    assert_eq!(
        chest.inventory[1].inventory[0].fields,
        [("count".to_owned(), FieldValue::Integer(1))]
    );
    assert_eq!(
        chunk.objects[3].portal,
        Some(Portal::Anchor {
            plane: None,
            anchor: "cave.entrance".to_owned()
        })
    );
    assert_eq!(
        chunk.objects[5].custom.as_deref(),
        Some("{\"example.org/notes\":{\"reviewed\":true}}")
    );
    let cave = &overworld.chunks[&(-1, 0, 0)];
    assert!(cave.ground[0].cells.iter().all(|cell| *cell == 1));
    assert_eq!(cave.ground[0].palette, ["cave_floor"]);
}

#[test]
fn the_fixture_has_straight_sloped_and_one_way_stairwells() {
    let world = load(&fixture()).expect("the fixture is valid");
    let overworld = &world.planes["overworld"];
    let step = |layer, at: [i64; 2], proto: &str| StairwellStep {
        layer,
        at,
        proto: proto.to_owned(),
    };
    assert_eq!(
        overworld.stairwells.keys().collect::<Vec<_>>(),
        ["cave.chute", "cliff.path", "tower.stairs"]
    );
    let tower = &overworld.stairwells["tower.stairs"];
    assert_eq!(
        tower.steps,
        [
            step(-1, [20, 20], "stairs_up"),
            step(0, [20, 20], "stairs_up"),
            step(1, [20, 20], "stairs_down")
        ]
    );
    assert_eq!(tower.direction, StairwellDirection::Both);
    assert!(tower.hidden_on_other_layers);
    assert_eq!(tower.lower_end(), tower.steps.first());
    assert_eq!(tower.upper_end(), tower.steps.last());
    let cliff = &overworld.stairwells["cliff.path"];
    assert_eq!(cliff.steps[2], step(-1, [26, 9], "stairs_up"));
    assert!(!cliff.hidden_on_other_layers);
    assert_eq!(cliff.upper_end(), cliff.steps.first());
    let chute = &overworld.stairwells["cave.chute"];
    assert_eq!(chute.direction, StairwellDirection::Down);
    assert_eq!(
        chute.custom.as_deref(),
        Some("{\"example.org/notes\":{\"reviewed\":true}}")
    );
    assert!(world.planes["vault"].stairwells.is_empty());
}

#[test]
fn the_source_digest_is_stable_and_covers_every_byte() {
    let first = load(&fixture()).unwrap().source_digest;
    assert_eq!(load(&fixture()).unwrap().source_digest, first);
    let copy = workspace();
    edit(copy.path(), CHUNK, "\"tree\"}", "\"tree\" }");
    assert_ne!(load(copy.path()).unwrap().source_digest, first);
}

#[test]
fn shape_errors_carry_codes_paths_and_lines() {
    let copy = workspace();
    edit(copy.path(), CHUNK, "\"objects\": [", "\"objcts\": [");
    edit(
        copy.path(),
        "planes/overworld/layers/0/-1_0.jsonc",
        "\"objects\": []",
        "\"objects\": [{\"at\": [1, 1], \"proto\": \"tree\", \"fields\": {\"count\": \"3\"}}]",
    );
    let found = problems(copy.path());
    let unknown = found
        .iter()
        .find(|(code, path, _)| *code == "shape.unknown_key" && path == CHUNK)
        .expect("unknown key reported");
    assert!(unknown.2 > 100, "line of the objects key: {}", unknown.2);
    assert!(has(
        &found,
        "shape.type",
        "planes/overworld/layers/0/-1_0.jsonc"
    ));
}

#[test]
fn unresolved_references_are_reported() {
    let copy = workspace();
    edit(
        copy.path(),
        CHUNK,
        "\"proto\": \"tree\"}",
        "\"proto\": \"bush\"}",
    );
    edit(copy.path(), CHUNK, "\"cave.entrance\"", "\"cave.exit\"");
    edit(
        copy.path(),
        CHUNK,
        "\"plane\": \"vault\"",
        "\"plane\": \"attic\"",
    );
    edit(
        copy.path(),
        "defs/loot/chest_common.jsonc",
        "\"item\": \"coin\"",
        "\"item\": \"gem\"",
    );
    let found = problems(copy.path());
    let unresolved = found
        .iter()
        .filter(|(code, path, _)| *code == "ref.unresolved" && path == CHUNK)
        .count();
    assert_eq!(unresolved, 3, "{found:?}");
    assert!(has(
        &found,
        "ref.unresolved",
        "defs/loot/chest_common.jsonc"
    ));
}

#[test]
fn paths_must_agree_with_content() {
    let copy = workspace();
    edit(copy.path(), CHUNK, "\"chunk\": [0, 0]", "\"chunk\": [1, 0]");
    edit(
        copy.path(),
        "defs/proto/tree.jsonc",
        "\"id\": \"tree\"",
        "\"id\": \"oak\"",
    );
    let found = problems(copy.path());
    assert!(has(&found, "source.name_mismatch", CHUNK));
    assert!(has(&found, "source.name_mismatch", "defs/proto/tree.jsonc"));
}

#[test]
fn unexpected_and_non_canonical_files_are_rejected() {
    let copy = workspace();
    let root = copy.path();
    fs::write(root.join("planes/overworld/notes.txt"), "x").unwrap();
    fs::copy(
        root.join(CHUNK),
        root.join("planes/overworld/layers/0/00_1.jsonc"),
    )
    .unwrap();
    // A directory the layout has no place for is an error when it holds a
    // file, at any depth.
    fs::create_dir_all(root.join("planes/attic/layers/2")).unwrap();
    fs::write(root.join("planes/attic/layers/2/0_0.jsonc"), "{}\n").unwrap();
    fs::create_dir(root.join("defs/sound")).unwrap();
    fs::write(root.join("defs/sound/bell.jsonc"), "{}\n").unwrap();
    let found = problems(root);
    for path in [
        "planes/overworld/notes.txt",
        "planes/overworld/layers/0/00_1.jsonc",
        "planes/attic",
        "defs/sound",
    ] {
        assert!(
            has(&found, "source.unexpected_file", path),
            "{path}: {found:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn symbolic_links_are_not_followed() {
    let copy = workspace();
    let root = copy.path();
    std::os::unix::fs::symlink(
        root.join(CHUNK),
        root.join("planes/overworld/layers/0/1_0.jsonc"),
    )
    .unwrap();
    assert!(has(
        &problems(root),
        "source.symlink",
        "planes/overworld/layers/0/1_0.jsonc"
    ));
}

#[test]
fn grids_zones_and_fields_are_checked() {
    let copy = workspace();
    let root = copy.path();
    edit(
        root,
        CHUNK,
        "\"ggggggsggggggsggggggsggggggsgggg\"",
        "\"gggggsggggggsggggggsggggggsgggg\"",
    );
    edit(
        root,
        "planes/overworld/zones.jsonc",
        "{\"id\": \"wilderness\", \"name\": \"Wilderness\"}",
        "{\"id\": \"wilderness\", \"parent\": \"village\", \"name\": \"Wilderness\"}",
    );
    edit(
        root,
        "defs/proto/sand.jsonc",
        "\"face\": \"sand.png\", ",
        "",
    );
    let found = problems(root);
    assert!(has(&found, "grid.invalid", CHUNK), "{found:?}");
    assert!(has(&found, "ref.cycle", "planes/overworld/zones.jsonc"));
    assert!(has(&found, "shape.missing_key", "defs/proto/sand.jsonc"));
}

#[test]
fn syntax_errors_use_the_jsonc_codes() {
    let copy = workspace();
    edit(copy.path(), "world.jsonc", "\"vault\"]", "\"vault\",]");
    let found = problems(copy.path());
    assert_eq!(
        found,
        [("jsonc.trailing_comma", "world.jsonc".to_owned(), 5)]
    );
}

#[test]
fn missing_planes_and_bad_custom_keys_are_reported() {
    let copy = workspace();
    let root = copy.path();
    edit(root, "world.jsonc", "\"vault\"]", "\"vault\", \"attic\"]");
    edit(root, CHUNK, "\"example.org/notes\"", "\"notes\"");
    let found = problems(root);
    assert!(has(
        &found,
        "source.missing_file",
        "planes/attic/plane.jsonc"
    ));
    assert!(has(&found, "shape.identifier", CHUNK));
}

#[test]
fn loads_stop_at_their_budget() {
    let options = LoadOptions {
        maximum_files: 4,
        ..LoadOptions::default()
    };
    let found = load_with(&fixture(), &options).expect_err("budget exceeded");
    assert!(
        found
            .iter()
            .any(|diagnostic| diagnostic.code == "source.budget")
    );
}

#[test]
fn extreme_chunk_names_are_rejected_without_overflow() {
    let copy = workspace();
    let root = copy.path();
    for name in [
        "-9223372036854775808_0.jsonc",
        "0_-9223372036854775808.jsonc",
    ] {
        fs::copy(
            root.join(CHUNK),
            root.join("planes/overworld/layers/0").join(name),
        )
        .unwrap();
    }
    let found = problems(root);
    for name in [
        "-9223372036854775808_0.jsonc",
        "0_-9223372036854775808.jsonc",
    ] {
        let path = format!("planes/overworld/layers/0/{name}");
        assert!(
            has(&found, "source.unexpected_file", &path),
            "{path}: {found:?}"
        );
    }
}

#[test]
fn directory_listings_count_against_the_budget() {
    let copy = workspace();
    let root = copy.path();
    for index in 0..50 {
        fs::write(root.join(format!("planes/overworld/junk{index}")), "x").unwrap();
    }
    let options = LoadOptions {
        maximum_entries: 20,
        ..LoadOptions::default()
    };
    let found = load_with(root, &options).expect_err("entry budget exceeded");
    assert!(
        found
            .iter()
            .any(|diagnostic| diagnostic.code == "source.budget")
    );
    // Enumeration stopped early: not every junk file was reported.
    let reported = found
        .iter()
        .filter(|diagnostic| diagnostic.code == "source.unexpected_file")
        .count();
    assert!(reported < 50, "{reported} unexpected files reported");
}

#[test]
fn positions_match_a_direct_count() {
    // Several checkpoints long, with multi-byte characters and lines that
    // cross checkpoints.
    let text: String = (0..900)
        .map(|index| match index % 97 {
            96 => '\n',
            value if value % 3 == 0 => 'a',
            value if value % 3 == 1 => 'é',
            _ => '🦀',
        })
        .collect();
    let positions = super::diagnostic::Positions::new(&text);
    for offset in 0..=text.len() + 2 {
        let mut boundary = offset.min(text.len());
        while !text.is_char_boundary(boundary) {
            boundary -= 1;
        }
        let before = &text[..boundary];
        let start = before.rfind('\n').map_or(0, |index| index + 1);
        let expected = (
            before.matches('\n').count() + 1,
            text[start..boundary].chars().count() + 1,
        );
        assert_eq!(positions.locate(offset), expected, "offset {offset}");
    }
    let exact = "a".repeat(512);
    assert_eq!(
        super::diagnostic::Positions::new(&exact).locate(512),
        (1, 513)
    );
    assert_eq!(super::diagnostic::Positions::new("").locate(0), (1, 1));
}

#[test]
fn many_objects_keep_exact_positions() {
    let copy = workspace();
    let root = copy.path();
    let count = 20_000;
    let mut objects = vec!["{\"at\": [1, 1], \"proto\": \"coin\"}"; count];
    objects.push("{\"at\": [1, 1], \"proto\": \"missing\"}");
    fs::write(
        root.join("planes/vault/layers/0/0_0.jsonc"),
        format!(
            "{{\"format\": \"tilewright.chunk/1\", \"plane\": \"vault\", \"layer\": 0, \"chunk\": [0, 0], \"objects\": [\n{}\n]}}\n",
            objects.join(",\n")
        ),
    )
    .unwrap();
    let found = load(root).expect_err("the missing proto is reported");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        (found[0].code, found[0].line, found[0].column),
        ("ref.unresolved", count + 2, 25)
    );
}

#[test]
fn profile_lists_are_capped_before_their_entries_are_checked() {
    const LAYERS: &str =
        "\"render_layers\": [\"floor\", \"mask\", \"item\", \"wall\", \"living\", \"effect\"]";
    let copy = workspace();
    edit(
        copy.path(),
        "profile/profile.jsonc",
        LAYERS,
        &format!("\"render_layers\": [{}]", vec!["\"X\""; 65_535].join(", ")),
    );
    assert_eq!(
        problems(copy.path()),
        [("shape.range", "profile/profile.jsonc".to_owned(), 6)]
    );

    let copy = workspace();
    let mut layers: Vec<String> = (0..60_000)
        .map(|index| format!("\"layer.{index}\""))
        .collect();
    layers.extend(["\"floor\"", "\"mask\"", "\"layer.59999\""].map(str::to_owned));
    edit(
        copy.path(),
        "profile/profile.jsonc",
        LAYERS,
        &format!("\"render_layers\": [{}]", layers.join(", ")),
    );
    assert_eq!(
        problems(copy.path()),
        [("ref.duplicate", "profile/profile.jsonc".to_owned(), 6)]
    );

    let copy = workspace();
    edit(
        copy.path(),
        "profile/schema/proto.jsonc",
        "\"values\": [\"floor\",",
        "\"values\": [\"floor\", \"floor\",",
    );
    assert!(has(
        &problems(copy.path()),
        "ref.duplicate",
        "profile/schema/proto.jsonc"
    ));
}

#[test]
fn unknown_object_layers_are_reported() {
    let copy = workspace();
    edit(
        copy.path(),
        CHUNK,
        "\"layer\": \"wall\"",
        "\"layer\": \"roof\"",
    );
    let found = problems(copy.path());
    assert_eq!(found, [("ref.unresolved", CHUNK.to_owned(), 157)]);
}

#[test]
fn long_zone_chains_are_walked_once() {
    let copy = workspace();
    // A rooted chain listed leaf first, a two-zone loop, and a chain that
    // runs into the loop.
    let length = 5_000;
    let mut zones: Vec<String> = (1..length)
        .rev()
        .map(|index| format!("{{\"id\": \"z{index}\", \"parent\": \"z{}\"}}", index - 1))
        .collect();
    zones.push("{\"id\": \"z0\"}".to_owned());
    zones.push("{\"id\": \"loop.a\", \"parent\": \"loop.b\"}".to_owned());
    zones.push("{\"id\": \"loop.b\", \"parent\": \"loop.a\"}".to_owned());
    zones.extend((0..length).map(|index| {
        let parent = if index == 0 {
            "loop.a".to_owned()
        } else {
            format!("tail{}", index - 1)
        };
        format!("{{\"id\": \"tail{index}\", \"parent\": \"{parent}\"}}")
    }));
    fs::write(
        copy.path().join("planes/vault/zones.jsonc"),
        format!(
            "{{\"format\": \"tilewright.zones/1\", \"zones\": [\n{}\n]}}\n",
            zones.join(",\n")
        ),
    )
    .unwrap();
    let found = problems(copy.path());
    assert!(
        found
            .iter()
            .all(|(code, path, _)| *code == "ref.cycle" && path == "planes/vault/zones.jsonc"),
        "{found:?}"
    );
    assert_eq!(found.len(), length + 2);
}

#[cfg(target_os = "linux")]
#[test]
fn files_that_outgrow_their_metadata_count_against_the_budget() {
    // Files in /proc report a length of 0 yet read as text, like a file
    // that grows after its size was checked.
    let options = LoadOptions {
        maximum_total_bytes: 16,
        ..LoadOptions::default()
    };
    let mut tree = super::files::Tree::new(Path::new("/proc/self"), &options);
    assert!(tree.document("status").is_none());
    let found = tree.take_diagnostics().finish();
    assert!(
        found
            .iter()
            .any(|diagnostic| diagnostic.code == "source.budget"),
        "{found:?}"
    );
}

#[cfg(unix)]
#[test]
fn linked_top_level_directories_are_reported() {
    let copy = workspace();
    let root = copy.path();
    for name in ["defs", "planes"] {
        let real = root.join(format!("{name}-real"));
        fs::rename(root.join(name), &real).unwrap();
        std::os::unix::fs::symlink(&real, root.join(name)).unwrap();
    }
    let found = problems(root);
    assert!(has(&found, "source.symlink", "defs"), "{found:?}");
    assert!(has(&found, "source.symlink", "planes"), "{found:?}");
}

#[test]
fn boundary_chunks_load_and_the_next_ones_are_rejected() {
    // The last chunk on each side whose tiles stay within ±(2^53 - 1).
    const EDGE: i64 = 281_474_976_710_655;
    let copy = workspace();
    let root = copy.path();
    let layer = root.join("planes/vault/layers/0");
    // Copies of the vault's chunk, without its object's uid, which is
    // unique in the world.
    let text = fs::read_to_string(layer.join("0_0.jsonc"))
        .unwrap()
        .replace("\"uid\": \"vault.chest\", ", "");
    for (cx, cy) in [(EDGE, 0), (-EDGE, 0), (0, EDGE), (0, -EDGE)] {
        fs::write(
            layer.join(format!("{cx}_{cy}.jsonc")),
            text.replace("\"chunk\": [0, 0]", &format!("\"chunk\": [{cx}, {cy}]")),
        )
        .unwrap();
    }
    let world = load(root).expect("boundary chunks are valid");
    assert_eq!(world.planes["vault"].chunks.len(), 5);
    let names = [
        format!("{}_0.jsonc", EDGE + 1),
        format!("0_{}.jsonc", -EDGE - 1),
    ];
    for name in &names {
        fs::write(layer.join(name), &text).unwrap();
    }
    let found = problems(root);
    for name in &names {
        let path = format!("planes/vault/layers/0/{name}");
        assert!(
            has(&found, "source.unexpected_file", &path),
            "{path}: {found:?}"
        );
    }
}

#[test]
fn missing_required_fields_are_one_diagnostic_per_owner() {
    let copy = workspace();
    let required: Vec<String> = (1..=5)
        .map(|index| format!("\"r{index}\": {{\"type\": \"boolean\", \"required\": true}}"))
        .collect();
    edit(
        copy.path(),
        "profile/schema/object-fields.jsonc",
        "\"fields\": {",
        &format!("\"fields\": {{{}, ", required.join(", ")),
    );
    let found = load(copy.path()).expect_err("required fields are missing");
    let missing: Vec<_> = found
        .iter()
        .filter(|diagnostic| diagnostic.code == "shape.missing_key")
        .collect();
    assert!(!missing.is_empty());
    for diagnostic in &missing {
        assert_eq!(
            diagnostic.message,
            "required fields \"r1\", \"r2\", \"r3\" and 2 more are missing"
        );
    }
    let owners: std::collections::BTreeSet<_> = missing
        .iter()
        .map(|diagnostic| (&diagnostic.path, diagnostic.start))
        .collect();
    assert_eq!(owners.len(), missing.len());
}

#[test]
fn required_fields_cost_what_their_owner_has() {
    // A schema with 250 required fields, as many as fit beside the fixture's
    // six, and many objects with no fields at all.
    let copy = workspace();
    let required: Vec<String> = (0..250)
        .map(|index| format!("\"r{index}\": {{\"type\": \"boolean\", \"required\": true}}"))
        .collect();
    edit(
        copy.path(),
        "profile/schema/object-fields.jsonc",
        "\"fields\": {",
        &format!("\"fields\": {{{}, ", required.join(", ")),
    );
    let count = 20_000;
    let objects = vec!["{\"at\": [1, 1], \"proto\": \"coin\"}"; count];
    fs::write(
        copy.path().join("planes/vault/layers/0/0_0.jsonc"),
        format!(
            "{{\"format\": \"tilewright.chunk/1\", \"plane\": \"vault\", \"layer\": 0, \"chunk\": [0, 0], \"objects\": [\n{}\n]}}\n",
            objects.join(",\n")
        ),
    )
    .unwrap();
    let options = LoadOptions {
        maximum_diagnostics: 1_000_000,
        ..LoadOptions::default()
    };
    super::schema::REQUIRED_VISITS.set(0);
    let found = load_with(copy.path(), &options).expect_err("required fields are missing");
    let visits = super::schema::REQUIRED_VISITS.get();
    let missing: Vec<_> = found
        .iter()
        .filter(|diagnostic| diagnostic.code == "shape.missing_key")
        .collect();
    assert!(missing.len() > count, "{}", missing.len());
    for diagnostic in &missing {
        assert_eq!(
            diagnostic.message,
            "required fields \"r0\", \"r1\", \"r2\" and 247 more are missing"
        );
    }
    // Every owner has none of the required fields, so naming three of them
    // visits three, not all 250. Owners with every required field, the
    // definitions here, visit none.
    assert_eq!(visits, 3 * missing.len());
}

#[test]
fn roles_naming_one_schema_share_it() {
    let copy = workspace();
    edit(
        copy.path(),
        "profile/profile.jsonc",
        "\"loot\": {\"schema\": \"schema/loot.jsonc\"}",
        "\"loot\": {\"schema\": \"schema/loot.jsonc\"}, \"scenery\": {\"schema\": \"schema/proto.jsonc\"}",
    );
    let world = load(copy.path()).expect("valid");
    let types = &world.profile.definition_types;
    assert!(std::sync::Arc::ptr_eq(&types["proto"], &types["scenery"]));
}

#[test]
fn document_paths_have_at_most_32_components() {
    for (depth, valid) in [(31, true), (32, false)] {
        let copy = workspace();
        let root = copy.path();
        let nested = vec!["p"; depth].join("/");
        copy_tree(&root.join("profile"), &root.join(&nested));
        edit(
            root,
            "world.jsonc",
            "\"profile/profile.jsonc\"",
            &format!("\"{nested}/profile.jsonc\""),
        );
        if valid {
            load(root).expect("32 components are allowed");
        } else {
            assert_eq!(
                problems(root),
                [("source.path", "world.jsonc".to_owned(), 4)]
            );
        }
    }
}

#[test]
fn diagnostics_stop_at_their_cap() {
    let copy = workspace();
    let scalars = vec!["1"; 500].join(", ");
    fs::write(
        copy.path().join("planes/vault/layers/0/0_0.jsonc"),
        format!(
            "{{\"format\": \"tilewright.chunk/1\", \"plane\": \"vault\", \"layer\": 0, \"chunk\": [0, 0], \"objects\": [{scalars}]}}\n"
        ),
    )
    .unwrap();
    let options = LoadOptions {
        maximum_diagnostics: 10,
        ..LoadOptions::default()
    };
    let found = load_with(copy.path(), &options).expect_err("scalars are not objects");
    assert_eq!(found.len(), 11, "{found:?}");
    let budget: Vec<_> = found
        .iter()
        .filter(|diagnostic| diagnostic.code == "source.budget")
        .collect();
    assert_eq!(budget.len(), 1);
    assert_eq!(
        budget[0].message,
        "more than 10 problems; the rest are not reported"
    );
    assert_eq!(load(copy.path()).expect_err("still invalid").len(), 500);
}

#[test]
fn custom_data_is_only_allowed_where_it_is_kept() {
    let copy = workspace();
    let root = copy.path();
    edit(
        root,
        "world.jsonc",
        "\"format\": \"tilewright.world/1\",",
        "\"format\": \"tilewright.world/1\", \"custom\": {\"example.org\": 1},",
    );
    let found = problems(root);
    assert!(has(&found, "shape.unknown_key", "world.jsonc"), "{found:?}");

    let copy = workspace();
    let root = copy.path();
    edit(
        root,
        "planes/vault/layers/0/0_0.jsonc",
        "\"layer\": 0,",
        "\"layer\": 0, \"custom\": {\"example.org\": 1},",
    );
    edit(
        root,
        "planes/overworld/anchors.jsonc",
        "\"at\": [10, 12]}",
        "\"at\": [10, 12], \"custom\": {\"example.org\": 1}}",
    );
    let found = problems(root);
    assert!(
        has(
            &found,
            "shape.unknown_key",
            "planes/vault/layers/0/0_0.jsonc"
        ),
        "{found:?}"
    );
    assert!(
        has(
            &found,
            "shape.unknown_key",
            "planes/overworld/anchors.jsonc"
        ),
        "{found:?}"
    );
}

#[test]
fn heights_z_and_sub_layers_have_their_documented_ranges() {
    const VAULT: &str = "planes/vault/layers/0/0_0.jsonc";
    let set = |root: &Path, terrain: &str, object: &str| {
        edit(
            root,
            VAULT,
            "\"terrain\": {\"floor\": {\"palette\": {\"c\": \"cave_floor\"}, \"fill\": \"c\"}}",
            &format!(
                "\"terrain\": {{\"floor\": {{\"palette\": {{\"c\": \"cave_floor\"}}, \"fill\": \"c\"}}, \"height\": {terrain}}}"
            ),
        );
        edit(
            root,
            VAULT,
            "\"proto\": \"chest\",",
            &format!("\"proto\": \"chest\", {object},"),
        );
    };
    let copy = workspace();
    set(
        copy.path(),
        "{\"fill\": 2147483647}",
        "\"sub_layer\": -32768, \"z\": -2147483648",
    );
    load(copy.path()).expect("the extremes are valid");
    for (terrain, object) in [
        ("{\"fill\": 2147483648}", "\"z\": 0"),
        ("{\"fill\": 0}", "\"sub_layer\": 32768"),
        ("{\"fill\": 0}", "\"z\": 2147483648"),
    ] {
        let copy = workspace();
        set(copy.path(), terrain, object);
        let found = problems(copy.path());
        assert!(
            found.len() == 1 && has(&found, "shape.range", VAULT),
            "{terrain} {object}: {found:?}"
        );
    }
}

#[test]
fn source_containers_of_the_wrong_kind_are_reported() {
    let copy = workspace();
    let root = copy.path();
    fs::remove_dir_all(root.join("defs")).unwrap();
    fs::write(root.join("defs"), "not a directory").unwrap();
    assert!(has(&problems(root), "source.unexpected_file", "defs"));

    let copy = workspace();
    let root = copy.path();
    edit(
        root,
        "world.jsonc",
        "\"planes\": [\"overworld\", \"vault\"]",
        "\"planes\": []",
    );
    fs::remove_dir_all(root.join("planes")).unwrap();
    fs::write(root.join("planes"), "not a directory").unwrap();
    assert_eq!(
        problems(root),
        [("source.unexpected_file", "planes".to_owned(), 0)]
    );
}

#[test]
fn load_options_cannot_loosen_the_format_limits() {
    let copy = workspace();
    let deep = format!("{}1{}", "[".repeat(70), "]".repeat(70));
    edit(
        copy.path(),
        "defs/proto/coin.jsonc",
        "\"weight\": 0.01}",
        &format!("\"weight\": 0.01, \"footprint\": {deep}}}"),
    );
    let strict = problems(copy.path());
    let options = LoadOptions {
        limits: tilewright_jsonc::Limits {
            max_depth: 100_000,
            ..tilewright_jsonc::Limits::default()
        },
        ..LoadOptions::default()
    };
    let relaxed: Vec<_> = load_with(copy.path(), &options)
        .expect_err("still deeper than the format allows")
        .into_iter()
        .map(|diagnostic| (diagnostic.code, diagnostic.path, diagnostic.line))
        .collect();
    assert_eq!(relaxed, strict);
    assert!(
        has(&strict, "jsonc.depth_limit", "defs/proto/coin.jsonc"),
        "{strict:?}"
    );
}

#[test]
fn palette_keys_are_visible_ascii() {
    let copy = workspace();
    edit(
        copy.path(),
        "planes/vault/layers/0/0_0.jsonc",
        "{\"palette\": {\"c\": \"cave_floor\"}, \"fill\": \"c\"}",
        "{\"palette\": {\" \": \"cave_floor\"}, \"fill\": \" \"}",
    );
    assert!(has(
        &problems(copy.path()),
        "grid.invalid",
        "planes/vault/layers/0/0_0.jsonc"
    ));
}

#[test]
fn zones_are_listed_once_per_palette() {
    let copy = workspace();
    edit(
        copy.path(),
        CHUNK,
        "\"palette\": {\"i\": \"island\", \"v\": \"village\"}",
        "\"palette\": {\"i\": \"island\", \"v\": \"village\", \"w\": \"island\"}",
    );
    assert!(has(&problems(copy.path()), "ref.duplicate", CHUNK));
}

#[test]
fn portals_resolve_anchors_of_planes_read_later() {
    // The overworld's chunks are read before the vault's, so this anchor
    // resolves only because every plane's anchors are read before any chunk.
    let copy = workspace();
    let root = copy.path();
    fs::write(
        root.join("planes/vault/anchors.jsonc"),
        "{\"format\": \"tilewright.anchors/1\", \"anchors\": [{\"id\": \"vault.door\", \"layer\": 0, \"at\": [1, 1]}]}\n",
    )
    .unwrap();
    edit(
        root,
        CHUNK,
        "\"portal\": {\"plane\": \"vault\", \"layer\": 0, \"at\": [1, 1]}",
        "\"portal\": {\"plane\": \"vault\", \"anchor\": \"vault.door\"}",
    );
    let world = load(root).expect("the anchor resolves");
    assert!(world.planes()["vault"].anchors.contains_key("vault.door"));
    edit(root, CHUNK, "\"vault.door\"", "\"vault.window\"");
    assert_eq!(
        problems(root)
            .iter()
            .filter(|(code, path, _)| *code == "ref.unresolved" && path == CHUNK)
            .count(),
        1
    );
}

/// The `(code, path)` of every diagnostic, for trees expected to fail.
fn codes(root: &Path) -> Vec<(&'static str, String)> {
    problems(root)
        .into_iter()
        .map(|(code, path, _)| (code, path))
        .collect()
}

#[test]
fn layer_height_has_its_documented_range() {
    const PROFILE: &str = "profile/profile.jsonc";
    for (value, expected) in [
        ("1", None),
        ("65535", None),
        ("0", Some("shape.range")),
        ("65536", Some("shape.range")),
        ("-50", Some("shape.range")),
        ("\"50\"", Some("shape.type")),
        ("2.5", Some("shape.type")),
    ] {
        let copy = workspace();
        edit(
            copy.path(),
            PROFILE,
            "\"layer_height\": 50",
            &format!("\"layer_height\": {value}"),
        );
        match expected {
            None => {
                let world = load(copy.path()).expect("in range");
                assert_eq!(
                    world.profile().layer_height.map(i64::from),
                    value.parse().ok()
                );
            }
            Some(code) => assert_eq!(codes(copy.path()), [(code, PROFILE.to_owned())], "{value}"),
        }
    }
    let copy = workspace();
    edit(copy.path(), PROFILE, "\"layer_height\": 50,", "");
    assert_eq!(load(copy.path()).unwrap().profile().layer_height, None);

    // A problem in an earlier member does not hide one in the layer height.
    let copy = workspace();
    edit(
        copy.path(),
        PROFILE,
        "\"layer_height\": 50",
        "\"layer_height\": 0",
    );
    edit(
        copy.path(),
        PROFILE,
        "\"id\": \"example\"",
        "\"id\": \"Example\"",
    );
    let found: Vec<_> = codes(copy.path())
        .into_iter()
        .map(|(code, _)| code)
        .collect();
    assert_eq!(found, ["shape.identifier", "shape.range"]);
}

#[test]
fn tile_length_has_its_documented_range_and_place() {
    const PROFILE: &str = "profile/profile.jsonc";
    const ISOMETRIC: &str = "{\"kind\": \"isometric\", \"tile_width\": 48, \"tile_height\": 24}";
    let with = |projection: &str| {
        let copy = workspace();
        edit(copy.path(), PROFILE, ISOMETRIC, projection);
        copy
    };
    let top_down = |length: &str| {
        with(&format!(
            "{{\"kind\": \"top_down\", \"tile_size\": 32{length}}}"
        ))
    };
    for (length, expected) in [
        ("", None),
        (", \"tile_length\": 1", Some(1)),
        (", \"tile_length\": 30", Some(30)),
        (", \"tile_length\": 4294967295", Some(u32::MAX)),
    ] {
        let world = load(top_down(length).path()).expect("in range");
        let projection = world.profile().projection;
        assert_eq!(
            projection,
            Projection::TopDown {
                tile_size: 32,
                tile_length: expected
            }
        );
        assert_eq!(projection.tile_length(), expected.map(f64::from));
    }
    for (value, code) in [
        ("0", "shape.range"),
        ("4294967296", "shape.range"),
        ("-30", "shape.range"),
        ("29.39", "shape.type"),
        ("30.0", "shape.type"),
        ("\"30\"", "shape.type"),
        ("null", "shape.type"),
    ] {
        let copy = top_down(&format!(", \"tile_length\": {value}"));
        assert_eq!(codes(copy.path()), [(code, PROFILE.to_owned())], "{value}");
    }
    // An isometric projection already says it.
    let copy = with(
        "{\"kind\": \"isometric\", \"tile_width\": 48, \"tile_height\": 24, \"tile_length\": 29}",
    );
    assert_eq!(
        codes(copy.path()),
        [("shape.unknown_key", PROFILE.to_owned())]
    );
}

#[test]
fn an_isometric_projection_has_a_tile_length_when_it_is_wider_than_tall() {
    let length = |tile_width, tile_height| {
        Projection::Isometric {
            tile_width,
            tile_height,
        }
        .tile_length()
    };
    // Exactly the double nearest the square root of 864.
    assert_eq!(length(48, 24), Some(864_f64.sqrt()));
    // The form the format states first gives the same, but for rounding.
    for (width, height) in [(48, 24), (64, 32), (3, 1), (1000, 999), (u32::MAX, 1)] {
        let (w, h) = (f64::from(width), f64::from(height));
        let stated = w / 2_f64.sqrt() * (1.0 - (h / w).powi(2)).sqrt();
        let found = length(width, height).unwrap();
        assert!(
            (found - stated).abs() <= stated * 1e-9,
            "{width}x{height}: {found} is not {stated}"
        );
    }
    // The shortest there is, and the widest tiles without overflow.
    assert_eq!(length(2, 1), Some(1.5_f64.sqrt()));
    assert!(length(u32::MAX, u32::MAX - 1).is_some_and(|length| length > 0.0));
    // Nothing follows from tiles as tall as wide, or taller.
    for (width, height) in [(24, 24), (24, 48), (1, u32::MAX), (u32::MAX, u32::MAX)] {
        assert_eq!(length(width, height), None, "{width}x{height}");
    }
}

const STAIRWELLS: &str = "planes/vault/stairwells.jsonc";

/// A copy of the fixture whose vault has these stairwell entries.
fn with_stairwells(entries: &str) -> tempfile::TempDir {
    let copy = workspace();
    fs::write(
        copy.path().join(STAIRWELLS),
        format!("{{\"format\": \"tilewright.stairwells/1\", \"stairwells\": [\n{entries}\n]}}\n"),
    )
    .unwrap();
    copy
}

/// A stairwell entry with steps at `(layer, x, y)`.
fn stairwell(id: &str, steps: &[(i64, i64, i64)]) -> String {
    let steps: Vec<String> = steps
        .iter()
        .map(|(layer, x, y)| {
            format!("{{\"layer\": {layer}, \"at\": [{x}, {y}], \"proto\": \"stairs_up\"}}")
        })
        .collect();
    format!("{{\"id\": \"{id}\", \"steps\": [{}]}}", steps.join(", "))
}

#[test]
fn stairwell_steps_connect_adjacent_layers_in_one_direction() {
    const MAX: i64 = tilewright_jsonc::MAX_SAFE_INTEGER;
    const TOP: i64 = i32::MAX as i64;
    for steps in [
        vec![(0, 1, 1), (1, 1, 1), (2, 1, 1)],
        vec![(0, 1, 1), (-1, 2, 0), (-2, 3, -1)],
        vec![(TOP - 1, MAX, -MAX), (TOP, MAX - 1, -MAX + 1)],
    ] {
        let copy = with_stairwells(&stairwell("s", &steps));
        let world = load(copy.path()).unwrap_or_else(|found| panic!("{steps:?}: {found:?}"));
        assert_eq!(
            world.planes()["vault"].stairwells["s"].steps.len(),
            steps.len()
        );
    }
    for (case, steps) in [
        ("a skipped layer", vec![(0, 1, 1), (2, 1, 1)]),
        ("the same layer", vec![(0, 1, 1), (0, 2, 1)]),
        ("a reversal", vec![(0, 1, 1), (1, 1, 1), (0, 2, 2)]),
        ("two tiles on x", vec![(0, 1, 1), (1, 3, 1)]),
        ("two tiles on y", vec![(0, 1, 1), (-1, 1, -1)]),
    ] {
        let copy = with_stairwells(&stairwell("s", &steps));
        assert_eq!(
            codes(copy.path()),
            [("stairwell.step", STAIRWELLS.to_owned())],
            "{case}"
        );
    }
}

#[test]
fn stairwell_tiles_hold_one_step() {
    let copy = with_stairwells(&format!(
        "{},\n{}",
        stairwell("a", &[(0, 1, 1), (1, 1, 1)]),
        stairwell("b", &[(2, 2, 2), (1, 1, 1), (0, 0, 0)])
    ));
    let found = problems(copy.path());
    assert_eq!(
        found,
        [("stairwell.overlap", STAIRWELLS.to_owned(), 3)],
        "{found:?}"
    );
    assert_eq!(
        load(copy.path()).unwrap_err()[0].message,
        "layer 1 tile [1, 1] already holds a step of stairwell \"a\""
    );

    // A rejected entry still counts for duplicates and overlaps, so one
    // problem never hides another: "a" overlaps nothing but has a bad
    // direction, the second "a" is a duplicate whose steps overlap the
    // first, and "c", with no steps, is a duplicate of nothing.
    let copy = with_stairwells(&format!(
        "{},\n{},\n{},\n{}",
        stairwell("a", &[(0, 1, 1), (1, 1, 1)]).replace("]}", "], \"direction\": \"sideways\"}"),
        stairwell("a", &[(1, 1, 1), (2, 1, 1)]),
        "{\"id\": \"c\"}",
        "{\"id\": \"c\", \"steps\": {}}"
    ));
    let found: Vec<_> = problems(copy.path())
        .into_iter()
        .map(|(code, _, line)| (code, line))
        .collect();
    assert_eq!(
        found,
        [
            ("shape.range", 2),
            ("ref.duplicate", 3),
            ("stairwell.overlap", 3),
            ("shape.missing_key", 4),
            ("ref.duplicate", 5),
            ("shape.type", 5),
        ]
    );
}

#[test]
fn every_stairwell_problem_is_reported() {
    let found = |entries: &str| -> Vec<(&'static str, usize, String)> {
        let copy = with_stairwells(entries);
        load(copy.path())
            .expect_err("invalid")
            .into_iter()
            .map(|diagnostic| (diagnostic.code, diagnostic.line, diagnostic.message))
            .collect()
    };
    // An invalid ID is never copied into another entry's message.
    let invalid = format!("I{}", "D".repeat(1000));
    let messages = found(&format!(
        "{},\n{}",
        stairwell(&invalid, &[(0, 1, 1), (1, 1, 1)]),
        stairwell("b", &[(1, 1, 1), (2, 1, 1)])
    ));
    assert_eq!(messages[1].0, "stairwell.overlap", "{messages:?}");
    assert_eq!(
        messages[1].2,
        "layer 1 tile [1, 1] already holds a step of an earlier stairwell"
    );
    // A disconnected step does not hide an overlap in the same entry.
    let codes: Vec<_> = found(&format!(
        "{},\n{}",
        stairwell("a", &[(0, 1, 1), (1, 1, 1)]),
        stairwell("b", &[(2, 5, 5), (0, 1, 1)])
    ))
    .into_iter()
    .map(|(code, line, _)| (code, line))
    .collect();
    assert_eq!(codes, [("stairwell.overlap", 3), ("stairwell.step", 3)]);
    // A step with a bad prototype still has its tile checked for overlaps.
    let codes: Vec<_> = found(&format!(
        "{},\n{}",
        stairwell("a", &[(0, 1, 1), (1, 1, 1)]),
        "{\"id\": \"b\", \"steps\": [{\"layer\": 1, \"at\": [1, 1], \"proto\": \"Bad\"}, {\"layer\": 2, \"at\": [1, 1], \"proto\": \"stairs_up\"}]}"
    ))
    .into_iter()
    .map(|(code, line, _)| (code, line))
    .collect();
    assert_eq!(codes, [("stairwell.overlap", 3), ("shape.identifier", 3)]);
    // Both coordinates are checked.
    let codes: Vec<_> = found(
        "{\"id\": \"s\", \"steps\": [{\"layer\": 0, \"at\": [\"x\", \"y\"], \"proto\": \"stairs_up\"}, {\"layer\": 1, \"at\": [1, 1], \"proto\": \"stairs_up\"}]}",
    )
    .into_iter()
    .map(|(code, _, _)| code)
    .collect();
    assert_eq!(codes, ["shape.type", "shape.type"]);
    // Each member of a step is checked.
    let messages: Vec<_> = found(
        "{\"id\": \"s\", \"steps\": [{}, {\"layer\": 1, \"at\": [1, 1], \"proto\": \"stairs_up\"}]}",
    )
    .into_iter()
    .map(|(code, _, message)| (code, message))
    .collect();
    assert_eq!(
        messages,
        [
            ("shape.missing_key", "missing key \"at\"".to_owned()),
            ("shape.missing_key", "missing key \"layer\"".to_owned()),
            ("shape.missing_key", "missing key \"proto\"".to_owned()),
        ]
    );
}

#[test]
fn stairwell_entries_have_their_documented_shape() {
    const STEPS: &str = "[{\"layer\": 0, \"at\": [1, 1], \"proto\": \"stairs_up\"}, {\"layer\": 1, \"at\": [1, 1], \"proto\": \"stairs_down\"}]";
    let step = |extra: &str| {
        format!(
            "{{\"id\": \"s\", \"steps\": [{{\"layer\": 0, \"at\": [1, 1], \"proto\": \"stairs_up\"}}, {{\"layer\": 1, {extra}}}]}}"
        )
    };
    for (entry, code) in [
        (
            "{\"id\": \"s\", \"steps\": [{\"layer\": 0, \"at\": [1, 1], \"proto\": \"stairs_up\"}]}"
                .to_owned(),
            "shape.range",
        ),
        ("{\"id\": \"s\"}".to_owned(), "shape.missing_key"),
        ("{\"id\": \"s\", \"steps\": {}}".to_owned(), "shape.type"),
        (format!("{{\"id\": \"S\", \"steps\": {STEPS}}}"), "shape.identifier"),
        (
            format!("{{\"id\": \"s\", \"steps\": {STEPS}, \"color\": 1}}"),
            "shape.unknown_key",
        ),
        (
            format!("{{\"id\": \"s\", \"steps\": {STEPS}, \"direction\": \"sideways\"}}"),
            "shape.range",
        ),
        (
            format!("{{\"id\": \"s\", \"steps\": {STEPS}, \"direction\": 1}}"),
            "shape.type",
        ),
        (
            format!("{{\"id\": \"s\", \"steps\": {STEPS}, \"hidden_on_other_layers\": \"no\"}}"),
            "shape.type",
        ),
        (
            format!("{{\"id\": \"s\", \"steps\": {STEPS}, \"custom\": {{\"notes\": 1}}}}"),
            "shape.identifier",
        ),
        (
            format!("{{\"id\": \"s\", \"steps\": {STEPS}}},\n{{\"id\": \"s\", \"steps\": [{{\"layer\": 5, \"at\": [1, 1], \"proto\": \"stairs_up\"}}, {{\"layer\": 6, \"at\": [1, 1], \"proto\": \"stairs_up\"}}]}}"),
            "ref.duplicate",
        ),
        (step("\"at\": [1, 1], \"proto\": \"ladder\""), "ref.unresolved"),
        (step("\"at\": [1, 1], \"proto\": \"Ladder\""), "shape.identifier"),
        (step("\"at\": [1, 1]"), "shape.missing_key"),
        (
            step("\"at\": [1, 1], \"proto\": \"stairs_up\", \"z\": 4"),
            "shape.unknown_key",
        ),
        // Positions past the integer range do not even parse.
        (
            step("\"at\": [9007199254740992, 1], \"proto\": \"stairs_up\""),
            "jsonc.integer_out_of_range",
        ),
        (step("\"at\": [1], \"proto\": \"stairs_up\""), "shape.type"),
        (
            "{\"id\": \"s\", \"steps\": [{\"layer\": 2147483648, \"at\": [1, 1], \"proto\": \"stairs_up\"}, {\"layer\": 2147483647, \"at\": [1, 1], \"proto\": \"stairs_up\"}]}"
                .to_owned(),
            "shape.range",
        ),
    ] {
        let copy = with_stairwells(&entry);
        assert_eq!(
            codes(copy.path()),
            [(code, STAIRWELLS.to_owned())],
            "{entry}"
        );
    }

    // A lone step is still checked.
    let copy = with_stairwells(
        "{\"id\": \"s\", \"steps\": [{\"layer\": 0, \"at\": [1, 1], \"proto\": \"ladder\"}]}",
    );
    assert_eq!(
        codes(copy.path()),
        [
            ("shape.range", STAIRWELLS.to_owned()),
            ("ref.unresolved", STAIRWELLS.to_owned())
        ]
    );

    let copy = with_stairwells("");
    edit(
        copy.path(),
        STAIRWELLS,
        "tilewright.stairwells/1",
        "tilewright.stairs/1",
    );
    assert_eq!(
        codes(copy.path()),
        [("shape.format", STAIRWELLS.to_owned())]
    );

    let copy = workspace();
    fs::create_dir(copy.path().join(STAIRWELLS)).unwrap();
    assert!(has(
        &problems(copy.path()),
        "source.unexpected_file",
        STAIRWELLS
    ));
}

const LOOT: &str = "defs/loot/chest_common.jsonc";

/// A copy of the fixture whose loot table has these fields.
fn with_loot(fields: &str) -> tempfile::TempDir {
    let copy = workspace();
    fs::write(
        copy.path().join(LOOT),
        format!("{{\"format\": \"tilewright.def/1\", \"type\": \"loot\", \"id\": \"chest_common\", \"fields\": {fields}}}\n"),
    )
    .unwrap();
    copy
}

#[test]
fn list_and_object_values_are_checked_at_every_level() {
    let many = vec!["{\"item\": \"coin\", \"weight\": 1}"; 65].join(", ");
    for (fields, code) in [
        ("{\"entries\": []}".to_owned(), "shape.range"),
        (format!("{{\"entries\": [{many}]}}"), "shape.range"),
        ("{\"entries\": {}}".to_owned(), "shape.type"),
        ("{\"entries\": [3]}".to_owned(), "shape.type"),
        (
            "{\"entries\": [{\"item\": \"coin\", \"weight\": 1, \"rarity\": 2}]}".to_owned(),
            "shape.unknown_key",
        ),
        (
            "{\"entries\": [{\"item\": \"coin\"}]}".to_owned(),
            "shape.missing_key",
        ),
        (
            "{\"entries\": [{\"item\": \"coin\", \"weight\": 0}]}".to_owned(),
            "shape.range",
        ),
        (
            "{\"entries\": [{\"item\": \"Coin\", \"weight\": 1}]}".to_owned(),
            "shape.identifier",
        ),
        (
            "{\"entries\": [{\"item\": \"gem\", \"weight\": 1}]}".to_owned(),
            "ref.unresolved",
        ),
        (
            "{\"entries\": [{\"item\": \"coin\", \"weight\": 1, \"count\": {\"min\": 1}}]}"
                .to_owned(),
            "shape.missing_key",
        ),
        (
            "{\"entries\": [{\"item\": \"coin\", \"weight\": 1, \"count\": [1, 2]}]}".to_owned(),
            "shape.type",
        ),
        ("{\"chance\": 0.5}".to_owned(), "shape.missing_key"),
    ] {
        let copy = with_loot(&fields);
        assert_eq!(codes(copy.path()), [(code, LOOT.to_owned())], "{fields}");
    }

    // Every problem in a list is reported, not just the first.
    let copy = with_loot(
        "{\"entries\": [{\"item\": \"gem\", \"weight\": 1}, {\"item\": \"coin\", \"weight\": 0}, 3, {}]}",
    );
    let found = load(copy.path()).expect_err("four bad entries");
    let found: Vec<(&str, &str)> = found
        .iter()
        .map(|diagnostic| (diagnostic.code, diagnostic.message.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("ref.unresolved", "no proto definition \"gem\""),
            ("shape.range", "0 is outside 1..=65535"),
            ("shape.type", "expected an object, found integer"),
            (
                "shape.missing_key",
                "required fields \"item\", \"weight\" are missing"
            ),
        ]
    );

    // Items are checked even when there are too many of them.
    let copy = with_loot(&format!(
        "{{\"entries\": [{many}, {{\"item\": \"gem\", \"weight\": 1}}, {{\"item\": \"opal\", \"weight\": 1}}]}}"
    ));
    let found: Vec<_> = load(copy.path())
        .expect_err("too many entries, two unresolved")
        .into_iter()
        .map(|diagnostic| (diagnostic.code, diagnostic.message))
        .collect();
    assert_eq!(
        found,
        [
            ("shape.range", "67 items, outside 1..=64".to_owned()),
            ("ref.unresolved", "no proto definition \"gem\"".to_owned()),
            ("ref.unresolved", "no proto definition \"opal\"".to_owned()),
        ]
    );

    // Object fields of chunk objects are checked the same way.
    for (tags, code) in [
        (["\"a\""; 9].join(", "), "shape.range"),
        (format!("\"{}\"", "a".repeat(33)), "shape.range"),
        ("1".to_owned(), "shape.type"),
    ] {
        let copy = workspace();
        edit(
            copy.path(),
            CHUNK,
            "\"tags\": [\"ruin\", \"north\"]",
            &format!("\"tags\": [{tags}]"),
        );
        assert_eq!(codes(copy.path()), [(code, CHUNK.to_owned())], "{tags}");
    }
}

#[test]
fn nested_objects_name_their_missing_required_fields() {
    let copy = workspace();
    let required: Vec<String> = ["a", "b", "c", "d", "e"]
        .iter()
        .map(|name| format!("\"{name}\": {{\"type\": \"boolean\", \"required\": true}}"))
        .collect();
    edit(
        copy.path(),
        "profile/schema/object-fields.jsonc",
        "\"fields\": {",
        &format!(
            "\"fields\": {{\"flags\": {{\"type\": \"object\", \"fields\": {{{}}}}}, ",
            required.join(", ")
        ),
    );
    edit(
        copy.path(),
        CHUNK,
        "\"fields\": {\"name\": \"Old wall\"",
        "\"fields\": {\"flags\": {\"c\": true}, \"name\": \"Old wall\"",
    );
    let found = load(copy.path()).expect_err("four flags are missing");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        found[0].message,
        "required fields \"a\", \"b\", \"d\" and 1 more are missing"
    );
}

/// A field spec of `levels` nested list and object types around a boolean,
/// and a value of it.
fn nested(levels: usize) -> (String, String) {
    let mut spec = "{\"type\": \"boolean\"}".to_owned();
    let mut value = "true".to_owned();
    for level in 0..levels {
        if level % 2 == 0 {
            spec = format!("{{\"type\": \"list\", \"items\": {spec}}}");
            value = format!("[{value}]");
        } else {
            spec = format!("{{\"type\": \"object\", \"fields\": {{\"inner\": {spec}}}}}");
            value = format!("{{\"inner\": {value}}}");
        }
    }
    (spec, value)
}

#[test]
fn list_and_object_types_nest_at_most_8_deep() {
    const FIELDS: &str = "profile/schema/object-fields.jsonc";
    assert_eq!(super::MAXIMUM_FIELD_DEPTH, 8);
    for levels in [7, 8] {
        let copy = workspace();
        let (spec, value) = nested(levels);
        edit(
            copy.path(),
            FIELDS,
            "\"fields\": {",
            &format!("\"fields\": {{\"deep\": {spec}, "),
        );
        edit(
            copy.path(),
            CHUNK,
            "\"fields\": {\"name\": \"Old wall\"",
            &format!("\"fields\": {{\"deep\": {value}, \"name\": \"Old wall\""),
        );
        let world = load(copy.path()).unwrap_or_else(|found| panic!("{levels}: {found:?}"));
        let wall = &world.planes()["overworld"].chunks[&(0, 0, 0)].objects[1];
        assert_eq!(
            wall.fields[0],
            ("deep".to_owned(), FieldValue::Json(value.replace(' ', "")))
        );
    }
    // Each list or object past level 8 is reported.
    for levels in [9, 12] {
        let copy = workspace();
        edit(
            copy.path(),
            FIELDS,
            "\"fields\": {",
            &format!("\"fields\": {{\"deep\": {}, ", nested(levels).0),
        );
        assert_eq!(
            codes(copy.path()),
            vec![("shape.range", FIELDS.to_owned()); levels - 8],
            "{levels}"
        );
    }
    // The rest of a spec that is too deep is still checked.
    let copy = workspace();
    let (spec, _) = nested(8);
    edit(
        copy.path(),
        FIELDS,
        "\"fields\": {",
        &format!(
            "\"fields\": {{\"deep\": {}, ",
            spec.replace(
                "{\"type\": \"boolean\"}",
                "{\"type\": \"list\", \"min_items\": \"bad\", \"items\": 3}"
            )
        ),
    );
    let found: Vec<_> = problems(copy.path())
        .into_iter()
        .map(|(code, _, _)| code)
        .collect();
    assert_eq!(found, ["shape.range", "shape.type", "shape.type"]);
}

#[test]
fn list_and_object_specs_are_checked() {
    const FIELDS: &str = "profile/schema/object-fields.jsonc";
    assert_eq!(
        super::MAXIMUM_LIST_ITEMS,
        tilewright_jsonc::Limits::default().max_array_items
    );
    for (spec, code) in [
        ("{\"type\": \"list\"}", "shape.missing_key"),
        ("{\"type\": \"list\", \"items\": 3}", "shape.type"),
        (
            "{\"type\": \"list\", \"items\": {\"type\": \"boolean\", \"required\": true}}",
            "shape.unknown_key",
        ),
        (
            "{\"type\": \"list\", \"items\": {\"type\": \"boolean\"}, \"values\": []}",
            "shape.unknown_key",
        ),
        (
            "{\"type\": \"list\", \"items\": {\"type\": \"boolean\"}, \"min_items\": 3, \"max_items\": 2}",
            "shape.range",
        ),
        (
            "{\"type\": \"list\", \"items\": {\"type\": \"boolean\"}, \"min_items\": -1}",
            "shape.range",
        ),
        (
            "{\"type\": \"list\", \"items\": {\"type\": \"boolean\"}, \"max_items\": 250001}",
            "shape.range",
        ),
        (
            "{\"type\": \"list\", \"items\": {\"type\": \"set\"}}",
            "shape.range",
        ),
        ("{\"type\": \"object\"}", "shape.missing_key"),
        ("{\"type\": \"object\", \"fields\": []}", "shape.type"),
        (
            "{\"type\": \"object\", \"fields\": {\"Bad\": {\"type\": \"boolean\"}}}",
            "shape.identifier",
        ),
        (
            "{\"type\": \"object\", \"fields\": {\"a\": {\"type\": \"boolean\", \"required\": 1}}}",
            "shape.type",
        ),
        (
            "{\"type\": \"object\", \"fields\": {\"a\": {\"type\": \"boolean\"}}, \"items\": {}}",
            "shape.unknown_key",
        ),
        (
            "{\"type\": \"list\", \"items\": {\"type\": \"object\", \"fields\": {\"a\": {\"type\": \"reference\", \"target\": \"spell\"}}}}",
            "ref.unresolved",
        ),
    ] {
        let copy = workspace();
        edit(
            copy.path(),
            FIELDS,
            "\"fields\": {",
            &format!("\"fields\": {{\"extra\": {spec}, "),
        );
        assert_eq!(codes(copy.path()), [(code, FIELDS.to_owned())], "{spec}");
    }
    let copy = workspace();
    edit(
        copy.path(),
        FIELDS,
        "\"fields\": {",
        "\"fields\": {\"extra\": {\"type\": \"list\", \"items\": {\"type\": \"object\", \"fields\": {\"a\": {\"type\": \"reference\", \"target\": \"spell\"}}}}, ",
    );
    let found = load(copy.path()).expect_err("unknown target");
    assert_eq!(
        found[0].message,
        "field \"extra[].a\" references unknown definition type \"spell\""
    );
}

#[test]
fn every_key_of_a_spec_is_checked() {
    const FIELDS: &str = "profile/schema/object-fields.jsonc";
    // One bad key hides no other.
    for (spec, expected) in [
        (
            "{\"type\": \"list\", \"min_items\": 2, \"max_items\": 1, \"items\": 3}",
            &["shape.range", "shape.type"][..],
        ),
        (
            "{\"type\": \"list\", \"required\": 1, \"items\": 3}",
            &["shape.type", "shape.type"],
        ),
        (
            "{\"type\": \"integer\", \"min\": \"a\", \"max\": \"b\"}",
            &["shape.type", "shape.type"],
        ),
        (
            "{\"type\": \"string\", \"max_length\": 0, \"values\": [1, \"a\", \"a\"]}",
            &["shape.range", "shape.type", "ref.duplicate"],
        ),
        (
            "{\"type\": \"list\", \"items\": {\"required\": true, \"extra\": 0}}",
            &[
                "shape.missing_key",
                "shape.unknown_key",
                "shape.unknown_key",
            ],
        ),
        (
            "{\"required\": 1, \"extra\": 0}",
            &["shape.missing_key", "shape.type", "shape.unknown_key"],
        ),
        (
            "{\"type\": \"object\", \"fields\": {\"Bad\": {\"type\": \"set\"}}}",
            &["shape.identifier", "shape.range"],
        ),
    ] {
        let copy = workspace();
        edit(
            copy.path(),
            FIELDS,
            "\"fields\": {",
            &format!("\"fields\": {{\"extra\": {spec}, "),
        );
        let found: Vec<_> = problems(copy.path())
            .into_iter()
            .map(|(code, _, _)| code)
            .collect();
        assert_eq!(found, expected, "{spec}");
    }
}

#[test]
fn an_overlay_edits_the_tree_in_memory() {
    let root = workspace();
    let before = load(root.path()).unwrap();
    let chunk = fs::read_to_string(root.path().join(CHUNK)).unwrap();
    let new_chunk = "{\"format\": \"tilewright.chunk/1\", \"plane\": \"overworld\", \"layer\": 5, \"chunk\": [0, 0],\n \"objects\": [{\"at\": [1, 1], \"proto\": \"tree\"}]}\n";
    let mut overlay = Overlay::new();
    overlay.insert(
        CHUNK.to_owned(),
        Some(chunk.replacen("\"proto\": \"wall\"", "\"proto\": \"tree\"", 1)),
    );
    overlay.insert(
        "planes/overworld/layers/5/0_0.jsonc".to_owned(),
        Some(new_chunk.to_owned()),
    );
    overlay.insert("planes/overworld/layers/0/-1_0.jsonc".to_owned(), None);
    // An entry that removes a file that is not there changes nothing.
    overlay.insert("planes/overworld/layers/0/.x.tmp".to_owned(), None);
    let world = load_edited(root.path(), &LoadOptions::default(), &overlay).unwrap();
    let chunks = &world.planes()["overworld"].chunks;
    assert!(chunks.contains_key(&(5, 0, 0)));
    assert!(!chunks.contains_key(&(0, -1, 0)));
    assert_eq!(chunks[&(0, 0, 0)].objects[1].proto, "tree");
    assert_ne!(world.source_digest(), before.source_digest());
    // Nothing was written.
    assert_eq!(fs::read_to_string(root.path().join(CHUNK)).unwrap(), chunk);
    assert!(!root.path().join("planes/overworld/layers/5").exists());
    assert_eq!(load(root.path()).unwrap(), before);

    // The digest is the digest of the tree as edited.
    fs::create_dir_all(root.path().join("planes/overworld/layers/5")).unwrap();
    fs::write(
        root.path().join("planes/overworld/layers/5/0_0.jsonc"),
        new_chunk,
    )
    .unwrap();
    fs::write(
        root.path().join(CHUNK),
        chunk.replacen("\"proto\": \"wall\"", "\"proto\": \"tree\"", 1),
    )
    .unwrap();
    fs::remove_file(root.path().join("planes/overworld/layers/0/-1_0.jsonc")).unwrap();
    assert_eq!(load(root.path()).unwrap(), world);

    // Overlay files are checked like files on disk, at their own positions.
    let mut broken = Overlay::new();
    broken.insert(CHUNK.to_owned(), Some("{\n  \"format\": 1,\n}".to_owned()));
    broken.insert("world.jsonc".to_owned(), None);
    let found = load_edited(root.path(), &LoadOptions::default(), &broken).unwrap_err();
    assert!(
        found
            .iter()
            .any(|problem| problem.code == "source.missing_file" && problem.path == "world.jsonc"),
        "{found:#?}"
    );
    broken.remove("world.jsonc");
    let found = load_edited(root.path(), &LoadOptions::default(), &broken).unwrap_err();
    assert!(
        found
            .iter()
            .any(|problem| problem.code == "jsonc.trailing_comma"
                && problem.path == CHUNK
                && problem.line == 2),
        "{found:#?}"
    );
    let small = LoadOptions {
        maximum_total_bytes: 10,
        ..LoadOptions::default()
    };
    let found = load_edited(root.path(), &small, &Overlay::new()).unwrap_err();
    assert!(found.iter().any(|problem| problem.code == "source.budget"));
}

#[cfg(unix)]
#[test]
fn an_overlay_file_replaces_whatever_has_its_name() {
    let root = workspace();
    let chunk = "planes/overworld/layers/0/5_5.jsonc";
    std::os::unix::fs::symlink(root.path().join(CHUNK), root.path().join(chunk)).unwrap();
    let mut overlay = Overlay::new();
    overlay.insert(
        chunk.to_owned(),
        Some(
            "{\"format\": \"tilewright.chunk/1\", \"plane\": \"overworld\", \"layer\": 0, \"chunk\": [5, 5]}\n"
                .to_owned(),
        ),
    );
    let world = load_edited(root.path(), &LoadOptions::default(), &overlay).unwrap();
    assert!(world.planes()["overworld"].chunks.contains_key(&(0, 5, 5)));
}

#[test]
fn diagnostics_of_many_files_share_one_cap() {
    let copy = workspace();
    for index in 0..30 {
        fs::write(
            copy.path().join(format!("defs/proto/bad{index}.jsonc")),
            "{\"format\": \"tilewright.def/1\", \"type\": \"proto\"}\n",
        )
        .unwrap();
    }
    let options = LoadOptions {
        maximum_diagnostics: 10,
        ..LoadOptions::default()
    };
    let found = load_with(copy.path(), &options).expect_err("the definitions lack ids");
    assert_eq!(found.len(), 11, "{found:?}");
    assert_eq!(
        found
            .iter()
            .filter(|diagnostic| diagnostic.code == "source.budget")
            .count(),
        1,
        "{found:?}"
    );
}

#[test]
fn overlay_files_count_against_the_entry_budget() {
    let root = workspace();
    let mut overlay = Overlay::new();
    for index in 0..10_000 {
        overlay.insert(format!("defs/proto/x{index}.jsonc"), Some("{}".to_owned()));
    }
    let small = LoadOptions {
        maximum_entries: 100,
        ..LoadOptions::default()
    };
    let found = load_edited(root.path(), &small, &overlay).unwrap_err();
    assert!(
        found
            .iter()
            .any(|diagnostic| diagnostic.code == "source.budget"),
        "{found:?}"
    );
    // So do removals, before anything is read.
    let removals: Overlay = (0..101)
        .map(|index| (format!("defs/proto/x{index}.jsonc"), None))
        .collect();
    let found = load_edited(root.path(), &small, &removals).unwrap_err();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].code, "source.budget");
    // Within the budget, the same names are listed.
    let mut few = Overlay::new();
    few.insert("defs/proto/x0.jsonc".to_owned(), Some("{}".to_owned()));
    let found = load_edited(root.path(), &small, &few).unwrap_err();
    assert!(
        !found
            .iter()
            .any(|diagnostic| diagnostic.code == "source.budget"),
        "{found:?}"
    );
}

#[test]
fn a_failed_load_says_why_even_with_no_room_for_diagnostics() {
    let copy = workspace();
    fs::write(copy.path().join("defs/proto/bad.jsonc"), "{}\n").unwrap();
    let options = LoadOptions {
        maximum_diagnostics: 0,
        ..LoadOptions::default()
    };
    let found = load_with(copy.path(), &options).expect_err("the definition is invalid");
    assert!(!found.is_empty());
}

/// The places where the layout lists a directory, each with a directory
/// it has no place for, and a file path beneath it.
const STRAYS: [&str; 7] = [
    "planes/attic",
    "planes/overworld/notes",
    "planes/overworld/layers/notes",
    "planes/overworld/layers/0/notes",
    "defs/sound",
    "defs/proto/notes",
    "planes/overworld/layers/5",
];

#[test]
fn a_directory_that_holds_no_file_is_ignored() {
    let copy = workspace();
    let root = copy.path();
    let fixture = load(&fixture()).unwrap();
    for stray in STRAYS {
        fs::create_dir_all(root.join(stray).join("deeper/still")).unwrap();
        fs::create_dir(root.join(stray).join("beside")).unwrap();
    }
    // Nothing changes: they hold nothing to read, as version control has
    // them.
    assert_eq!(load(root).unwrap(), fixture);
}

#[test]
fn a_directory_that_holds_a_file_at_any_depth_is_not_ignored() {
    // `planes/overworld/layers/5` is a layer, which may hold files.
    for stray in &STRAYS[..6] {
        let copy = workspace();
        let root = copy.path();
        fs::create_dir_all(root.join(stray).join("deeper/still")).unwrap();
        fs::write(root.join(stray).join("deeper/still/x.txt"), "x").unwrap();
        assert!(
            has(&problems(root), "source.unexpected_file", stray),
            "{stray}"
        );
    }
}

/// The message of the problem at `path`.
fn message_at(root: &Path, path: &str) -> String {
    load(root)
        .unwrap_err()
        .into_iter()
        .find(|problem| problem.code == "source.unexpected_file" && problem.path == path)
        .map(|problem| problem.message)
        .unwrap_or_default()
}

#[cfg(unix)]
#[test]
fn a_link_a_special_file_a_name_not_utf8_or_a_listing_that_fails_count_as_a_file() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    type Make = fn(&Path) -> String;
    let entries: [(&str, Make); 4] = [
        ("a link", |directory| {
            symlink("elsewhere", directory.join("link")).unwrap();
            "a symbolic link, at planes/attic/deeper/link".to_owned()
        }),
        ("a special file", |directory| {
            std::os::unix::net::UnixListener::bind(directory.join("socket")).unwrap();
            "a special file, at planes/attic/deeper/socket".to_owned()
        }),
        ("a name not UTF-8", |directory| {
            use std::os::unix::ffi::OsStrExt as _;
            let name = std::ffi::OsStr::from_bytes(b"\xff");
            let _ = fs::create_dir(directory.join(name));
            "an entry whose name is not UTF-8, in planes/attic/deeper".to_owned()
        }),
        ("a directory that cannot be listed", |directory| {
            let locked = directory.join("locked");
            fs::create_dir(&locked).unwrap();
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
            "a directory that cannot be listed, at planes/attic/deeper/locked".to_owned()
        }),
    ];
    for (what, make) in entries {
        let copy = workspace();
        let root = copy.path();
        let directory = root.join("planes/attic/deeper");
        fs::create_dir_all(&directory).unwrap();
        let expected = make(&directory);
        // Some file systems refuse a name, and a user that may read any
        // directory lists a locked one: nothing to check then.
        let made = fs::read_dir(&directory).unwrap().next().is_some();
        let locked = what != "a directory that cannot be listed"
            || fs::read_dir(directory.join("locked")).is_err();
        if made && locked {
            // The problem says what was found, and where.
            let message = message_at(root, "planes/attic");
            assert!(
                message.starts_with("not a plane listed in world.jsonc; ")
                    && message.ends_with(&expected),
                "{what}: {message}"
            );
        }
        // A directory that cannot be listed is still there to be removed.
        let locked = directory.join("locked");
        if locked.exists() {
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
}

#[test]
fn a_directory_named_like_a_document_among_documents_is_not_ignored() {
    for path in [
        "planes/overworld/notes.jsonc",
        // Not Zones.JSONC: where names ignore case, that is zones.jsonc.
        "planes/overworld/Notes.JSONC",
        "planes/overworld/layers/0/5_5.jsonc",
        "planes/overworld/layers/0/notes.JSONC",
        "defs/proto/rock.jsonc",
    ] {
        let copy = workspace();
        let root = copy.path();
        fs::create_dir(root.join(path)).unwrap();
        assert!(
            has(&problems(root), "source.unexpected_file", path),
            "{path}"
        );
    }
    // Where the layout has only directories, it is one.
    let copy = workspace();
    fs::create_dir(copy.path().join("planes/notes.jsonc")).unwrap();
    assert!(load(copy.path()).is_ok());
}

#[test]
fn a_directory_the_overlay_leaves_without_files_is_ignored() {
    let copy = workspace();
    let root = copy.path();
    fs::create_dir_all(root.join("planes/attic/layers/2")).unwrap();
    let mut overlay = Overlay::new();
    for file in [
        "planes/attic/plane.jsonc",
        "planes/attic/layers/2/0_0.jsonc",
    ] {
        fs::write(root.join(file), "{}\n").unwrap();
        overlay.insert(file.to_owned(), None);
    }
    assert!(has(
        &problems(root),
        "source.unexpected_file",
        "planes/attic"
    ));
    let world = load_edited(root, &LoadOptions::default(), &overlay).unwrap();
    assert_eq!(world, load(&fixture()).unwrap());
    // One file it keeps, or makes, is a file.
    let mut kept = overlay.clone();
    kept.remove("planes/attic/layers/2/0_0.jsonc");
    assert!(load_edited(root, &LoadOptions::default(), &kept).is_err());
    let mut made = overlay.clone();
    made.insert("planes/attic/x.jsonc".to_owned(), Some("{}\n".to_owned()));
    assert!(load_edited(root, &LoadOptions::default(), &made).is_err());
}

/// The least `maximum_entries` the tree at `root` loads with, the
/// overlay applied.
fn least_entries(root: &Path, overlay: &Overlay) -> usize {
    let passes = |maximum_entries| {
        let options = LoadOptions {
            maximum_entries,
            ..LoadOptions::default()
        };
        load_edited(root, &options, overlay).is_ok()
    };
    let (mut low, mut high) = (0, 1 << 16);
    assert!(passes(high) && !passes(low));
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        if passes(middle) {
            high = middle;
        } else {
            low = middle;
        }
    }
    high
}

#[test]
fn a_directory_that_holds_no_file_costs_every_entry_listed_in_it() {
    // The load lists planes/attic and every directory in it to see that it
    // holds no file, and counts each entry once: attic, 40 d's and 40 e's.
    let plain = least_entries(&fixture(), &Overlay::new());
    let copy = workspace();
    let root = copy.path();
    for index in 0..40 {
        fs::create_dir_all(root.join(format!("planes/attic/d{index}/e"))).unwrap();
    }
    assert!(load(root).is_ok());
    assert_eq!(least_entries(root, &Overlay::new()), plain + 81);
}

#[test]
fn an_entry_the_overlay_removes_is_not_counted_wherever_it_is_listed() {
    let plain = least_entries(&fixture(), &Overlay::new());
    // Listed before the directory's other entry or after it, by name and
    // creation order, a file the overlay removes costs nothing.
    for name in [
        "1_0.jsonc",
        "2_0.jsonc",
        "3_0.jsonc",
        "4_0.jsonc",
        "5_0.jsonc",
        "6_0.jsonc",
    ] {
        let copy = workspace();
        let root = copy.path();
        let path = format!("planes/vault/layers/0/{name}");
        fs::write(root.join(&path), "{}\n").unwrap();
        let mut overlay = Overlay::new();
        overlay.insert(path, None);
        assert_eq!(least_entries(root, &overlay), plain, "{name}");
    }
}

/// Makes the directories of `relative` beneath `root`, and with `file` an
/// empty file at its end. On Unix each is made through its parent's handle,
/// so that a path longer than the platform allows from the root, 1,024
/// bytes on macOS, can be made, as the loader reads it.
fn make_beneath(root: &Path, relative: &str, file: Option<&str>) {
    #[cfg(unix)]
    {
        use rustix::fs::{CWD, Mode, OFlags, mkdirat, openat};
        let flags = OFlags::DIRECTORY | OFlags::RDONLY;
        let mut directory = openat(CWD, root, flags, Mode::empty()).unwrap();
        for name in relative.split('/') {
            match mkdirat(&directory, name, Mode::from_raw_mode(0o755)) {
                Ok(()) | Err(rustix::io::Errno::EXIST) => {}
                Err(error) => panic!("{relative}: {error}"),
            }
            directory = openat(&directory, name, flags, Mode::empty()).unwrap();
        }
        if let Some(file) = file {
            let flags = OFlags::CREATE | OFlags::WRONLY;
            openat(&directory, file, flags, Mode::from_raw_mode(0o644)).unwrap();
        }
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(root.join(relative)).unwrap();
        if let Some(file) = file {
            fs::write(root.join(relative).join(file), "").unwrap();
        }
    }
}

#[test]
fn a_directory_deeper_than_a_document_path_counts_as_a_file() {
    // As deep as a document's path may be, 32 components, or as long, it
    // is looked into; deeper or longer, it counts as a file.
    for (components, name, ignored) in [
        (32, "a", true),
        (33, "a", false),
        (10, &"n".repeat(120)[..], true),
        (11, &"n".repeat(120)[..], false),
    ] {
        let copy = workspace();
        let root = copy.path();
        let mut path = "planes/attic".to_owned();
        while path.split('/').count() < components {
            path = format!("{path}/{name}");
        }
        make_beneath(root, &path, None);
        if ignored {
            assert!(load(root).is_ok(), "{components} {}", path.len());
        } else {
            let message = message_at(root, "planes/attic");
            assert!(
                message.contains("a directory deeper than a document's path may be, at "),
                "{components} {}: {message}",
                path.len()
            );
        }
    }
}

#[test]
fn a_deep_or_wide_stray_directory_is_looked_into_in_bounded_time() {
    let copy = workspace();
    let root = copy.path();
    // Far deeper than a path may be: it is not looked into past that. Not
    // deeper still, since removing the tree afterwards recurses a level at
    // a time, and on macOS a test's stack takes no more than a few hundred.
    let deep = vec!["a"; 200].join("/");
    make_beneath(root, &format!("planes/attic/{deep}"), Some("x.txt"));
    // Wide: each directory is listed once, from a path no longer than a
    // document's.
    for index in 0..4_000 {
        fs::create_dir_all(root.join(format!("planes/wide/{index}/{index}"))).unwrap();
    }
    let started = std::time::Instant::now();
    let message = message_at(root, "planes/attic");
    assert!(
        message.contains("deeper than a document's path"),
        "{message}"
    );
    assert!(!has(
        &problems(root),
        "source.unexpected_file",
        "planes/wide"
    ));
    assert!(started.elapsed() < std::time::Duration::from_secs(30));
}

#[test]
fn a_directory_at_a_staging_name_is_not_ignored() {
    for path in [
        "planes/overworld/.plane.jsonc.tilewright-tmp",
        "planes/overworld/layers/0/.0_0.jsonc.tilewright-tmp",
        "defs/proto/.tree.jsonc.tilewright-tmp",
        "planes/.attic.tilewright-tmp",
        // In any case.
        "planes/.attic.TILEWRIGHT-TMP",
        "defs/.proto.Tilewright-Tmp",
    ] {
        let copy = workspace();
        let root = copy.path();
        fs::create_dir(root.join(path)).unwrap();
        assert!(
            has(&problems(root), "source.unexpected_file", path),
            "{path}"
        );
    }
    // A name that ends so but does not start with `.` is no staging name:
    // a plane or a type may have it. Nor is the rule applied below the
    // directories the layout lists, in a directory that holds no file.
    for path in [
        "planes/attic.tilewright-tmp",
        "planes/attic/.plane.jsonc.tilewright-tmp",
        "planes/overworld/notes/.zones.jsonc.tilewright-tmp",
    ] {
        let copy = workspace();
        fs::create_dir_all(copy.path().join(path)).unwrap();
        assert!(load(copy.path()).is_ok(), "{path}");
    }
}

#[test]
fn overlay_keys_must_be_paths() {
    let root = workspace();
    for key in [
        format!("defs/{}/x.jsonc", "a".repeat(300)),
        "defs/../x.jsonc".to_owned(),
        String::new(),
    ] {
        let mut overlay = Overlay::new();
        overlay.insert(key.clone(), Some("{}".to_owned()));
        let found = load_edited(root.path(), &LoadOptions::default(), &overlay).unwrap_err();
        assert_eq!(found.len(), 1, "{key}: {found:?}");
        assert_eq!(found[0].code, "source.path", "{found:?}");
        assert!(found[0].message.len() < 200, "{found:?}");
    }
}

#[test]
fn reading_stopped_at_the_cap_is_reported() {
    let copy = workspace();
    // Each file has one syntax error, found as it is read.
    for index in 0..30 {
        fs::write(
            copy.path().join(format!("defs/proto/bad{index}.jsonc")),
            "{,}\n",
        )
        .unwrap();
    }
    let options = LoadOptions {
        maximum_diagnostics: 10,
        ..LoadOptions::default()
    };
    let found = load_with(copy.path(), &options).expect_err("the files do not parse");
    assert_eq!(found.len(), 11, "{found:?}");
    assert!(
        found
            .iter()
            .any(|diagnostic| diagnostic.code == "source.budget"),
        "{found:?}"
    );
}

const VAULT_CHUNK: &str = "planes/vault/layers/0/0_0.jsonc";

#[test]
fn object_uids_are_indexed_at_every_depth_and_plane() {
    let world = load(&fixture()).expect("the fixture is valid");
    let location = |plane: &str, chunk: (i32, i64, i64), path: &[usize]| ObjectLocation {
        plane: plane.to_owned(),
        chunk,
        path: path.to_vec(),
    };
    let expected = [
        (
            "o.k3vq7zr2mxa5d6wfh4pnyt2cgu",
            location("overworld", (0, 0, 0), &[4, 1, 0]),
        ),
        ("ruin.north_wall", location("overworld", (0, 0, 0), &[1])),
        ("vault.chest", location("vault", (0, 0, 0), &[0])),
        ("village.chest", location("overworld", (0, 0, 0), &[4])),
        (
            "village.chest.small",
            location("overworld", (0, 0, 0), &[4, 1]),
        ),
    ];
    assert_eq!(
        world
            .object_uids()
            .iter()
            .map(|(uid, location)| (uid.as_str(), location.clone()))
            .collect::<Vec<_>>(),
        expected
    );
    for (uid, location) in &expected {
        assert_eq!(world.object_location(uid), Some(location));
        let object = world.object(uid).expect("indexed objects resolve");
        assert_eq!(object.uid.as_deref(), Some(*uid));
    }
    let coin = world.object("o.k3vq7zr2mxa5d6wfh4pnyt2cgu").unwrap();
    assert_eq!(coin.at, None);
    assert_eq!(coin.fields, [("count".to_owned(), FieldValue::Integer(1))]);
    assert_eq!(world.object("village.chest").unwrap().at, Some([2, 2]));
    assert!(world.object("nothing").is_none());
    assert!(world.object_location("nothing").is_none());
    // Objects without a uid are not indexed.
    let chunk = &world.planes()["overworld"].chunks[&(0, 0, 0)];
    assert_eq!(chunk.objects[0].uid, None);
    assert_eq!(chunk.object(&[4, 0]).unwrap().uid, None);
    assert!(chunk.object(&[]).is_none());
    assert!(chunk.object(&[4, 2]).is_none());
    assert!(chunk.object(&[6]).is_none());
}

#[test]
fn duplicate_object_uids_are_reported_where_they_repeat() {
    // On another plane, in the same chunk, and in an inventory.
    for (path, from, to) in [
        (
            VAULT_CHUNK,
            "\"uid\": \"vault.chest\"",
            "\"uid\": \"village.chest\"",
        ),
        (
            CHUNK,
            "{\"at\": [7, 0], \"proto\": \"tree\"}",
            "{\"uid\": \"ruin.north_wall\", \"at\": [7, 0], \"proto\": \"tree\"}",
        ),
        (
            CHUNK,
            "{\"proto\": \"coin\", \"fields\": {\"count\": 3}}",
            "{\"uid\": \"village.chest.small\", \"proto\": \"coin\", \"fields\": {\"count\": 3}}",
        ),
    ] {
        let copy = workspace();
        edit(copy.path(), path, from, to);
        let diagnostics = load(copy.path()).expect_err("a uid is used twice");
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        let diagnostic = &diagnostics[0];
        assert_eq!(
            (diagnostic.code, diagnostic.path.as_str()),
            ("ref.duplicate", path)
        );
        assert!(
            diagnostic
                .message
                .ends_with(&format!("is already used by an object in {CHUNK}")),
            "{diagnostic}"
        );
    }

    // The second object to claim a uid, in document order, is the one
    // reported: here the inventory entry after its holder.
    let copy = workspace();
    edit(
        copy.path(),
        CHUNK,
        "{\"proto\": \"coin\", \"fields\": {\"count\": 3}}",
        "{\"uid\": \"village.chest\", \"proto\": \"coin\", \"fields\": {\"count\": 3}}",
    );
    let found = problems(copy.path());
    let line = fs::read_to_string(copy.path().join(CHUNK))
        .unwrap()
        .lines()
        .position(|line| line.contains("\"uid\": \"village.chest\", \"proto\": \"coin\""))
        .unwrap()
        + 1;
    assert_eq!(found, [("ref.duplicate", CHUNK.to_owned(), line)]);

    // Every repeat in one inventory is reported, as is a problem in an
    // entry after them.
    let copy = workspace();
    edit(
        copy.path(),
        CHUNK,
        "{\"proto\": \"coin\", \"fields\": {\"count\": 3}},",
        "{\"uid\": \"ruin.north_wall\", \"proto\": \"coin\"}, {\"uid\": \"village.chest\", \"proto\": \"coin\"}, {\"proto\": \"missing\"},",
    );
    let found: Vec<_> = load(copy.path())
        .expect_err("uids repeat")
        .into_iter()
        .map(|diagnostic| (diagnostic.code, diagnostic.path, diagnostic.message))
        .collect();
    let repeat = |uid: &str| {
        (
            "ref.duplicate",
            CHUNK.to_owned(),
            format!("object uid \"{uid}\" is already used by an object in {CHUNK}"),
        )
    };
    assert_eq!(
        found,
        [
            repeat("ruin.north_wall"),
            repeat("village.chest"),
            (
                "ref.unresolved",
                CHUNK.to_owned(),
                "no proto definition \"missing\"".to_owned()
            ),
        ]
    );
}

#[test]
fn a_malformed_uid_does_not_stop_the_checks_of_its_object() {
    let copy = workspace();
    edit(
        copy.path(),
        CHUNK,
        "{\"uid\": \"village.chest\", \"at\": [2, 2], \"proto\": \"chest\", \"fields\": {\"locked\": true,",
        "{\"uid\": \"Village\", \"at\": [2, 2], \"proto\": \"chest\", \"fields\": {\"locked\": 1,",
    );
    edit(
        copy.path(),
        CHUNK,
        "{\"proto\": \"coin\", \"fields\": {\"count\": 3}},",
        "{\"uid\": \"ruin.north_wall\", \"proto\": \"coin\"}, {\"proto\": \"missing\"},",
    );
    let found: Vec<_> = problems(copy.path())
        .into_iter()
        .map(|(code, path, _)| (code, path))
        .collect();
    assert_eq!(
        found,
        [
            ("shape.identifier", CHUNK.to_owned()),
            ("shape.type", CHUNK.to_owned()),
            ("ref.duplicate", CHUNK.to_owned()),
            ("ref.unresolved", CHUNK.to_owned()),
        ]
    );
}

#[test]
fn object_uids_are_identifiers_of_at_most_128_bytes() {
    let longest = format!("a{}", "0".repeat(127));
    let copy = workspace();
    edit(
        copy.path(),
        VAULT_CHUNK,
        "\"uid\": \"vault.chest\"",
        &format!("\"uid\": \"{longest}\""),
    );
    let world = load(copy.path()).expect("a 128-byte uid is valid");
    assert!(world.object(&longest).is_some());
    for (uid, code) in [
        (format!("\"{longest}0\""), "shape.identifier"),
        ("\"\"".to_owned(), "shape.identifier"),
        ("\"Vault.Chest\"".to_owned(), "shape.identifier"),
        ("\"_runtime\"".to_owned(), "shape.identifier"),
        ("\"vault chest\"".to_owned(), "shape.identifier"),
        ("7".to_owned(), "shape.type"),
        ("null".to_owned(), "shape.type"),
    ] {
        let copy = workspace();
        edit(
            copy.path(),
            VAULT_CHUNK,
            "\"uid\": \"vault.chest\"",
            &format!("\"uid\": {uid}"),
        );
        let found: Vec<_> = problems(copy.path())
            .into_iter()
            .map(|(code, path, _)| (code, path))
            .collect();
        assert_eq!(found, [(code, VAULT_CHUNK.to_owned())], "{uid}");
    }
}

#[test]
fn a_root_and_what_is_in_it_exist() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("file.jsonc"), "{}").unwrap();
    let root = crate::SourceRoot::new(directory.path());
    assert!(root.exists("").unwrap());
    assert!(root.exists("file.jsonc").unwrap());
    assert!(!root.exists("nope.jsonc").unwrap());
    // A path through a file names nothing.
    assert!(!root.exists("file.jsonc/inside").unwrap());
    let missing = crate::SourceRoot::new(&directory.path().join("missing"));
    assert!(!missing.exists("").unwrap());
}

/// Links in `directory` to its `file.jsonc` and `sub`, and what `length`
/// and `read` say of paths through them; on Unix only, where a test can
/// make links without privileges.
fn links(directory: &Path) -> Vec<(&'static str, &'static str)> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("file.jsonc", directory.join("link.jsonc")).unwrap();
        std::os::unix::fs::symlink("sub", directory.join("linked")).unwrap();
        vec![
            ("link.jsonc", "link link.jsonc"),
            ("linked/deep.jsonc", "link linked"),
        ]
    }
    #[cfg(not(unix))]
    {
        let _ = directory;
        Vec::new()
    }
}

/// The class of an access result, to compare `length` with `read`.
fn access_class<T>(result: &Result<Option<T>, crate::AccessError>) -> String {
    match result {
        Ok(Some(_)) => "found".to_owned(),
        Ok(None) => "missing".to_owned(),
        Err(crate::AccessError::Path(path)) => format!("path {path}"),
        Err(crate::AccessError::Link(path)) => format!("link {path}"),
        Err(crate::AccessError::Unexpected(path)) => format!("unexpected {path}"),
        Err(crate::AccessError::TooLarge(path)) => format!("too large {path}"),
        Err(crate::AccessError::Locked) => "locked".to_owned(),
        Err(crate::AccessError::Io(path, _)) => format!("io {path}"),
    }
}

#[test]
fn a_length_is_checked_as_a_read_is_and_reads_nothing() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("file.jsonc"), "{\"a\": 1}").unwrap();
    std::fs::write(directory.path().join("empty.jsonc"), "").unwrap();
    std::fs::create_dir(directory.path().join("sub")).unwrap();
    std::fs::write(directory.path().join("sub/deep.jsonc"), [b'x'; 300]).unwrap();
    let root = crate::SourceRoot::new(directory.path());
    assert_eq!(root.length("file.jsonc").unwrap(), Some(8));
    assert_eq!(root.length("empty.jsonc").unwrap(), Some(0));
    assert_eq!(root.length("sub/deep.jsonc").unwrap(), Some(300));
    assert_eq!(root.length("nope.jsonc").unwrap(), None);
    assert_eq!(root.length("nope/deeper.jsonc").unwrap(), None);
    let cases = [
        ("file.jsonc", "found"),
        ("sub/deep.jsonc", "found"),
        ("nope.jsonc", "missing"),
        ("sub", "unexpected sub"),
        ("", "unexpected "),
        ("../file.jsonc", "path ../file.jsonc"),
        ("sub/../file.jsonc", "path sub/../file.jsonc"),
        ("/file.jsonc", "path /file.jsonc"),
        ("sub\\deep.jsonc", "path sub\\deep.jsonc"),
    ];
    for (path, expected) in cases.into_iter().chain(links(directory.path())) {
        let length = root.length(path);
        // Whatever reading says of the path, its length says too.
        let read = root.read(path, u64::MAX);
        assert_eq!(access_class(&length), expected, "{path}");
        assert_eq!(access_class(&length), access_class(&read), "{path}");
    }
    // A length larger than any read limit is still given: nothing is read.
    assert!(matches!(
        root.read("sub/deep.jsonc", 10),
        Err(crate::AccessError::TooLarge(_))
    ));
    assert_eq!(root.length("sub/deep.jsonc").unwrap(), Some(300));
    let missing = crate::SourceRoot::new(&directory.path().join("missing"));
    assert_eq!(
        access_class(&missing.length("file.jsonc")),
        access_class(&missing.read("file.jsonc", 10))
    );
}

#[test]
fn only_a_removal_left_pending_says_so() {
    let pending = crate::AccessError::Io(
        "file".to_owned(),
        std::io::Error::new(
            std::io::ErrorKind::ResourceBusy,
            crate::access::RemovalPending,
        ),
    );
    assert!(pending.removal_pending());
    assert!(
        pending
            .to_string()
            .contains("stays until another program closes it")
    );
    let busy = crate::AccessError::Io(
        "file".to_owned(),
        std::io::Error::new(std::io::ErrorKind::ResourceBusy, "busy"),
    );
    assert!(!busy.removal_pending());
    assert!(!crate::AccessError::Locked.removal_pending());
}
