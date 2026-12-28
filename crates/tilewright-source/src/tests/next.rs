// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! [`load_next`](crate::load_next) gives what a full load gives: the same
//! world, digest and files, or the same diagnostics, whatever the edits
//! and whatever the base.

use super::{copy_tree, fixture, workspace};
use crate::{
    Diagnostic, LoadOptions, Overlay, SourceRoot, World, load, load_edited_in, load_next,
    next::TAKEN,
};
use std::{collections::BTreeMap, fs, path::Path};
use tilewright_jsonc::Limits;

mod indexed;

/// A small deterministic generator (xorshift64), so a failure replays.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, bound: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(bound).unwrap()).unwrap()
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}

/// Loads `root` with `overlay` both ways and checks that the results are
/// equal. Returns the result and how many chunks came from `base`.
fn compare(
    root: &Path,
    options: &LoadOptions,
    base: &World,
    overlay: &Overlay,
) -> (Result<World, Vec<Diagnostic>>, usize) {
    let source = SourceRoot::new(root);
    TAKEN.set(0);
    let next = load_next(&source, options, base, overlay);
    let reused = TAKEN.get();
    TAKEN.set(0);
    let full = load_edited_in(&source, options, overlay);
    assert_eq!(TAKEN.get(), 0, "a full load takes nothing from a base");
    match (&next, &full) {
        (Ok(next), Ok(full)) => {
            assert_eq!(next.source_digest(), full.source_digest());
            assert_eq!(next.files(), full.files());
            assert_eq!(next.object_uids(), full.object_uids());
            assert_eq!(next, full);
        }
        (Err(next), Err(full)) => assert_eq!(next, full),
        _ => panic!(
            "load_next gave {:?}, a full load {:?}",
            next.as_ref().map(|_| "a world"),
            full.as_ref().map(|_| "a world")
        ),
    }
    (next, reused)
}

/// A copy of the basic fixture with `chunks` more chunks on a layer of its
/// own, each with `objects` objects, every one with a uid and some with an
/// inventory.
fn generated(chunks: usize, objects: usize) -> tempfile::TempDir {
    let directory = workspace();
    write_generated(directory.path(), chunks, objects);
    directory
}

pub(crate) fn write_generated(root: &Path, chunks: usize, objects: usize) {
    let layer = root.join("planes/overworld/layers/2");
    fs::create_dir_all(&layer).unwrap();
    let side = chunks.isqrt().max(1);
    for index in 0..chunks {
        let (cx, cy) = (index % side, index / side);
        let mut items = Vec::with_capacity(objects);
        for object in 0..objects {
            let (x, y) = (object % 32, (object / 32 + index) % 32);
            let count = object + 1;
            items.push(if object % 8 == 0 {
                format!(
                    r#"    {{"uid": "g{index}_{object}", "at": [{x}, {y}], "proto": "chest", "inventory": [{{"uid": "g{index}_{object}_coin", "proto": "coin", "fields": {{"count": {count}}}}}]}}"#
                )
            } else {
                format!(
                    r#"    {{"uid": "g{index}_{object}", "at": [{x}, {y}], "proto": "tree", "z": {object}}}"#
                )
            });
        }
        let rows: Vec<String> = (0..32)
            .map(|row| {
                let row: String = (0..32)
                    .map(|column| {
                        if (row + column + index) % 7 == 0 {
                            's'
                        } else {
                            'g'
                        }
                    })
                    .collect();
                format!("        \"{row}\"")
            })
            .collect();
        let text = format!(
            "{{\n  \"format\": \"tilewright.chunk/1\",\n  \"plane\": \"overworld\",\n  \"layer\": 2,\n  \"chunk\": [{cx}, {cy}],\n  \"terrain\": {{\n    \"floor\": {{\n      \"palette\": {{\"g\": \"grass\", \"s\": \"sand\"}},\n      \"rows\": [\n{}\n      ]\n    }},\n    \"height\": {{\"fill\": {}}}\n  }},\n  \"objects\": [\n{}\n  ]\n}}\n",
            rows.join(",\n"),
            index % 5,
            items.join(",\n")
        );
        fs::write(layer.join(format!("{cx}_{cy}.jsonc")), text).unwrap();
    }
}

/// Edits of one trial, on disk or in an overlay, with what they replaced
/// on disk so a trial that breaks the tree can be undone.
struct Edits<'a> {
    root: &'a Path,
    overlay: Overlay,
    /// The bytes on disk before this trial, by path; `None` for absent.
    before: BTreeMap<String, Option<Vec<u8>>>,
    fresh: &'a mut usize,
}

