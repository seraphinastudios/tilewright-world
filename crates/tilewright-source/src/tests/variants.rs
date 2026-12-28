// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Variants and mixes (`docs/spec/FORMAT.md` section 11.1).

use super::{copy_tree, edit, load};
use crate::{
    DEFAULT_MIX, FieldValue, LoadOptions, MAXIMUM_MIXES, Object, Overlay, SourceRoot,
    VariantChoice, World,
    index::{Holder, Role, Target},
    transitions::MAXIMUM_VARIANTS,
};
use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
};

const TREE: &str = "defs/proto/tree.jsonc";
const LAMP: &str = "defs/proto/lamp.jsonc";
const CHUNK: &str = "planes/grove/layers/0/0_0.jsonc";

fn grove() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/variants")
}

/// A writable copy of the fixture.
fn copy() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    copy_tree(&grove(), directory.path());
    directory
}

/// The `(code, path, message)` of every diagnostic of the fixture with
/// `from` replaced by `to` in `path`.
fn changed(path: &str, from: &str, to: &str) -> Vec<(&'static str, String, String)> {
    let copy = copy();
    edit(copy.path(), path, from, to);
    load(copy.path())
        .err()
        .unwrap_or_default()
        .into_iter()
        .map(|problem| (problem.code, problem.path, problem.message))
        .collect()
}

fn walk(
    world: &World,
    output: &mut String,
    object: &Object,
    (layer, tile): (i32, [i64; 2]),
    depth: usize,
) {
    let variant = world.object_variant(object, layer, tile);
    write!(
        output,
        "{:indent$}{},{} {} {}",
        "",
        tile[0],
        tile[1],
        object.proto,
        variant.map_or("-", |variant| variant.id.as_str()),
        indent = 2 * depth
    )
    .unwrap();
    for (name, value) in world.object_fields(object, layer, tile) {
        match value {
            FieldValue::Integer(number) => write!(output, " {name}={number}").unwrap(),
            FieldValue::String(text) => write!(output, " {name}=\"{text}\"").unwrap(),
            other => panic!("the fixture has no {other:?}"),
        }
    }
    output.push('\n');
    for item in &object.inventory {
        walk(world, output, item, (layer, tile), depth + 1);
    }
}

#[test]
fn every_object_comes_to_what_the_fixture_lists() {
    let world = load(&grove()).unwrap();
    let mut found = String::new();
    for ((layer, cx, cy), chunk) in &world.planes()["grove"].chunks {
        write!(found, "\nlayer {layer} chunk {cx},{cy}\n").unwrap();
        for object in &chunk.objects {
            let [x, y] = object.at.unwrap().map(i64::from);
            let tile = [cx * 32 + x, cy * 32 + y];
            walk(&world, &mut found, object, (*layer, tile), 0);
        }
    }
    let listed = std::fs::read_to_string(grove().join("picks.txt")).unwrap();
    let start = listed.find("\nlayer").unwrap();
    assert_eq!(found, listed.replace("\r\n", "\n")[start..]);
}

#[test]
fn an_object_keeps_what_it_says_and_a_prototype_what_it_has() {
    let world = load(&grove()).unwrap();
    let tree = world.variants("tree").unwrap();
    assert_eq!(tree.variants().len(), 2);
    let mix = &tree.mixes()[DEFAULT_MIX];
    assert_eq!(mix.seed(), 7);
    assert_eq!(
        mix.entries(),
        [("hanging".to_owned(), 50), ("dense".to_owned(), 50)]
    );
    assert_eq!(
        world.variants("lamp").unwrap().mixes()[DEFAULT_MIX].seed(),
        0
    );
    assert!(world.variants("crate").is_none());
    let old = world.object("grove.old-tree").unwrap();
    assert_eq!(old.variant, Some(VariantChoice::Mix("default".to_owned())));
    assert_eq!(old.fields.len(), 2);
    // A name the prototype does not have, which no loaded object has.
    let mut other = old.clone();
    other.variant = Some(VariantChoice::Mix("meadow".to_owned()));
    assert!(world.object_variant(&other, 0, [0, 0]).is_none());
    assert_eq!(world.object_fields(&other, 0, [0, 0]).len(), 2);
}

/// With one seed and a fixed sum, moving weight from one variant of two to
/// the other changes only the tiles the weight stands for.
#[test]
fn weights_with_a_fixed_sum_change_few_picks() {
    let world = load(&grove()).unwrap();
    let mixes = world.variants("tree").unwrap().mixes();
    let (even, deep) = (&mixes[DEFAULT_MIX], &mixes["deep_wood"]);
    let mut changed = 0;
    for x in -50..50 {
        for y in -50..50 {
            match (even.pick(0, [x, y]), deep.pick(0, [x, y])) {
                ("hanging", "dense") => changed += 1,
                (before, after) => assert_eq!(before, after),
            }
        }
    }
    // 30 of 100 in 10,000 tiles.
    assert!((2_800..3_200).contains(&changed), "{changed}");
}

