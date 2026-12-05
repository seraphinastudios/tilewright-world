// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! [`load_indexed_next`](crate::load_indexed_next) gives what a full
//! indexed load gives: the same world and index, or the same diagnostics,
//! whatever the edits and whatever the base and its index.

use super::{CHUNK, Edits, Random, VAULT, bench_root, edit_once, generated, loaded, with_object};
use crate::{
    Diagnostic, LoadOptions, Overlay, ReferenceIndex, SourceRoot, World,
    index::{COPIED, RECORDED, TEST_MAXIMUM_COUNT},
    load, load_indexed_in, load_indexed_next,
    next::TAKEN,
    tests::{copy_tree, fixture, workspace},
};
use std::{collections::BTreeMap, fs, path::Path};
use tilewright_jsonc::Limits;

type Indexed = Result<(World, ReferenceIndex), Vec<Diagnostic>>;

/// What one indexed next load took from its base: chunks taken, and
/// references copied and recorded.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Counts {
    taken: usize,
    copied: usize,
    recorded: usize,
}

fn counted(load: impl FnOnce() -> Indexed) -> (Indexed, Counts) {
    TAKEN.set(0);
    COPIED.set(0);
    RECORDED.set(0);
    let result = load();
    let counts = Counts {
        taken: TAKEN.get(),
        copied: COPIED.get(),
        recorded: RECORDED.get(),
    };
    (result, counts)
}

/// Loads `root` with `overlay` both ways and checks that the results are
/// equal, the index included. Returns the result and what it took.
fn compare(
    root: &Path,
    options: &LoadOptions,
    base: (&World, &ReferenceIndex),
    overlay: &Overlay,
) -> (Indexed, Counts) {
    let source = SourceRoot::new(root);
    let (next, counts) = counted(|| load_indexed_next(&source, options, base, overlay));
    let (full, full_counts) = counted(|| load_indexed_in(&source, options, overlay));
    assert_eq!(full_counts.taken, 0, "a full load takes nothing");
    assert_eq!(full_counts.copied, 0, "a full load copies nothing");
    match (&next, &full) {
        (Ok((next_world, next_index)), Ok((full_world, full_index))) => {
            assert_eq!(next_world.source_digest(), full_world.source_digest());
            assert_eq!(next_world, full_world);
            assert_eq!(next_index, full_index);
            // Equal as the caller sees them too, reference by reference.
            assert_eq!(format!("{next_index:?}"), format!("{full_index:?}"));
            assert_eq!(next_index.source_digest(), next_world.source_digest());
            assert_eq!(full_index.source_digest(), full_world.source_digest());
            // Every reference is recorded or copied, never both.
            assert_eq!(counts.copied + counts.recorded, full_counts.recorded);
        }
        (Err(next), Err(full)) => assert_eq!(next, full),
        _ => panic!(
            "load_indexed_next gave {:?}, a full indexed load {:?}",
            next.as_ref().map(|_| "a world"),
            full.as_ref().map(|_| "a world")
        ),
    }
    (next, counts)
}

fn indexed(root: &Path) -> (World, ReferenceIndex) {
    load_indexed_in(
        &SourceRoot::new(root),
        &LoadOptions::default(),
        &Overlay::new(),
    )
    .unwrap()
}

/// As the parent's trials, with indexed loads: returns the chunks taken
/// and the references copied in all, and how many trials were refused
/// although chunks were taken.
fn trials(root: &Path, (seed, cap): (u64, usize), trials: usize) -> (usize, usize, usize) {
    let options = LoadOptions {
        maximum_diagnostics: cap,
        ..LoadOptions::default()
    };
    let (mut base, mut base_index) = indexed(root);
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
    let (mut taken, mut copied, mut refusals) = (0, 0, 0);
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
        let (result, counts) = compare(root, &options, (&base, &base_index), &edits.overlay);
        taken += counts.taken;
        copied += counts.copied;
        if let Ok((world, index)) = result {
            (base, base_index) = (world, index);
        } else {
            refusals += usize::from(counts.taken > 0);
            edits.undo();
        }
    }
    (taken, copied, refusals)
}

#[test]
fn the_indexed_next_revision_is_what_a_full_indexed_load_gives_on_the_fixtures() {
    let default = LoadOptions::default().maximum_diagnostics;
    for (name, seed, cap) in [
        ("basic", 11, default),
        ("terrain", 12, default),
        ("basic", 14, 1),
        ("terrain", 15, 3),
    ] {
        let directory = tempfile::tempdir().unwrap();
        copy_tree(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures")
                .join(name),
            directory.path(),
        );
        let (taken, copied, refusals) = trials(directory.path(), (seed, cap), 120);
        assert!(taken > 0, "{name}: no chunk was ever taken");
        assert!(copied > 0, "{name}: no reference was ever copied");
        assert!(refusals > 0, "{name}: no refusal took a chunk");
    }
}

