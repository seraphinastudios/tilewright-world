// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Definitions: `defs/<type>/<id>.jsonc`.

use crate::diagnostic::Diagnostics;
use crate::{
    Code, Definition, Diagnostic, Profile,
    files::{EntryKind, Tree, ignored, join},
    index::{Holder, Role, Target},
    read::{Reader, is_identifier},
    schema::{References, read_fields},
    variants::read_variants,
};
use std::collections::BTreeMap;

/// The keys of a definition.
const DEFINITION_KEYS: &[&str] = &["format", "type", "id", "fields", "custom"];

/// Those of a prototype. Only prototypes have variants: objects are of one.
const PROTOTYPE_KEYS: &[&str] = &[
    "format", "type", "id", "fields", "variants", "mixes", "custom",
];

#[allow(clippy::too_many_lines)]
pub(crate) fn read_definitions(
    tree: &mut Tree<'_>,
    profile: &Profile,
    references: &mut References,
    diagnostics: &mut Diagnostics,
) -> BTreeMap<(String, String), Definition> {
    let mut definitions = BTreeMap::new();
    if !tree.container("defs") {
        return definitions;
    }
    // A definition's key comes from its path, so the whole layout is listed
    // before any document is read: references between definitions then
    // resolve as they are read.
    let mut files = Vec::new();
    for type_entry in tree.list("defs") {
        let directory = join("defs", &type_entry.name);
        let Some(schema) = profile
            .definition_types
            .get(&type_entry.name)
            .filter(|_| type_entry.kind == EntryKind::Directory)
        else {
            if let Err(why) = ignored(tree, &directory, &type_entry, false) {
                diagnostics.push(Diagnostic::file(
                    &directory,
                    Code::UnexpectedFile,
                    format!("not a definition type declared by the profile{why}"),
                ));
            }
            continue;
        };
        for entry in tree.list(&directory) {
            let path = join(&directory, &entry.name);
            let Some(id) = entry
                .name
                .strip_suffix(".jsonc")
                .filter(|id| is_identifier(id) && entry.kind == EntryKind::File)
            else {
                if let Err(why) = ignored(tree, &path, &entry, true) {
                    diagnostics.push(Diagnostic::file(
                        &path,
                        Code::UnexpectedFile,
                        format!("definition files are named <id>.jsonc{why}"),
                    ));
                }
                continue;
            };
            files.push((type_entry.name.clone(), id.to_owned(), path, schema));
        }
    }
    references.definitions_listed(
        files
            .iter()
            .map(|(kind, id, _, _)| (kind.clone(), id.clone())),
    );
    let problems = diagnostics.total();
    for (kind, id, path, schema) in files {
        let Some(source) = tree.document(&path) else {
            continue;
        };
        let problems_before = problems.get();
        let reader = Reader::new(&source, diagnostics);
        let prototype = kind == "proto";
        let keys = if prototype {
            PROTOTYPE_KEYS
        } else {
            DEFINITION_KEYS
        };
        let Some(root) = reader.object(reader.root(), keys) else {
            continue;
        };
        let mut ok = reader.format(root, "tilewright.def/1");
        let holder = Holder::Definition {
            kind: &kind,
            id: &id,
        };
        for (key, expected) in [("type", kind.as_str()), ("id", id.as_str())] {
            match reader.required(root, key) {
                // A definition's type is the directory it is in, which the
                // layout checks is a declared type; its `type` says so.
                Some(value) if value.as_str() == Some(expected) && key == "type" => {
                    references.follow(&reader.site(
                        Target::DefinitionType(&kind),
                        (Role::DefinitionType, holder),
                        value.span(),
                    ));
                }
                Some(value) if value.as_str() == Some(expected) => {}
                Some(value) => {
                    reader.report(
                        value.span(),
                        Code::NameMismatch,
                        format!("{key} must be \"{expected}\" to match the path"),
                    );
                    ok = false;
                }
                None => ok = false,
            }
        }
        let fields = read_fields(
            &reader,
            (root, holder),
            root.get("fields"),
            schema,
            references,
        );
        let variants = if prototype {
            read_variants(&reader, (root, holder), &profile.object_fields, references)
        } else {
            None
        };
        reader.custom(root);
        // Any problem may be a misspelled or misplaced `variants`, so what
        // objects name is not checked against a prototype that has one.
        if let Some(variants) = variants
            && problems.get() == problems_before
        {
            references.prototype_read(&id, variants);
        }
        if let (true, Some(fields)) = (ok, fields) {
            definitions.insert(
                (kind, id),
                Definition {
                    fields,
                    canonical: reader.canonical(root),
                },
            );
        }
    }
    definitions
}