#[test]
fn objects_name_a_mix_or_a_variant_their_prototype_has() {
    let old = "\"at\": [12, 4], \"proto\": \"tree\", \"mix\": \"default\"";
    let with = |keys: &str| {
        changed(
            CHUNK,
            old,
            &format!("\"at\": [12, 4], \"proto\": \"tree\", {keys}"),
        )
    };
    assert_eq!(with("\"mix\": \"deep_wood\""), []);
    assert_eq!(with("\"variant\": \"dense\""), []);
    for (keys, code, message) in [
        (
            "\"mix\": \"dense\"",
            "ref.unresolved",
            "prototype \"tree\" has no mix \"dense\"",
        ),
        (
            "\"variant\": \"default\"",
            "ref.unresolved",
            "prototype \"tree\" has no variant \"default\"",
        ),
        (
            "\"mix\": \"default\", \"variant\": \"dense\"",
            "shape.unknown_key",
            "an object names a mix or a variant, not both",
        ),
        (
            "\"mix\": \"Default\"",
            "shape.identifier",
            "\"Default\" is not a valid identifier",
        ),
        (
            "\"variant\": 1",
            "shape.type",
            "expected a string, found integer",
        ),
    ] {
        assert_eq!(
            with(keys),
            [(code, CHUNK.to_owned(), message.to_owned())],
            "{keys}"
        );
    }
    // A prototype without variants has no mix, not even the default one.
    assert_eq!(
        changed(
            CHUNK,
            "\"proto\": \"crate\"",
            "\"proto\": \"crate\", \"mix\": \"default\""
        ),
        [(
            "ref.unresolved",
            CHUNK.to_owned(),
            "prototype \"crate\" has no mix \"default\"".to_owned()
        )]
    );
}

#[test]
fn a_prototype_that_does_not_read_says_so_once() {
    // Its objects name mixes and variants, about which nothing is known.
    let found = changed(TREE, "\"weight\": 80", "\"weight\": 0");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((found[0].0, found[0].1.as_str()), ("shape.range", TREE));
    // Nor when it seems to have none: both keys misspelled, or misplaced.
    let copy = copy();
    let text = std::fs::read_to_string(copy.path().join(TREE)).unwrap();
    let (fields, own) = text.split_once("[1, 1]},").unwrap();
    let own = own.trim_end().strip_suffix('}').unwrap();
    for (tree, code) in [
        (
            text.replace("\"variants\"", "\"variant\"")
                .replace("\"mixes\"", "\"mix\""),
            "shape.unknown_key",
        ),
        (format!("{fields}[1, 1],{own}}}}}"), "shape.unknown_key"),
        (
            format!("{fields}[1, 1]}}, \"custom\": {{{own}}}}}"),
            "shape.identifier",
        ),
    ] {
        std::fs::write(copy.path().join(TREE), &tree).unwrap();
        let found = load(copy.path()).unwrap_err();
        assert_eq!(found.len(), 2, "{tree}: {found:?}");
        for problem in found {
            assert_eq!((problem.code, problem.path.as_str()), (code, TREE));
        }
    }
}

#[test]
fn every_problem_of_variants_and_mixes_is_reported() {
    let dense = "{\"model\": \"tree_dense\"}";
    let deep = "{\"seed\": 7, \"of\": [{\"variant\": \"hanging\", \"weight\": 20}, {\"variant\": \"dense\", \"weight\": 80}]}";
    for (from, to, code, message) in [
        // Only fields an object may set, with their types.
        (
            dense,
            "{\"footprint\": [2, 1]}",
            "shape.unknown_key",
            "field \"footprint\" is not in",
        ),
        (dense, "{\"light\": 256}", "shape.range", "outside"),
        (
            "\"variants\": {",
            "\"variants\": {}, \"custom\": {",
            "shape.range",
            "variants must have 1 to 256 entries",
        ),
        (dense, "[]", "shape.type", "expected an object"),
        ("\"dense\": {", "\"Dense\": {", "shape.identifier", "Dense"),
        // Mixes.
        (deep, "[]", "shape.type", "expected an object"),
        (deep, "{\"seed\": 7}", "shape.missing_key", "\"of\""),
        (deep, "{\"of\": []}", "shape.range", "1 to 256 variants"),
        (
            deep,
            "{\"of\": [\"oak\"]}",
            "ref.unresolved",
            "no variant \"oak\"",
        ),
        (
            deep,
            "{\"of\": [\"dense\", {\"variant\": \"dense\"}]}",
            "ref.duplicate",
            "listed twice",
        ),
        (deep, "{\"of\": [7]}", "shape.type", "expected a variant"),
        (
            deep,
            "{\"of\": [{\"variant\": \"dense\", \"weight\": 65536}]}",
            "shape.range",
            "65536",
        ),
        (
            deep,
            "{\"of\": [{\"proto\": \"dense\", \"variant\": \"dense\"}]}",
            "shape.unknown_key",
            "proto",
        ),
        (
            deep,
            "{\"seed\": -1, \"of\": [\"dense\"]}",
            "shape.range",
            "-1",
        ),
        (
            "\"default\": {\"seed\": 7,",
            "\"usual\": {\"seed\": 7,",
            "shape.missing_key",
            "must have the mix \"default\"",
        ),
        (
            "\"mixes\": {",
            "\"mixtures\": {",
            "shape.missing_key",
            "both \"variants\" and \"mixes\"",
        ),
    ] {
        let found = changed(TREE, from, to);
        assert!(
            found.iter().any(|(found, path, text)| *found == code
                && path == TREE
                && text.contains(message)),
            "{to}: {found:?}"
        );
    }
    // Only prototypes have them.
    let copy = copy();
    let root = copy.path();
    edit(
        root,
        "profile/profile.jsonc",
        "\"proto\": {\"schema\": \"schema/proto.jsonc\"}",
        "\"proto\": {\"schema\": \"schema/proto.jsonc\"}, \"plan\": {\"schema\": \"schema/zone-properties.jsonc\"}",
    );
    std::fs::create_dir(root.join("defs/plan")).unwrap();
    std::fs::write(
        root.join("defs/plan/a.jsonc"),
        "{\"format\": \"tilewright.def/1\", \"type\": \"plan\", \"id\": \"a\", \"variants\": {\"b\": {}}, \"mixes\": {\"default\": {\"of\": [\"b\"]}}}",
    )
    .unwrap();
    let found = load(root).unwrap_err();
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found
            .iter()
            .all(|problem| problem.code == "shape.unknown_key")
    );
}