#[test]
fn the_indexed_next_revision_is_what_a_full_indexed_load_gives_on_a_generated_world() {
    let directory = generated(60, 8);
    let (taken, copied, refusals) = trials(
        directory.path(),
        (13, LoadOptions::default().maximum_diagnostics),
        80,
    );
    assert!(taken > 500, "only {taken} chunks were taken");
    assert!(copied > 10_000, "only {copied} references were copied");
    assert!(refusals > 3, "only {refusals} refusals took chunks");
}

/// The basic fixture loaded with its index, with its copy.
fn loaded_indexed() -> (tempfile::TempDir, World, ReferenceIndex) {
    let (directory, _) = loaded();
    let (world, index) = indexed(directory.path());
    (directory, world, index)
}

#[test]
fn an_unchanged_tree_copies_every_chunks_references() {
    let (directory, base, index) = loaded_indexed();
    let (result, counts) = compare(
        directory.path(),
        &LoadOptions::default(),
        (&base, &index),
        &Overlay::new(),
    );
    let (world, found) = result.unwrap();
    assert_eq!((world, found), (base, index.clone()));
    assert_eq!(counts.taken, 5);
    // Every reference a chunk or its objects hold is copied; the rest,
    // those of the files that are not chunks, are recorded.
    let of_chunks = index
        .iter()
        .filter(|reference| {
            matches!(
                reference.holder(),
                crate::index::Holder::Chunk { .. } | crate::index::Holder::Object { .. }
            )
        })
        .count();
    assert!(of_chunks > 0);
    assert_eq!(counts.copied, of_chunks);
    assert_eq!(counts.recorded, index.len() - of_chunks);
}

#[test]
fn a_changed_chunk_alone_is_recorded_again() {
    let (directory, base, index) = loaded_indexed();
    let text = fs::read_to_string(directory.path().join(CHUNK)).unwrap();
    let overlay = Overlay::from([(
        CHUNK.to_owned(),
        Some(with_object(
            &text,
            r#"{"uid": "new.tree", "at": [1, 1], "proto": "tree"}"#,
        )),
    )]);
    let (result, counts) = compare(
        directory.path(),
        &LoadOptions::default(),
        (&base, &index),
        &overlay,
    );
    let (world, found) = result.unwrap();
    assert_eq!(counts.taken, 4);
    assert!(counts.copied > 0);
    assert!(world.object("new.tree").is_some());
    assert_ne!(found, index);
    // The changed chunk's spans moved, and the index says so.
    assert!(found.iter().any(|reference| reference.file() == CHUNK
        && !index.iter().any(|old| old.file() == CHUNK
            && old.span() == reference.span()
            && old.target() == reference.target())));
}

#[test]
fn an_added_or_removed_chunk_is_indexed_as_a_full_load_indexes_it() {
    let (directory, base, index) = loaded_indexed();
    let added = "planes/overworld/layers/0/5_5.jsonc";
    let overlay = Overlay::from([(
        added.to_owned(),
        Some(
            r#"{"format": "tilewright.chunk/1", "plane": "overworld", "layer": 0, "chunk": [5, 5], "objects": [{"uid": "added.tree", "at": [3, 3], "proto": "tree"}]}"#
                .to_owned(),
        ),
    )]);
    let (result, counts) = compare(
        directory.path(),
        &LoadOptions::default(),
        (&base, &index),
        &overlay,
    );
    let (_, found) = result.unwrap();
    assert_eq!(counts.taken, 5);
    assert!(found.iter().any(|reference| reference.file() == added));
    let overlay = Overlay::from([(VAULT.to_owned(), None)]);
    let (result, counts) = compare(
        directory.path(),
        &LoadOptions::default(),
        (&base, &index),
        &overlay,
    );
    let (_, found) = result.unwrap();
    assert_eq!(counts.taken, 4);
    assert!(!found.iter().any(|reference| reference.file() == VAULT));
}

#[test]
fn a_changed_definition_or_plane_document_takes_nothing() {
    let (directory, base, index) = loaded_indexed();
    for path in [
        "profile/profile.jsonc",
        "defs/proto/tree.jsonc",
        "planes/overworld/zones.jsonc",
        "planes/vault/plane.jsonc",
    ] {
        let text = fs::read_to_string(directory.path().join(path)).unwrap();
        let overlay = Overlay::from([(path.to_owned(), Some(format!("// edited\n{text}")))]);
        let (result, counts) = compare(
            directory.path(),
            &LoadOptions::default(),
            (&base, &index),
            &overlay,
        );
        assert!(result.is_ok(), "{path}");
        assert_eq!((counts.taken, counts.copied), (0, 0), "{path}");
    }
}