impl Edits<'_> {
    fn text(&self, path: &str) -> Option<String> {
        match self.overlay.get(path) {
            Some(text) => text.clone(),
            None => fs::read_to_string(self.root.join(path)).ok(),
        }
    }

    fn write(&mut self, random: &mut Random, path: &str, text: Option<String>) {
        if random.chance(40) {
            self.overlay.insert(path.to_owned(), text);
            return;
        }
        // An overlay entry for the path would hide the file on disk.
        self.overlay.remove(path);
        let file = self.root.join(path);
        self.before
            .entry(path.to_owned())
            .or_insert_with(|| fs::read(&file).ok());
        match text {
            Some(text) => {
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, text).unwrap();
            }
            None => {
                let _ = fs::remove_file(file);
            }
        }
    }

    fn fresh(&mut self) -> usize {
        *self.fresh += 1;
        *self.fresh
    }

    fn undo(self) {
        for (path, bytes) in self.before {
            let file = self.root.join(path);
            match bytes {
                Some(bytes) => fs::write(file, bytes).unwrap(),
                None => {
                    let _ = fs::remove_file(file);
                }
            }
        }
    }
}

/// `text`, a chunk document, with `object` as its first object.
fn with_object(text: &str, object: &str) -> String {
    if let Some(at) = text.find("\"objects\": [") {
        let (head, tail) = text.split_at(at + "\"objects\": [".len());
        let separator = if tail.trim_start().starts_with(']') {
            ""
        } else {
            ", "
        };
        format!("{head}{object}{separator}{tail}")
    } else {
        text.replacen(
            "\"format\": \"tilewright.chunk/1\"",
            &format!("\"format\": \"tilewright.chunk/1\", \"objects\": [{object}]"),
            1,
        )
    }
}

fn pick<'a>(random: &mut Random, items: &'a [String]) -> Option<&'a String> {
    (!items.is_empty()).then(|| &items[random.below(items.len())])
}

