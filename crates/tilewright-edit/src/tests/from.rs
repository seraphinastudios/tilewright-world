// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! [`plan_from`](crate::plan_from) plans as [`plan_in`](crate::plan_in)
//! does, whatever its base.

use super::{CHUNK, copy, fixture, publish, read, transaction};
use crate::{
    Budgets, Options, Plan, Refusal, Transaction, plan_from_within_detailed,
    plan_in_within_detailed,
};
use std::{fs, path::Path};
use tilewright_source::{SourceRoot, World};

const VAULT: &str = "planes/vault/layers/0/0_0.jsonc";

/// Plans `transaction` on `root` both ways and checks that the plans, or
/// the refusals, are the same.
fn compare(root: &Path, base: &World, transaction: &Transaction) -> Result<Plan, Refusal> {
    let source = SourceRoot::new(root);
    let options = Options::default();
    let from = plan_from_within_detailed(&source, base, transaction, &options, Budgets::default());
    let full = plan_in_within_detailed(&source, transaction, &options, Budgets::default());
    match (&from, &full) {
        (Ok(from), Ok(full)) => {
            assert_eq!(from.world(), full.world());
            assert_eq!(from.world().source_digest(), full.world().source_digest());
            assert_eq!(from.world().files(), full.world().files());
            assert_eq!(from.files(), full.files());
            assert_eq!(from.sealed(), full.sealed());
            assert_eq!(from.inverse(), full.inverse());
            assert_eq!(from.check_undo_detailed(), full.check_undo_detailed());
        }
        (Err(from), Err(full)) => assert_eq!(from, full),
        _ => panic!(
            "plan_from gave {:?}, plan_in {:?}",
            from.as_ref().map(|_| "a plan"),
            full.as_ref().map(|_| "a plan")
        ),
    }
    from
}

/// Every transaction of `fixtures/transactions`, and more.
fn transactions() -> Vec<(&'static str, Transaction, bool)> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/transactions");
    let mut found = Vec::new();
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        let text = fs::read_to_string(&path).unwrap();
        found.push((
            "fixture",
            Transaction::parse("fixture.jsonc", text).unwrap(),
            true,
        ));
    }
    found.extend([
        (
            "one cell",
            transaction(
                r#"{"op": "terrain.set", "plane": "overworld", "layer": 0, "grid": "floor", "cells": [{"at": [3, 3], "value": "sand"}]}"#,
            ),
            true,
        ),
        (
            "a new chunk",
            transaction(
                r#"{"op": "terrain.set", "plane": "overworld", "layer": 0, "grid": "height", "cells": [{"at": [70, 70], "value": 3}]}"#,
            ),
            true,
        ),
        (
            "a new object with a uid",
            transaction(
                r#"{"op": "object.insert", "plane": "vault", "layer": 0, "at": [4, 4], "object": {"uid": "vault.lamp", "proto": "tree"}}"#,
            ),
            true,
        ),
        (
            "an object moved by uid to another chunk",
            transaction(
                r#"{"op": "object.move", "uid": "ruin.north_wall", "expect": {"proto": "wall"}, "to": {"at": [-3, 2]}}"#,
            ),
            true,
        ),
        (
            "a uid an unchanged chunk read later holds",
            transaction(
                r#"{"op": "object.insert", "plane": "overworld", "layer": 0, "at": [4, 4], "object": {"uid": "vault.chest", "proto": "tree"}}"#,
            ),
            false,
        ),
        (
            "a uid an unchanged chunk read before holds",
            transaction(
                r#"{"op": "object.insert", "plane": "vault", "layer": 0, "at": [4, 4], "object": {"uid": "ruin.north_wall", "proto": "tree"}}"#,
            ),
            false,
        ),
        (
            "a reference to nothing",
            transaction(
                r#"{"op": "object.insert", "plane": "vault", "layer": 0, "at": [4, 4], "object": {"proto": "no_such_proto"}}"#,
            ),
            false,
        ),
        (
            "a definition unchanged chunks name, removed",
            transaction(r#"{"op": "document.delete", "path": "defs/proto/coin.jsonc"}"#),
            false,
        ),
        (
            "the profile's bytes",
            transaction(
                r#"{"op": "set", "path": "profile/profile.jsonc", "pointer": ["version"], "value": "1.0.1"}"#,
            ),
            true,
        ),
    ]);
    found
}