#[test]
fn variants_and_mixes_have_their_documented_limits() {
    let list = |count: usize, entry: &dyn Fn(usize) -> String| {
        (0..count).map(entry).collect::<Vec<_>>().join(", ")
    };
    let lamp = |variants: usize, mixes: usize| {
        let copy = copy();
        std::fs::write(
            copy.path().join(LAMP),
            format!(
                "{{\"format\": \"tilewright.def/1\", \"type\": \"proto\", \"id\": \"lamp\", \
                 \"fields\": {{\"model\": \"lamp\", \"layer\": \"item\"}}, \
                 \"variants\": {{\"lit\": {{}}, \"broken\": {{}}, {}}}, \
                 \"mixes\": {{\"default\": {{\"of\": [\"lit\", {}]}}, {}}}}}",
                list(variants - 2, &|index| format!("\"v{index}\": {{}}")),
                list(variants - 2, &|index| format!(
                    "{{\"variant\": \"v{index}\", \"weight\": 65535}}"
                )),
                list(mixes - 1, &|index| format!(
                    "\"m{index}\": {{\"seed\": 4294967295, \"of\": [\"lit\"]}}"
                )),
            ),
        )
        .unwrap();
        load(copy.path())
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|problem| problem.message)
            .collect::<Vec<_>>()
    };
    assert_eq!(lamp(MAXIMUM_VARIANTS, MAXIMUM_MIXES), Vec::<String>::new());
    // No object of a document has more members than this, so the syntax
    // refuses one more variant first (section 3).
    assert_eq!(lamp(MAXIMUM_VARIANTS + 1, 2), ["invalid JSONC"]);
    assert_eq!(
        lamp(3, MAXIMUM_MIXES + 1),
        ["mixes must have 1 to 64 entries"]
    );
}

#[test]
fn a_variant_need_not_have_the_fields_an_object_must() {
    let copy = copy();
    // Every object must now have a name, which the variants do not give.
    edit(
        copy.path(),
        "profile/schema/object-fields.jsonc",
        "\"name\": {",
        "\"name\": {\"required\": true, ",
    );
    let found = load(copy.path()).unwrap_err();
    assert!(!found.is_empty());
    assert!(
        found
            .iter()
            .all(|problem| problem.code == "shape.missing_key"
                && problem.path.starts_with("planes/")),
        "{found:?}"
    );
}

/// A reference in a variant is one of its prototype's: it must resolve, and
/// the index has it.
#[test]
fn references_in_variants_are_checked_and_indexed() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/basic"),
        root,
    );
    let path = "defs/proto/chest.jsonc";
    let chest = "\"weight\": 12.5}";
    let variants = ", \"variants\": {\"plain\": {}, \"rich\": {\"loot\": \"chest_common\"}}, \
                    \"mixes\": {\"default\": {\"of\": [\"plain\", \"rich\"]}}";
    edit(root, path, chest, &format!("{chest}{variants}"));
    let (_, index) = crate::load_indexed_in(
        &SourceRoot::new(root),
        &LoadOptions::default(),
        &Overlay::new(),
    )
    .unwrap();
    let found: Vec<_> = index
        .from(Holder::Definition {
            kind: "proto",
            id: "chest",
        })
        .filter(|reference| reference.role() == Role::Field { field: "loot" })
        .map(|reference| reference.target())
        .collect();
    assert_eq!(
        found,
        [Target::Definition {
            kind: "loot",
            id: "chest_common"
        }]
    );
    edit(
        root,
        path,
        "\"loot\": \"chest_common\"",
        "\"loot\": \"nothing\"",
    );
    let found = load(root).unwrap_err();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].code, "ref.unresolved");
}