#[test]
fn a_base_loaded_under_other_limits_takes_nothing() {
    let (directory, _) = loaded();
    let source = SourceRoot::new(directory.path());
    let tighter = LoadOptions {
        limits: Limits {
            max_values: 100_000,
            ..Limits::default()
        },
        ..LoadOptions::default()
    };
    let base = load_indexed_in(&source, &tighter, &Overlay::new()).unwrap();
    let (result, counts) = compare(
        directory.path(),
        &LoadOptions::default(),
        (&base.0, &base.1),
        &Overlay::new(),
    );
    assert!(result.is_ok());
    assert_eq!((counts.taken, counts.copied), (0, 0));
    // A chunk that fits the base's limits but not the next load's is
    // refused, as a full indexed load refuses it. Only a chunk holds more
    // than 500 values, so taking it unparsed would load.
    let (base, index) = indexed(directory.path());
    let small = LoadOptions {
        limits: Limits {
            max_values: 500,
            ..Limits::default()
        },
        ..LoadOptions::default()
    };
    let (result, counts) = compare(directory.path(), &small, (&base, &index), &Overlay::new());
    assert!(result.is_err());
    assert_eq!((counts.taken, counts.copied), (0, 0));
}

#[test]
fn a_uid_collision_is_reported_as_a_full_indexed_load_reports_it() {
    let (directory, base, index) = loaded_indexed();
    let text = fs::read_to_string(directory.path().join(CHUNK)).unwrap();
    let overlay = Overlay::from([(
        CHUNK.to_owned(),
        Some(with_object(
            &text,
            r#"{"uid": "vault.chest", "at": [1, 1], "proto": "tree"}"#,
        )),
    )]);
    let (result, counts) = compare(
        directory.path(),
        &LoadOptions::default(),
        (&base, &index),
        &overlay,
    );
    let problems = result.unwrap_err();
    assert!(
        problems
            .iter()
            .any(|problem| problem.code == "ref.duplicate" && problem.path == VAULT),
        "{problems:#?}"
    );
    // Four chunks were taken before the duplicate was found; then the tree
    // was loaded again, still recording, without a base.
    assert_eq!(counts.taken, 4);
}

#[test]
fn a_broken_edit_gives_the_diagnostics_of_a_full_indexed_load() {
    let (directory, base, index) = loaded_indexed();
    let text = fs::read_to_string(directory.path().join(VAULT)).unwrap();
    for overlay in [
        Overlay::from([(
            VAULT.to_owned(),
            Some(with_object(
                &text,
                r#"{"at": [2, 2], "proto": "no_such_proto"}"#,
            )),
        )]),
        Overlay::from([(VAULT.to_owned(), Some(format!("{text}{{")))]),
        Overlay::from([("defs/proto/coin.jsonc".to_owned(), None)]),
    ] {
        let (result, _) = compare(
            directory.path(),
            &LoadOptions::default(),
            (&base, &index),
            &overlay,
        );
        assert!(result.is_err());
    }
}

#[test]
fn an_index_not_loaded_with_the_base_takes_nothing() {
    let (directory, base, index) = loaded_indexed();
    // The index of another revision: the base world after an edit, with
    // the index from before it.
    let text = fs::read_to_string(directory.path().join(CHUNK)).unwrap();
    fs::write(
        directory.path().join(CHUNK),
        with_object(
            &text,
            r#"{"uid": "edited.tree", "at": [1, 1], "proto": "tree"}"#,
        ),
    )
    .unwrap();
    let (edited, edited_index) = indexed(directory.path());
    let other = generated(10, 4);
    let (_, other_index) = indexed(other.path());
    for (world, stale) in [
        (&edited, &index),
        (&base, &edited_index),
        (&edited, &other_index),
        (&edited, &ReferenceIndex::default()),
    ] {
        let (result, counts) = compare(
            directory.path(),
            &LoadOptions::default(),
            (world, stale),
            &Overlay::new(),
        );
        let (world, found) = result.unwrap();
        assert_eq!((world, found), (edited.clone(), edited_index.clone()));
        assert_eq!((counts.taken, counts.copied), (0, 0));
    }
    // The world's own index takes every chunk.
    let (_, counts) = compare(
        directory.path(),
        &LoadOptions::default(),
        (&edited, &edited_index),
        &Overlay::new(),
    );
    assert_eq!(counts.taken, 5);
}