#[test]
fn plan_from_plans_as_plan_in_does() {
    for (name, transaction, plans) in transactions() {
        let directory = copy();
        let root = directory.path();
        let base = tilewright_source::load(root).unwrap();
        let result = compare(root, &base, &transaction);
        assert_eq!(result.is_ok(), plans, "{name}: {:?}", result.err());
        if let Ok(plan) = result {
            // Planning again from the planned world, as an editor that
            // keeps it does, before and after publishing.
            compare(root, plan.world(), &transaction).ok();
            publish(&plan).unwrap();
            let next = tilewright_source::load(root).unwrap();
            assert_eq!(&next, plan.world(), "{name}");
        }
    }
}

#[test]
fn a_duplicate_uid_is_reported_in_the_unchanged_chunk_a_full_load_reports_it_in() {
    let directory = copy();
    let root = directory.path();
    let base = tilewright_source::load(root).unwrap();
    let refusal = compare(
        root,
        &base,
        &transaction(
            r#"{"op": "object.insert", "plane": "overworld", "layer": 0, "at": [4, 4], "object": {"uid": "vault.chest", "proto": "tree"}}"#,
        ),
    )
    .unwrap_err();
    assert!(
        refusal
            .diagnostics()
            .iter()
            .any(|problem| problem.code == "ref.duplicate" && problem.path == VAULT),
        "{refusal:#?}"
    );
}

#[test]
fn a_stale_base_plans_what_is_on_disk() {
    let directory = copy();
    let root = directory.path();
    let base = tilewright_source::load(root).unwrap();
    // Another process gives the vault's chest's uid to an object of a
    // chunk the transaction does not read.
    let text = read(root, CHUNK).replacen(
        r#"{"at": [7, 0], "proto": "tree"}"#,
        r#"{"uid": "taken", "at": [7, 0], "proto": "tree"}"#,
        1,
    );
    fs::write(root.join(CHUNK), text).unwrap();
    let insert = transaction(
        r#"{"op": "object.insert", "plane": "vault", "layer": 0, "at": [4, 4], "object": {"uid": "taken", "proto": "tree"}}"#,
    );
    let refusal = compare(root, &base, &insert).unwrap_err();
    assert!(
        refusal
            .diagnostics()
            .iter()
            .any(|problem| problem.code == "ref.duplicate"),
        "{refusal:#?}"
    );
    // A base of another tree altogether is only a hint.
    let other = tilewright_source::load(&fixture().join("../terrain")).unwrap();
    let cell = transaction(
        r#"{"op": "terrain.set", "plane": "overworld", "layer": 0, "grid": "floor", "cells": [{"at": [3, 3], "value": "sand"}]}"#,
    );
    compare(root, &other, &cell).unwrap();
}

#[test]
fn publishing_validates_the_tree_again_from_the_planned_world() {
    let directory = copy();
    let root = directory.path();
    let base = tilewright_source::load(root).unwrap();
    let insert = transaction(
        r#"{"op": "object.insert", "plane": "vault", "layer": 0, "at": [4, 4], "object": {"uid": "lamp", "proto": "tree"}}"#,
    );
    let plan = compare(root, &base, &insert).unwrap();
    // Meanwhile another object takes the uid, in a chunk the plan did not
    // read: publishing refuses, as the tree no longer validates.
    let text = read(root, CHUNK).replacen(
        r#"{"at": [7, 0], "proto": "tree"}"#,
        r#"{"uid": "lamp", "at": [7, 0], "proto": "tree"}"#,
        1,
    );
    fs::write(root.join(CHUNK), text).unwrap();
    let error = publish(&plan).unwrap_err();
    assert!(!error.applied);
    assert!(
        error
            .problems
            .iter()
            .any(|problem| problem.code == "ref.duplicate" && problem.path == VAULT),
        "{:#?}",
        error.problems
    );
}

