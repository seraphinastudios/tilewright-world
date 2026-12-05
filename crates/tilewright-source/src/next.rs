// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Taking unchanged chunks from a world loaded before, for
//! [`load_next`](crate::load_next), and with their references from its
//! index, for [`load_indexed_next`](crate::load_indexed_next).
//!
//! A chunk is taken when its file has the length and SHA-256 its base
//! read, and every file read that is not a chunk is as the base read it:
//! the profile, definitions, transitions and plane documents then read
//! as they did, so the chunk checks as it did, except for its uids. Uids
//! are unique in the whole world: a uid of a chunk read again that a
//! taken chunk also holds makes the load start again without a base, so
//! that the duplicate is reported where a full load reports it. A load
//! that records its references copies those of each chunk taken from the
//! base's index (see [`Copier`]).

use crate::{
    Chunk, ObjectLocation, Plane, ReferenceIndex, SourceFile, World, files::Tree, index::Copier,
    schema::References, uid,
};
use std::collections::{BTreeMap, BTreeSet};

/// What a load takes from its base.
pub(crate) struct Reuse<'b> {
    base: &'b World,
    /// Whether every file read that is not a chunk is as `base` read it;
    /// known once they have all been read.
    started: bool,
    /// The chunks taken, by plane and key.
    taken: BTreeSet<(&'b str, (i32, i64, i64))>,
    /// The index loaded with `base`, when the load records its references.
    copier: Option<Copier<'b>>,
}

#[cfg(test)]
thread_local! {
    /// The chunks taken from a base world by this thread's loads.
    pub(crate) static TAKEN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Whether `path` is beneath a plane's `layers` directory, where a tree
/// that loads holds only chunk files.
fn in_layers(path: &str) -> bool {
    let mut components = path.split('/');
    components.next() == Some("planes")
        && components.next().is_some()
        && components.next() == Some("layers")
}

impl<'b> Reuse<'b> {
    /// What a load takes from `base`. A load that records its references
    /// passes `index`, the index loaded with `base`, from which it copies
    /// the references of each chunk taken.
    pub fn new(base: &'b World, index: Option<&'b ReferenceIndex>) -> Self {
        Self {
            base,
            started: false,
            taken: BTreeSet::new(),
            copier: index.map(Copier::new),
        }
    }

    /// Called once every file but the chunks has been read: chunks are
    /// taken only if each of those files is one `base` read, with the same
    /// length and SHA-256, and `base` read no other.
    pub fn start(&mut self, tree: &Tree<'_>) {
        let read = tree.read_so_far();
        let mut count = 0;
        let same = self
            .base
            .files()
            .iter()
            .filter(|(path, _)| !in_layers(path))
            .all(|(path, file)| {
                count += 1;
                read.get(path) == Some(file)
            });
        self.started = same && read.keys().filter(|path| !in_layers(path)).count() == count;
    }

    /// The file `base` read its chunk at `key` of `plane` from, if it read
    /// it from `path` and chunks are taken.
    pub fn file(&self, plane: &str, key: (i32, i64, i64), path: &str) -> Option<SourceFile> {
        if !self.started {
            return None;
        }
        let chunk = self.base.planes().get(plane)?.chunks.get(&key)?;
        (chunk.path == path)
            .then(|| self.base.files().get(path).copied())
            .flatten()
    }

    /// Takes `base`'s chunk at `key` of `plane`, whose file read
    /// unchanged, and copies its references into `references` from the
    /// base's index when the load records them.
    pub fn take(
        &mut self,
        plane: &str,
        key: (i32, i64, i64),
        references: &References,
    ) -> Option<Chunk> {
        let (plane, chunks) = self.base.planes().get_key_value(plane)?;
        let chunk = chunks.chunks.get(&key)?;
        self.taken.insert((plane.as_str(), key));
        if let Some(copier) = &mut self.copier {
            references.copy_chunk(copier, plane, key);
        }
        #[cfg(test)]
        TAKEN.set(TAKEN.get() + 1);
        Some(chunk.clone())
    }

    /// Whether a uid claimed by a chunk read again is a uid of a chunk
    /// taken, which a full load would report as a duplicate.
    pub fn collides<'u>(&self, mut claimed: impl Iterator<Item = &'u str>) -> bool {
        claimed.any(|uid| {
            self.base
                .object_uids()
                .get(uid)
                .is_some_and(|at| self.taken.contains(&(at.plane.as_str(), at.chunk)))
        })
    }

    /// The uid index of `planes`, which hold the chunks taken and the
    /// chunks read again, and no uid twice: `base`'s, without the uids of
    /// its chunks that were not taken, and with those of the chunks read
    /// again.
    pub fn index(&self, planes: &BTreeMap<String, Plane>) -> BTreeMap<String, ObjectLocation> {
        if self.taken.is_empty() {
            return uid::index(planes);
        }
        let mut index = self.base.object_uids().clone();
        for (id, plane) in self.base.planes() {
            for (key, chunk) in &plane.chunks {
                if !self.taken.contains(&(id.as_str(), *key)) {
                    for uid in chunk.depth_first().filter_map(|object| object.uid.as_ref()) {
                        index.remove(uid);
                    }
                }
            }
        }
        for (id, plane) in planes {
            for (key, chunk) in &plane.chunks {
                if !self.taken.contains(&(id.as_str(), *key)) {
                    uid::add_chunk(&mut index, id, *key, chunk);
                }
            }
        }
        index
    }
}