#[test]
fn indexes_of_the_same_references_are_equal_whatever_their_trees() {
    let (directory, base, index) = loaded_indexed();
    // A comment at the end of a chunk moves no span.
    let text = fs::read_to_string(directory.path().join(CHUNK)).unwrap();
    fs::write(directory.path().join(CHUNK), format!("{text}// a note\n")).unwrap();
    let (world, found) = indexed(directory.path());
    assert_ne!(world.source_digest(), base.source_digest());
    assert_eq!(found, index);
}

#[test]
fn copied_references_count_against_the_index_maximum() {
    let (directory, base, index) = loaded_indexed();
    let root = SourceRoot::new(directory.path());
    let needed = u32::try_from(index.len()).unwrap();
    for (maximum, fits) in [(needed, true), (needed - 1, false)] {
        TEST_MAXIMUM_COUNT.set(Some(maximum));
        let (next, counts) = counted(|| {
            load_indexed_next(
                &root,
                &LoadOptions::default(),
                (&base, &index),
                &Overlay::new(),
            )
        });
        let full = load_indexed_in(&root, &LoadOptions::default(), &Overlay::new());
        TEST_MAXIMUM_COUNT.set(None);
        assert_eq!(counts.taken, 5);
        match (next, full) {
            (Ok(next), Ok(full)) => {
                assert!(fits);
                assert_eq!(next, full);
            }
            (Err(next), Err(full)) => {
                assert!(!fits);
                assert_eq!(next, full);
            }
            (next, full) => panic!("{maximum}: {:?} against {:?}", next.is_ok(), full.is_ok()),
        }
    }
}

/// The benchmark of the indexed next revision on the world of
/// [`large_world_next_revision`](super::large_world_next_revision). Run it
/// in release:
/// `cargo test --release -p tilewright-source -- --ignored --nocapture large_world`.
#[test]
#[ignore = "a benchmark; run in release with --ignored --nocapture"]
fn large_world_indexed_next_revision() {
    use std::time::{Duration, Instant};
    let directory = bench_root();
    let root = directory.path();
    let options = LoadOptions::default();
    let source = SourceRoot::new(root);
    let (base, base_index) = load_indexed_in(&source, &options, &Overlay::new()).unwrap();
    let chunks: usize = base.planes().values().map(|plane| plane.chunks.len()).sum();
    let bytes: u64 = base.files().values().map(crate::SourceFile::length).sum();
    let path = "planes/overworld/layers/2/10_10.jsonc";
    let text = fs::read_to_string(root.join(path)).unwrap();
    let edited = with_object(
        &text,
        r#"{"uid": "bench.tree", "at": [5, 5], "proto": "tree"}"#,
    );
    let overlay = Overlay::from([(path.to_owned(), Some(edited))]);
    let (expected, expected_index) = load_indexed_in(&source, &options, &overlay).unwrap();
    let time = |run: &dyn Fn() -> (World, ReferenceIndex)| {
        let mut best = Duration::MAX;
        for _ in 0..5 {
            let started = Instant::now();
            let loaded = run();
            best = best.min(started.elapsed());
            assert!(
                loaded == (expected.clone(), expected_index.clone())
                    || loaded == (base.clone(), base_index.clone())
            );
        }
        best
    };
    let full = time(&|| load_indexed_in(&source, &options, &overlay).unwrap());
    let next =
        time(&|| load_indexed_next(&source, &options, (&base, &base_index), &overlay).unwrap());
    let unchanged = time(&|| {
        load_indexed_next(&source, &options, (&base, &base_index), &Overlay::new()).unwrap()
    });
    let plain_next = {
        let mut best = Duration::MAX;
        for _ in 0..5 {
            let started = Instant::now();
            let world = crate::load_next(&source, &options, &base, &overlay).unwrap();
            best = best.min(started.elapsed());
            assert_eq!(world, expected);
        }
        best
    };
    println!(
        "large world: {chunks} chunks, {} kB, {} references; one chunk edited: load_indexed_in {full:.1?}, load_indexed_next {next:.1?} (load_next {plain_next:.1?}); nothing edited: load_indexed_next {unchanged:.1?}",
        bytes / 1_000,
        base_index.len()
    );
    assert!(next < full, "the indexed next load is not faster");
}

/// An indexed load's index carries its world's source digest.
#[test]
fn an_indexed_load_names_its_worlds_digest() {
    let directory = workspace();
    let (world, index) = indexed(directory.path());
    assert_eq!(index.source_digest(), world.source_digest());
    let other = load(&fixture()).unwrap();
    assert_eq!(other.source_digest(), world.source_digest());
}