/// Makes one random edit of the tree that `base` was loaded from.
#[allow(clippy::too_many_lines)]
fn edit_once(random: &mut Random, edits: &mut Edits<'_>, base: &World, proto: &str) {
    let chunks: Vec<String> = base
        .planes()
        .values()
        .flat_map(|plane| plane.chunks.values().map(|chunk| chunk.path.clone()))
        .collect();
    let definitions: Vec<String> = base
        .files()
        .keys()
        .filter(|path| path.starts_with("defs/"))
        .cloned()
        .collect();
    let uids: Vec<String> = base.object_uids().keys().cloned().collect();
    let planes: Vec<String> = base.planes().keys().cloned().collect();
    let at = |random: &mut Random| format!("[{}, {}]", random.below(32), random.below(32));
    match random.below(16) {
        // A new object, with a uid no object has.
        0 | 1 => {
            let fresh = edits.fresh();
            let at = at(random);
            if let Some(path) = pick(random, &chunks)
                && let Some(text) = edits.text(path)
            {
                let object =
                    format!(r#"{{"uid": "fresh{fresh}", "at": {at}, "proto": "{proto}"}}"#);
                edits.write(random, path, Some(with_object(&text, &object)));
            }
        }
        // A new object without a uid, or a chunk only commented.
        2 | 3 => {
            let at = at(random);
            if let Some(path) = pick(random, &chunks)
                && let Some(text) = edits.text(path)
            {
                let text = if random.chance(50) {
                    with_object(&text, &format!(r#"{{"at": {at}, "proto": "{proto}"}}"#))
                } else {
                    format!("// edited\n{text}")
                };
                edits.write(random, path, Some(text));
            }
        }
        // A uid another object, maybe of the same chunk, already has.
        4 => {
            let at = at(random);
            if let (Some(path), Some(uid)) = (pick(random, &chunks), pick(random, &uids))
                && let Some(text) = edits.text(path)
            {
                let object = format!(r#"{{"uid": "{uid}", "at": {at}, "proto": "{proto}"}}"#);
                edits.write(random, path, Some(with_object(&text, &object)));
            }
        }
        // A reference to nothing.
        5 => {
            let at = at(random);
            if let Some(path) = pick(random, &chunks)
                && let Some(text) = edits.text(path)
            {
                let object = format!(r#"{{"at": {at}, "proto": "no_such_proto"}}"#);
                edits.write(random, path, Some(with_object(&text, &object)));
            }
        }
        // A new chunk, maybe on a new layer.
        6 => {
            let fresh = edits.fresh();
            if let Some(plane) = pick(random, &planes) {
                let layer = if random.chance(50) { 0 } else { 7 };
                let (cx, cy) = (random.below(40) + 3, random.below(40) + 3);
                let path = format!("planes/{plane}/layers/{layer}/{cx}_{cy}.jsonc");
                let at = at(random);
                let text = format!(
                    r#"{{"format": "tilewright.chunk/1", "plane": "{plane}", "layer": {layer}, "chunk": [{cx}, {cy}], "objects": [{{"uid": "fresh{fresh}", "at": {at}, "proto": "{proto}"}}]}}"#
                );
                edits.write(random, &path, Some(text));
            }
        }
        // A chunk removed.
        7 => {
            if let Some(path) = pick(random, &chunks) {
                edits.write(random, &path.clone(), None);
            }
        }
        // The profile's bytes changed, but not what they say.
        8 => {
            let path = "profile/profile.jsonc";
            if let Some(text) = edits.text(path) {
                edits.write(random, path, Some(format!("// edited\n{text}")));
            }
        }
        // A definition changed, added or removed.
        9 => {
            if let Some(path) = pick(random, &definitions)
                && let Some(text) = edits.text(path)
            {
                let path = path.clone();
                match random.below(3) {
                    0 => edits.write(random, &path, Some(format!("// edited\n{text}"))),
                    1 => edits.write(random, &path, None),
                    _ => {
                        let fresh = edits.fresh();
                        let (directory, name) = path.rsplit_once('/').unwrap();
                        let id = name.strip_suffix(".jsonc").unwrap();
                        let text = text.replacen(
                            &format!("\"id\": \"{id}\""),
                            &format!("\"id\": \"new{fresh}\""),
                            1,
                        );
                        edits.write(random, &format!("{directory}/new{fresh}.jsonc"), Some(text));
                    }
                }
            }
        }
        // A plane's document changed.
        10 => {
            if let Some(plane) = pick(random, &planes) {
                let path = format!("planes/{plane}/plane.jsonc");
                if let Some(text) = edits.text(&path) {
                    edits.write(random, &path, Some(format!("// edited\n{text}")));
                }
            }
        }
        // A chunk that is not JSONC.
        11 => {
            if let Some(path) = pick(random, &chunks)
                && let Some(text) = edits.text(path)
            {
                edits.write(random, &path.clone(), Some(format!("{text}{{")));
            }
        }
        // A chunk written again with the same bytes.
        12 => {
            if let Some(path) = pick(random, &chunks)
                && let Some(text) = edits.text(path)
            {
                edits.write(random, &path.clone(), Some(text));
            }
        }
        // A file the layout does not allow.
        13 => {
            if let Some(plane) = pick(random, &planes) {
                let path = format!("planes/{plane}/layers/0/notes.txt");
                edits.write(random, &path, Some("notes".to_owned()));
            }
        }
        // A chunk moved to where the path says another one is.
        14 => {
            if let (Some(from), Some(plane)) = (pick(random, &chunks), pick(random, &planes))
                && let Some(text) = edits.text(from)
            {
                let (cx, cy) = (random.below(40) + 3, random.below(40) + 3);
                let to = format!("planes/{plane}/layers/0/{cx}_{cy}.jsonc");
                edits.write(random, &from.clone(), None);
                edits.write(random, &to, Some(text));
            }
        }
        // Nothing at all.
        _ => {}
    }
}

/// Runs `trials` random trials on the tree at `root`. Each makes one to
/// three edits and compares the two loads; a trial whose tree loads makes
/// its world the next base, and one whose tree does not is undone.
/// Returns the chunks reused in all, and how many trials were refused
/// although chunks were reused.
fn trials(root: &Path, (seed, cap): (u64, usize), trials: usize) -> (usize, usize) {
    let options = LoadOptions {
        maximum_diagnostics: cap,
        ..LoadOptions::default()
    };
    let mut base = load(root).expect("the tree loads");
    let proto = if base
        .definitions()
        .contains_key(&("proto".to_owned(), "tree".to_owned()))
    {
        "tree"
    } else {
        "bush"
    };
    let mut random = Random(seed);
    let mut fresh = 0;
    let mut reused_in_all = 0;
    let mut refusals = 0;
    for _ in 0..trials {
        let mut edits = Edits {
            root,
            overlay: Overlay::new(),
            before: BTreeMap::new(),
            fresh: &mut fresh,
        };
        for _ in 0..=random.below(3) {
            edit_once(&mut random, &mut edits, &base, proto);
        }
        let (result, reused) = compare(root, &options, &base, &edits.overlay);
        reused_in_all += reused;
        // A world from an overlay is a base that differs from the disk,
        // which is as good a base as any.
        if let Ok(world) = result {
            base = world;
        } else {
            refusals += usize::from(reused > 0);
            edits.undo();
        }
    }
    (reused_in_all, refusals)
}

#[test]
fn the_next_revision_is_what_a_full_load_gives_on_the_fixtures() {
    // Under small diagnostic caps too, where a load stops reading early.
    let default = LoadOptions::default().maximum_diagnostics;
    for (name, seed, cap) in [
        ("basic", 1, default),
        ("terrain", 2, default),
        ("basic", 4, 1),
        ("terrain", 5, 1),
        ("basic", 6, 3),
        ("terrain", 7, 3),
        ("variants", 8, default),
        ("variants", 9, 3),
    ] {
        let directory = tempfile::tempdir().unwrap();
        copy_tree(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures")
                .join(name),
            directory.path(),
        );
        let (reused, refusals) = trials(directory.path(), (seed, cap), 150);
        assert!(reused > 0, "{name}: no chunk was ever reused");
        assert!(refusals > 0, "{name}: no refusal reused a chunk");
    }
}

#[test]
fn the_next_revision_is_what_a_full_load_gives_on_a_generated_world() {
    let directory = generated(120, 12);
    let (reused, refusals) = trials(
        directory.path(),
        (3, LoadOptions::default().maximum_diagnostics),
        120,
    );
    assert!(reused > 1_000, "only {reused} chunks were reused");
    assert!(refusals > 5, "only {refusals} refusals reused chunks");
}

/// The basic fixture loaded, with its copy.
fn loaded() -> (tempfile::TempDir, World) {
    let directory = workspace();
    let world = load(directory.path()).unwrap();
    (directory, world)
}

const VAULT: &str = "planes/vault/layers/0/0_0.jsonc";
const CHUNK: &str = "planes/overworld/layers/0/0_0.jsonc";

#[test]
fn an_unchanged_tree_reuses_every_chunk() {
    let (directory, base) = loaded();
    let (result, reused) = compare(
        directory.path(),
        &LoadOptions::default(),
        &base,
        &Overlay::new(),
    );
    assert_eq!(result.unwrap(), base);
    assert_eq!(reused, 5);
}

#[test]
fn a_changed_chunk_alone_is_parsed() {
    let (directory, base) = loaded();
    let text = fs::read_to_string(directory.path().join(CHUNK)).unwrap();
    let overlay = Overlay::from([(
        CHUNK.to_owned(),
        Some(with_object(
            &text,
            r#"{"uid": "new.tree", "at": [1, 1], "proto": "tree"}"#,
        )),
    )]);
    let (result, reused) = compare(directory.path(), &LoadOptions::default(), &base, &overlay);
    let world = result.unwrap();
    assert_eq!(reused, 4);
    assert!(world.object("new.tree").is_some());
    assert_ne!(world.source_digest(), base.source_digest());
}

#[test]
fn a_duplicate_uid_in_an_unchanged_chunk_read_later_is_reported_there() {
    // The overworld's chunks are read before the vault's, so a full load
    // reports the vault chest's uid, now also in the overworld, in the
    // vault's chunk, which did not change.
    let (directory, base) = loaded();
    let text = fs::read_to_string(directory.path().join(CHUNK)).unwrap();
    let overlay = Overlay::from([(
        CHUNK.to_owned(),
        Some(with_object(
            &text,
            r#"{"uid": "vault.chest", "at": [1, 1], "proto": "tree"}"#,
        )),
    )]);
    let (result, reused) = compare(directory.path(), &LoadOptions::default(), &base, &overlay);
    let problems = result.unwrap_err();
    assert!(
        problems
            .iter()
            .any(|problem| problem.code == "ref.duplicate" && problem.path == VAULT),
        "{problems:#?}"
    );
    // The other four chunks were taken before the duplicate was found;
    // then the tree was loaded again without a base.
    assert_eq!(reused, 4);
}

#[test]
fn a_duplicate_uid_in_a_changed_chunk_read_later_is_reported_there() {
    let (directory, base) = loaded();
    let text = fs::read_to_string(directory.path().join(VAULT)).unwrap();
    let overlay = Overlay::from([(
        VAULT.to_owned(),
        Some(with_object(
            &text,
            r#"{"uid": "ruin.north_wall", "at": [2, 2], "proto": "tree"}"#,
        )),
    )]);
    let (result, _) = compare(directory.path(), &LoadOptions::default(), &base, &overlay);
    let problems = result.unwrap_err();
    assert!(
        problems
            .iter()
            .any(|problem| problem.code == "ref.duplicate" && problem.path == VAULT),
        "{problems:#?}"
    );
}

#[test]
fn a_dangling_reference_is_refused_as_a_full_load_refuses_it() {
    let (directory, base) = loaded();
    let text = fs::read_to_string(directory.path().join(VAULT)).unwrap();
    let overlay = Overlay::from([(
        VAULT.to_owned(),
        Some(with_object(
            &text,
            r#"{"at": [2, 2], "proto": "no_such_proto"}"#,
        )),
    )]);
    let (result, _) = compare(directory.path(), &LoadOptions::default(), &base, &overlay);
    let problems = result.unwrap_err();
    assert!(
        problems
            .iter()
            .any(|problem| problem.code == "ref.unresolved" && problem.path == VAULT),
        "{problems:#?}"
    );
    // Removing what an unchanged chunk names is found in that chunk, as
    // nothing is taken from the base once a definition changes.
    let overlay = Overlay::from([("defs/proto/coin.jsonc".to_owned(), None)]);
    let (result, reused) = compare(directory.path(), &LoadOptions::default(), &base, &overlay);
    let problems = result.unwrap_err();
    assert!(
        problems
            .iter()
            .any(|problem| problem.code == "ref.unresolved" && problem.path == CHUNK),
        "{problems:#?}"
    );
    assert_eq!(reused, 0);
}

#[test]
fn a_changed_profile_definition_or_plane_document_parses_everything() {
    let (directory, base) = loaded();
    for path in [
        "world.jsonc",
        "profile/profile.jsonc",
        "profile/schema/proto.jsonc",
        "defs/proto/tree.jsonc",
        "planes/overworld/zones.jsonc",
        "planes/overworld/anchors.jsonc",
        "planes/overworld/stairwells.jsonc",
        "planes/vault/plane.jsonc",
        "defs/loot/chest_common.jsonc",
        "defs/recipe/chest.jsonc",
    ] {
        let text = fs::read_to_string(directory.path().join(path)).unwrap();
        let overlay = Overlay::from([(path.to_owned(), Some(format!("// edited\n{text}")))]);
        let (result, reused) = compare(directory.path(), &LoadOptions::default(), &base, &overlay);
        assert!(result.is_ok(), "{path}");
        assert_eq!(reused, 0, "{path}");
    }
    // A new definition is a file the base did not read.
    let overlay = Overlay::from([(
        "defs/proto/shrub.jsonc".to_owned(),
        Some(r#"{"format": "tilewright.def/1", "type": "proto", "id": "shrub", "fields": {"face": "shrub.png", "layer": "item"}}"#.to_owned()),
    )]);
    let (result, reused) = compare(directory.path(), &LoadOptions::default(), &base, &overlay);
    assert!(result.is_ok());
    assert_eq!(reused, 0);
    // The transitions document, which the terrain fixture's profile names.
    let terrain = tempfile::tempdir().unwrap();
    copy_tree(&fixture().join("../terrain"), terrain.path());
    let base = load(terrain.path()).unwrap();
    let path = "profile/transitions.jsonc";
    let text = fs::read_to_string(terrain.path().join(path)).unwrap();
    let overlay = Overlay::from([(path.to_owned(), Some(format!("// edited\n{text}")))]);
    let (result, reused) = compare(terrain.path(), &LoadOptions::default(), &base, &overlay);
    assert!(result.is_ok());
    assert_eq!(reused, 0);
    let (_, reused) = compare(
        terrain.path(),
        &LoadOptions::default(),
        &base,
        &Overlay::new(),
    );
    assert!(
        reused > 0,
        "the terrain fixture's chunks are taken when nothing changed"
    );
}

#[test]
fn a_base_loaded_under_other_limits_gives_nothing() {
    let directory = workspace();
    let tighter = LoadOptions {
        limits: Limits {
            max_values: 100_000,
            ..Limits::default()
        },
        ..LoadOptions::default()
    };
    let source = SourceRoot::new(directory.path());
    let base = load_edited_in(&source, &tighter, &Overlay::new()).unwrap();
    let (result, reused) = compare(
        directory.path(),
        &LoadOptions::default(),
        &base,
        &Overlay::new(),
    );
    assert_eq!(
        result.unwrap(),
        base,
        "worlds are equal whatever their limits"
    );
    assert_eq!(reused, 0);
    // A chunk that fits the base's limits but not the next load's is
    // refused, as a full load refuses it.
    let base = load(directory.path()).unwrap();
    let small = LoadOptions {
        limits: Limits {
            max_input_bytes: 1_000,
            ..Limits::default()
        },
        ..LoadOptions::default()
    };
    let (result, reused) = compare(directory.path(), &small, &base, &Overlay::new());
    assert!(result.is_err());
    assert_eq!(reused, 0);
}

#[test]
fn a_base_of_another_tree_is_only_a_hint() {
    let (directory, _) = loaded();
    let other = generated(20, 4);
    let base = load(other.path()).unwrap();
    let (result, reused) = compare(
        directory.path(),
        &LoadOptions::default(),
        &base,
        &Overlay::new(),
    );
    // Its files that are not chunks are the fixture's, so the fixture's
    // chunks, which it holds too, are taken; its own are not in the tree.
    assert_eq!(result.unwrap().planes()["overworld"].chunks.len(), 4);
    assert_eq!(reused, 5);
    // The same tree elsewhere, with one chunk changed on disk.
    let copy = tempfile::tempdir().unwrap();
    copy_tree(other.path(), copy.path());
    let path = "planes/overworld/layers/2/1_1.jsonc";
    let text = fs::read_to_string(copy.path().join(path)).unwrap();
    fs::write(copy.path().join(path), format!("// edited\n{text}")).unwrap();
    let (result, reused) = compare(copy.path(), &LoadOptions::default(), &base, &Overlay::new());
    assert!(result.is_ok());
    assert_eq!(
        reused,
        base.files()
            .keys()
            .filter(|path| path.contains("/layers/"))
            .count()
            - 1
    );
}

/// The generated world of the benchmark, in the scratch directory
/// `TILEWRIGHT_BENCH_DIR` names, or a temporary one.
fn bench_root() -> tempfile::TempDir {
    let directory = std::env::var_os("TILEWRIGHT_BENCH_DIR").map_or_else(
        || tempfile::tempdir().unwrap(),
        |scratch| tempfile::tempdir_in(scratch).unwrap(),
    );
    copy_tree(&fixture(), directory.path());
    write_generated(directory.path(), 8_100, 32);
    directory
}

/// The benchmark of the next revision: a world of about 8,000 chunks of
/// 32 objects each, one chunk edited. Run it in release:
/// `cargo test --release -p tilewright-source -- --ignored --nocapture large_world`.
#[test]
#[ignore = "a benchmark; run in release with --ignored --nocapture"]
fn large_world_next_revision() {
    use std::time::{Duration, Instant};
    let directory = bench_root();
    let root = directory.path();
    let options = LoadOptions::default();
    let source = SourceRoot::new(root);
    let base = load_edited_in(&source, &options, &Overlay::new()).unwrap();
    let chunks: usize = base.planes().values().map(|plane| plane.chunks.len()).sum();
    let bytes: u64 = base.files().values().map(crate::SourceFile::length).sum();
    let path = "planes/overworld/layers/2/10_10.jsonc";
    let text = fs::read_to_string(root.join(path)).unwrap();
    let edited = with_object(
        &text,
        r#"{"uid": "bench.tree", "at": [5, 5], "proto": "tree"}"#,
    );
    let overlay = Overlay::from([(path.to_owned(), Some(edited))]);
    let time = |run: &dyn Fn() -> World| {
        let mut best = Duration::MAX;
        for _ in 0..5 {
            let started = Instant::now();
            let world = run();
            best = best.min(started.elapsed());
            assert!(world.object("bench.tree").is_some() || world == base);
        }
        best
    };
    let full_open = time(&|| load_edited_in(&source, &options, &Overlay::new()).unwrap());
    let full = time(&|| load_edited_in(&source, &options, &overlay).unwrap());
    let next = time(&|| load_next(&source, &options, &base, &overlay).unwrap());
    let unchanged = time(&|| load_next(&source, &options, &base, &Overlay::new()).unwrap());
    println!(
        "large world: {chunks} chunks, {} kB; full load {full_open:.1?}; one chunk edited: full load {full:.1?}, load_next {next:.1?}; nothing edited: load_next {unchanged:.1?}",
        bytes / 1_000
    );
}
