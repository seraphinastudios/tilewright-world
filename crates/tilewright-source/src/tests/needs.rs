// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The manifest's `needs` (`docs/spec/FORMAT.md` section 4.1): what the
//! list may hold, and that a feature this version does not know is the only
//! thing a load reports.

use super::{edit, load, workspace};
use crate::{Diagnostic, FEATURES, MAXIMUM_NEEDS};
use std::path::Path;

const PLANES: &str = "\"planes\": [\"overworld\", \"vault\"]";

/// A copy of the fixture whose manifest has this `needs` value.
fn needing(value: &str) -> tempfile::TempDir {
    let copy = workspace();
    edit(
        copy.path(),
        "world.jsonc",
        PLANES,
        &format!("{PLANES},\n  \"needs\": {value}"),
    );
    copy
}

/// The one diagnostic a load of `root` gives.
fn only(root: &Path) -> Diagnostic {
    let mut found = load(root).expect_err("the tree must be rejected");
    assert_eq!(found.len(), 1, "{found:?}");
    found.remove(0)
}

fn names(count: usize) -> String {
    let names: Vec<String> = (0..count)
        .map(|index| format!("\"{index:0>128}\""))
        .collect();
    format!("[{}]", names.join(", "))
}

#[test]
fn version_1_0_has_no_features_and_an_empty_list_needs_none() {
    assert!(FEATURES.is_empty());
    let copy = needing("[]");
    let world = load(copy.path()).unwrap();
    assert!(world.needs().is_empty());
    assert!(load(workspace().path()).unwrap().needs().is_empty());
}

#[test]
fn every_missing_feature_is_named_in_one_diagnostic() {
    let one = only(needing("[\"models\"]").path());
    assert_eq!(
        (one.code, one.path.as_str(), one.line, one.column),
        ("source.needs", "world.jsonc", 6, 12)
    );
    assert_eq!(
        one.message,
        "the world needs the feature \"models\", which this version does not know"
    );
    let two = only(needing("[\"models\", \"example.org-light\"]").path());
    assert_eq!(
        two.message,
        "the world needs the features \"models\", \"example.org-light\", which this version does not know"
    );
    // The most a list holds, which bounds the message.
    let most = only(needing(&names(MAXIMUM_NEEDS)).path());
    assert_eq!(most.code, "source.needs");
    assert_eq!(most.message.matches('"').count(), 2 * MAXIMUM_NEEDS);
}

#[test]
fn a_missing_feature_hides_every_other_problem() {
    let copy = needing("[\"models\"]");
    let root = copy.path();
    // The manifest has an unknown key, before and after the list, and no
    // valid profile path or planes.
    edit(
        root,
        "world.jsonc",
        "\"format\":",
        "\"model_sets\": 1,\n  \"format\":",
    );
    edit(
        root,
        "world.jsonc",
        "[\"models\"]",
        "[\"models\"], \"after\": {}",
    );
    edit(root, "world.jsonc", "\"profile/profile.jsonc\"", "7");
    edit(root, "world.jsonc", "\"vault\"]", "\"Vault\", 3]");
    // Other documents have unknown keys, one does not parse, and there is a
    // file the layout does not know.
    edit(
        root,
        "profile/profile.jsonc",
        "\"id\": \"example\"",
        "\"id\": \"example\", \"models\": []",
    );
    std::fs::write(root.join("planes/overworld/zones.jsonc"), "{").unwrap();
    std::fs::write(root.join("planes/overworld/models.jsonc"), "{}").unwrap();
    assert_eq!(only(root).code, "source.needs");

    // Without the need, the same tree has those problems.
    edit(root, "world.jsonc", "[\"models\"]", "[]");
    let found = load(root).unwrap_err();
    assert!(found.len() > 1, "{found:?}");
    assert!(
        found
            .iter()
            .any(|problem| problem.code == "shape.unknown_key")
    );
}

#[test]
fn a_missing_format_does_not_hide_a_need_but_another_format_does() {
    let copy = needing("[\"models\"]");
    let format = "\"format\": \"tilewright.world/1\",";
    edit(copy.path(), "world.jsonc", format, "");
    assert_eq!(only(copy.path()).code, "source.needs");

    let copy = needing("[\"models\"]");
    edit(
        copy.path(),
        "world.jsonc",
        format,
        "\"format\": \"tilewright.world/2\", \"worlds\": {},",
    );
    edit(copy.path(), "world.jsonc", "\"profile\":", "\"profiles\":");
    assert_eq!(only(copy.path()).code, "shape.format");
}

#[test]
fn a_malformed_list_is_the_only_problem_reported() {
    for (value, code) in [
        ("null", "shape.type"),
        ("\"models\"", "shape.type"),
        ("{\"models\": 1}", "shape.type"),
        ("[\"models\", 1]", "shape.type"),
        ("[\"Models\"]", "shape.identifier"),
        ("[\"\"]", "shape.identifier"),
        ("[\"models\", \"models\"]", "ref.duplicate"),
        (names(MAXIMUM_NEEDS + 1).as_str(), "shape.range"),
    ] {
        let copy = needing(value);
        edit(
            copy.path(),
            "world.jsonc",
            "\"format\":",
            "\"extra\": 1, \"format\":",
        );
        let found = only(copy.path());
        assert_eq!(
            (found.code, found.path.as_str()),
            (code, "world.jsonc"),
            "{value}"
        );
    }
}

#[test]
fn the_parser_keeps_its_limits_before_a_need_is_read() {
    // A manifest that does not parse is only that, wherever its needs are.
    let copy = needing("[\"models\"]");
    let deep = format!("{}{}", "[".repeat(65), "]".repeat(65));
    edit(
        copy.path(),
        "world.jsonc",
        "[\"models\"]",
        &format!("[\"models\"], \"extra\": {deep}"),
    );
    assert!(only(copy.path()).code.starts_with("jsonc."));
    let copy = needing("[\"models\"], \"needs\": []");
    assert_eq!(only(copy.path()).code, "jsonc.duplicate_key");
}