/// Writes `chunks` generated chunks of `objects` objects each, every one
/// with a uid, on layer 2 of the fixture's overworld at `root`.
fn write_generated(root: &Path, chunks: usize, objects: usize) {
    let layer = root.join("planes/overworld/layers/2");
    fs::create_dir_all(&layer).unwrap();
    let side = chunks.isqrt().max(1);
    for index in 0..chunks {
        let (cx, cy) = (index % side, index / side);
        let items: Vec<String> = (0..objects)
            .map(|object| {
                let (x, y) = (object % 32, (object / 32 + index) % 32);
                format!(
                    r#"    {{"uid": "g{index}_{object}", "at": [{x}, {y}], "proto": "tree", "z": {object}}}"#
                )
            })
            .collect();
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
            "{{\n  \"format\": \"tilewright.chunk/1\",\n  \"plane\": \"overworld\",\n  \"layer\": 2,\n  \"chunk\": [{cx}, {cy}],\n  \"terrain\": {{\n    \"floor\": {{\n      \"palette\": {{\"g\": \"grass\", \"s\": \"sand\"}},\n      \"rows\": [\n{}\n      ]\n    }}\n  }},\n  \"objects\": [\n{}\n  ]\n}}\n",
            rows.join(",\n"),
            items.join(",\n")
        );
        fs::write(layer.join(format!("{cx}_{cy}.jsonc")), text).unwrap();
    }
}

/// The benchmark of planning and publishing one edit of a world of about
/// 8,000 chunks of 32 objects each, from no base and from the world
/// before it. `TILEWRIGHT_BENCH_DIR` names a scratch directory to build
/// the world in. Run it in release:
/// `cargo test --release -p tilewright-edit -- --ignored --nocapture large_world`.
#[test]
#[ignore = "a benchmark; run in release with --ignored --nocapture"]
fn large_world_plan_and_publish() {
    use std::time::{Duration, Instant};
    let directory = match std::env::var_os("TILEWRIGHT_BENCH_DIR") {
        Some(scratch) => tempfile::tempdir_in(scratch).unwrap(),
        None => tempfile::tempdir().unwrap(),
    };
    let root = directory.path();
    for (path, bytes) in super::snapshot(&fixture()) {
        let target = root.join(&path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, bytes).unwrap();
    }
    write_generated(root, 8_100, 32);
    let source = SourceRoot::new(root);
    let options = Options::default();
    let mut world = tilewright_source::load(root).unwrap();
    let chunks: usize = world
        .planes()
        .values()
        .map(|plane| plane.chunks.len())
        .sum();
    let edit = |value: &str, uid: bool| {
        let cell = format!(
            r#"{{"op": "terrain.set", "plane": "overworld", "layer": 2, "grid": "floor", "cells": [{{"at": [330, 330], "value": "{value}"}}]}}"#
        );
        if uid {
            transaction(&format!(
                r#"{cell}, {{"op": "set", "object": {{"uid": "g1000_3"}}, "pointer": ["z"], "value": 4}}"#
            ))
        } else {
            transaction(&cell)
        }
    };
    let mut best = [Duration::MAX; 5];
    for round in 0..6 {
        let value = if round % 2 == 0 { "sand" } else { "grass" };
        let started = Instant::now();
        plan_in_within_detailed(&source, &edit(value, false), &options, Budgets::default())
            .unwrap();
        let plan_in = started.elapsed();
        let started = Instant::now();
        plan_in_within_detailed(&source, &edit(value, true), &options, Budgets::default()).unwrap();
        let plan_in_addressed = started.elapsed();
        let started = Instant::now();
        plan_from_within_detailed(
            &source,
            &world,
            &edit(value, true),
            &options,
            Budgets::default(),
        )
        .unwrap();
        let plan_from_addressed = started.elapsed();
        let started = Instant::now();
        let plan = plan_from_within_detailed(
            &source,
            &world,
            &edit(value, false),
            &options,
            Budgets::default(),
        )
        .unwrap();
        let plan_from = started.elapsed();
        let started = Instant::now();
        publish(&plan).unwrap();
        let published = started.elapsed();
        world = plan.world().clone();
        for (best, found) in best.iter_mut().zip([
            plan_in,
            plan_from,
            plan_in_addressed,
            plan_from_addressed,
            published,
        ]) {
            *best = (*best).min(found);
        }
    }
    let [
        plan_in,
        plan_from,
        plan_in_addressed,
        plan_from_addressed,
        published,
    ] = best;
    println!(
        "large world: {chunks} chunks; one cell: plan_in {plan_in:.1?}, plan_from {plan_from:.1?}; one cell and an addressed object: plan_in {plan_in_addressed:.1?}, plan_from {plan_from_addressed:.1?}; publish {published:.1?}"
    );
}
