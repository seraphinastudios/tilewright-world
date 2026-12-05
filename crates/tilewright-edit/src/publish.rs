// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Writing a plan: under the root's lock, stage every new file beside its
//! target, check the files and validate the result again, then rename the
//! staged files into place and remove deleted ones. A failure while
//! publishing restores the files already published from the plan's copies.

use crate::{Code, FileChange, Plan, diagnostic, digest, staging_name, staging_path};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};
use tilewright_source::{
    Access, AccessError, Audience, Diagnostic, Mounts, SourceDirectory, SourceRoot,
};

#[cfg(test)]
thread_local! {
    /// Fails the publish step with this index, for tests.
    pub(crate) static FAIL_STEP: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    /// Runs after staging and before the files are checked again, for tests.
    pub(crate) static BEFORE_CHECK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        std::cell::RefCell::new(None);
    /// Fails every directory sync, for tests.
    pub(crate) static FAIL_SYNC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Takes the directory, the first, to be on the file system named
    /// second, whose access control lists publishing does not read, for
    /// tests.
    pub(crate) static FOREIGN: std::cell::Cell<Option<(&'static str, &'static str)>> =
        const { std::cell::Cell::new(None) };
    /// Fails removing the entry at this path, for tests: as a removal left
    /// pending if the flag is set.
    pub(crate) static FAIL_REMOVE: std::cell::RefCell<Option<(String, bool)>> =
        const { std::cell::RefCell::new(None) };
}

/// Why publishing did not finish.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublishError {
    /// Whether every file was published, so the tree holds the
    /// transaction's result. When not, it holds the files as they were,
    /// except any the problems name as not restored.
    pub applied: bool,
    /// Whether every directory the publish changed was synced.
    pub durable: bool,
    /// Whether the cleanup finished: no staging file or emptied directory
    /// was left that should have gone. One left is named in the problems,
    /// to remove by hand, unless its removal took effect and only waits
    /// for another program that has it open to close it, as on Windows on
    /// some file systems: then it goes by itself and there is nothing to
    /// do. A staging file left below `planes/` or `defs/` keeps the tree
    /// from validating.
    pub cleaned: bool,
    pub problems: Vec<Diagnostic>,
}

impl PublishError {
    /// The outcome in words, such as "the transaction was applied, but not
    /// made durable".
    #[must_use]
    pub fn summary(&self) -> String {
        let mut summary = if self.applied {
            "the transaction was applied".to_owned()
        } else {
            "the transaction was not applied".to_owned()
        };
        let mut gaps = Vec::new();
        if !self.durable {
            gaps.push("not made durable");
        }
        if !self.cleaned {
            gaps.push("its cleanup is incomplete");
        }
        if !gaps.is_empty() {
            summary.push_str(if self.applied { ", but " } else { ", and " });
            summary.push_str(&gaps.join(" and "));
        }
        summary
    }
}

impl fmt::Display for PublishError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.summary())?;
        for problem in &self.problems {
            write!(formatter, "; {problem}")?;
        }
        Ok(())
    }
}

impl std::error::Error for PublishError {}

/// A finished publish.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Published {
    /// Whether every changed directory was synced. It is `false` only on
    /// platforms that cannot sync a directory: the files are synced, but
    /// their renames and removals may not be durable yet.
    pub durable: bool,
}

fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

fn problem(path: &str, code: Code, message: impl Into<String>) -> Vec<Diagnostic> {
    vec![diagnostic::file(path, code.as_str(), message)]
}

fn io(path: &str, error: &AccessError) -> Vec<Diagnostic> {
    let code = match error {
        AccessError::Io(..) | AccessError::TooLarge(_) => Code::Io,
        _ => Code::Path,
    };
    problem(path, code, error.to_string())
}

fn not_applied(problems: Vec<Diagnostic>) -> PublishError {
    PublishError {
        applied: false,
        durable: true,
        cleaned: true,
        problems,
    }
}

/// Whether publishing is supported here: on Linux, macOS and Windows.
/// Only on Linux does it keep every guarantee: there files are reached
/// through directory handles and access control lists and labels are
/// checked. On macOS files are reached through directory handles, but
/// access control lists are neither checked nor kept; on Windows files are
/// reached by path after checking it for links, which a local process
/// changing the tree at the same moment can race, and access control lists
/// are neither checked nor kept. So publishing there is supported only in
/// trees that no one else can change, and only when the caller accepts
/// what is not checked ([`PublishOptions::unchecked_access`]); so it is on
/// Linux in a tree on any file system but the local ones whose access
/// control lists publishing reads ([`Plan::unchecked_access`]). Other
/// systems, the BSDs among them, are untested, and publishing is refused
/// there.
pub const PUBLISH_SUPPORTED: bool = cfg!(any(target_os = "linux", target_os = "macos", windows));

/// Whether publishing here keeps every guarantee of the specification:
/// only on Linux (see [`PUBLISH_SUPPORTED`]), and there only on the local
/// file systems whose access control lists publishing reads (see
/// [`Plan::unchecked_access`]).
pub const PUBLISH_CONFINED: bool = cfg!(target_os = "linux");

/// What publishing here does not check, where it is supported but does not
/// keep every guarantee (on macOS and Windows), for a caller to show its
/// user; `None` elsewhere. Publishing there is refused unless the caller
/// accepts it with [`PublishOptions::unchecked_access`]. On Linux it is
/// refused too for a tree on any file system but the local ones whose
/// access control lists publishing reads; [`Plan::unchecked_access`] says
/// what a plan needs accepted, on every platform.
pub const UNCHECKED_ACCESS: Option<&str> = if cfg!(target_os = "macos") {
    Some(UNKEPT_LISTS)
} else if cfg!(windows) {
    Some(
        "access control lists are neither checked nor kept: a file replaced, or made again by an inverse or a rollback, gets the list its directory gives new files instead of its own, so it can become readable by users its own list kept out; and files are reached by path, so a process changing the tree during the apply can redirect a write, rename or removal by swapping a link in",
    )
} else {
    None
};

/// What is not checked where access control lists cannot be read.
const UNKEPT_LISTS: &str = "access control lists are neither checked nor kept: a file replaced, or made again by an inverse or a rollback, gets the list its directory gives new files instead of its own, so it can become readable by users its own list kept out";

/// How to publish a plan.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PublishOptions {
    /// Publish even though publishing does not check everything, as
    /// [`Plan::unchecked_access`] says: on macOS and Windows, and on Linux
    /// in a tree on any file system but the local ones whose access control
    /// lists it reads (ext2, ext3, ext4, XFS, Btrfs, tmpfs, F2FS, ZFS and
    /// bcachefs), or one it cannot tell. Without it, publishing there is refused,
    /// with a `tx.io` diagnostic, and nothing is written. Elsewhere it
    /// changes nothing.
    pub unchecked_access: bool,
}

/// Why publishing is refused where it is not supported.
const UNSUPPORTED: &str = "applying a transaction is supported only on Linux, macOS and Windows; preview and rebase work everywhere";

/// How many directory handles a publish keeps open at once; past it, one
/// is closed and opened again when needed, so that a transaction across
/// many directories does not run out of file descriptors.
pub(crate) const OPEN_DIRECTORIES: usize = 64;

/// The directories of a publish, the most recent kept open.
struct Directories<'r> {
    root: &'r SourceRoot,
    open: BTreeMap<String, SourceDirectory>,
    /// Directories this publish created, in creation order.
    created: Vec<String>,
    /// Directories whose entries changed, to sync.
    changed: BTreeSet<String>,
    /// Cleanup that could not be done, and how many more past the limit.
    leftovers: Vec<Diagnostic>,
    dropped: usize,
    /// What the cleanup could not remove, not tried again.
    unremoved: BTreeSet<String>,
}

impl<'r> Directories<'r> {
    fn new(root: &'r SourceRoot) -> Self {
        Self {
            root,
            open: BTreeMap::new(),
            created: Vec::new(),
            changed: BTreeSet::new(),
            leftovers: Vec::new(),
            dropped: 0,
            unremoved: BTreeSet::new(),
        }
    }

    /// The directory `path`. With `create`, its missing parents and itself
    /// are made, each with that access.
    fn get(
        &mut self,
        path: &str,
        create: Option<&Access>,
    ) -> Result<Option<&SourceDirectory>, AccessError> {
        if !self.open.contains_key(path) {
            if let Some(access) = create {
                let mut prefix = String::new();
                for component in path.split('/').filter(|component| !component.is_empty()) {
                    if !prefix.is_empty() {
                        prefix.push('/');
                    }
                    prefix.push_str(component);
                    // Only a directory this call made is this publish's to
                    // remove again; one another writer made meanwhile is not.
                    if self.root.directory(&prefix, false)?.is_none()
                        && self.root.make_directory(&prefix)?
                    {
                        self.created.push(prefix.clone());
                        self.changed.insert(split(&prefix).0.to_owned());
                        if let Some(made) = self.root.directory(&prefix, false)? {
                            made.set_own_access(access)?;
                            // Owned by the user applying, it must still be
                            // searchable by the same users.
                            if made.own_access()?.audience(true) != access.audience(true) {
                                return Err(AccessError::Io(
                                    prefix.clone(),
                                    std::io::Error::new(
                                        std::io::ErrorKind::Unsupported,
                                        "a directory made here could be searched by other users than the one above it, such as by being another user's",
                                    ),
                                ));
                            }
                        }
                    }
                }
            }
            match self.root.directory(path, false)? {
                Some(directory) => {
                    if self.open.len() >= OPEN_DIRECTORIES {
                        self.open.pop_first();
                    }
                    self.open.insert(path.to_owned(), directory);
                }
                None => return Ok(None),
            }
        }
        Ok(self.open.get(path))
    }

    /// Removes the file, or the empty directory, at `path`; `false` when
    /// there was none, or the directory is not empty. A removal records its
    /// parent as changed, to sync.
    fn remove(&mut self, path: &str, directory: bool) -> Result<bool, AccessError> {
        #[cfg(test)]
        if let Some(pending) = FAIL_REMOVE.with(|fail| {
            fail.borrow()
                .as_ref()
                .and_then(|(failing, pending)| (failing == path).then_some(*pending))
        }) {
            return Err(if pending {
                AccessError::pending_removal(path)
            } else {
                AccessError::Io(
                    path.to_owned(),
                    std::io::Error::other("injected removal failure"),
                )
            });
        }
        let (parent, name) = split(path);
        // A directory's own handle is closed first: on Windows a removal
        // may otherwise wait for it.
        if directory {
            self.open.remove(path);
        }
        let removed = match self.get(parent, None)? {
            Some(handle) if directory => handle.remove_directory(name)?,
            Some(handle) => handle.remove_file(name)?,
            None => false,
        };
        if removed {
            self.changed.insert(parent.to_owned());
            if directory {
                self.open.remove(path);
                self.changed.remove(path);
            }
        }
        Ok(removed)
    }

    /// Cleans up the file, or empty directory, at `path`. A failure is kept
    /// as a leftover to report; returns whether it was removed.
    /// One that failed is reported once, and not tried again, however many
    /// deleted files it held.
    fn clean(&mut self, path: &str, directory: bool) -> bool {
        if self.unremoved.contains(path) {
            return false;
        }
        match self.remove(path, directory) {
            Ok(removed) => removed,
            Err(error) => {
                self.unremoved.insert(path.to_owned());
                self.leftover(unremoved(path, &error));
                false
            }
        }
    }

    /// Keeps a leftover, up to the diagnostic limit; past it, the rest are
    /// counted.
    fn leftover(&mut self, problem: Diagnostic) {
        if self.leftovers.len() < crate::limits::DIAGNOSTICS {
            self.leftovers.push(problem);
        } else {
            self.dropped += 1;
        }
    }

    /// Removes the directories this publish created. One that is not
    /// empty now, since another writer added to it, is reported.
    fn remove_created(&mut self) {
        for path in std::mem::take(&mut self.created).into_iter().rev() {
            let removed = match self.remove(&path, true) {
                Ok(true) => continue,
                Ok(false) => matches!(self.root.directory(&path, false), Ok(None)),
                Err(error) => {
                    self.leftover(unremoved(&path, &error));
                    continue;
                }
            };
            if !removed {
                self.leftover(diagnostic::file(
                    &path,
                    Code::Io.as_str(),
                    "this apply created the directory and could not remove it, since it is not empty; remove it by hand if it is not wanted",
                ));
            }
        }
    }

    /// Removes the directories above a deleted file that are now empty, up
    /// to the top-level directories. A directory that is not empty is left,
    /// as it should be, and so is one whose mode or group is not the one
    /// above it's: an inverse makes a directory again with the access of
    /// the nearest one still there, so it would make that one, and the file
    /// in it, with other access than they had.
    fn prune(&mut self, path: &str) {
        let mut current = split(path).0.to_owned();
        while current.contains('/') && self.like_parent(&current) && self.clean(&current, true) {
            current = split(&current).0.to_owned();
        }
    }

    /// Whether the directory `path` has the mode and group of the one above
    /// it; `false` when either cannot be read.
    fn like_parent(&mut self, path: &str) -> bool {
        let mut read = |path: &str| match self.get(path, None) {
            Ok(Some(directory)) => directory.own_access().ok(),
            _ => None,
        };
        let own = read(path);
        let parent = read(split(path).0);
        matches!((own, parent), (Some(own), Some(parent)) if own.mode == parent.mode && own.group == parent.group)
    }

    /// The outcome: success when every file was published and nothing went
    /// wrong, otherwise an error with every problem, the cleanup left and
    /// the directories that could not be synced.
    fn outcome(
        &mut self,
        applied: bool,
        mut problems: Vec<Diagnostic>,
    ) -> Result<Published, PublishError> {
        let cleaned = self.leftovers.is_empty();
        problems.append(&mut self.leftovers);
        let limit = crate::limits::DIAGNOSTICS;
        let (failures, unsynced, platform) = self.sync(limit.saturating_sub(problems.len()));
        let durable = unsynced == 0 && platform;
        let dropped = self.dropped + (unsynced - failures.len());
        problems.extend(failures);
        // Every problem counts toward the limit; past it, the last place
        // goes to one that says how many more there were.
        if dropped + problems.len() > limit {
            let more = dropped + problems.len() - (limit - 1);
            problems.truncate(limit - 1);
            problems.push(diagnostic::file(
                ".",
                Code::Limit.as_str(),
                format!("{more} more problem(s) are not reported"),
            ));
        }
        if applied && problems.is_empty() {
            Ok(Published { durable: platform })
        } else {
            Err(PublishError {
                applied,
                durable,
                cleaned,
                problems,
            })
        }
    }

    /// Syncs every directory whose entries changed. Returns up to `room`
    /// of the failures, how many there were, and whether the platform could
    /// sync every directory.
    fn sync(&mut self, room: usize) -> (Vec<Diagnostic>, usize, bool) {
        let mut failures = Vec::new();
        let mut failed = 0;
        let mut durable = true;
        for path in std::mem::take(&mut self.changed) {
            let failure = self.sync_one(&path, &mut durable);
            if let Some(failure) = failure {
                failed += 1;
                if failures.len() < room {
                    failures.extend(failure);
                }
            }
        }
        (failures, failed, durable)
    }

    /// Syncs one directory; returns why it failed, if it did.
    fn sync_one(&mut self, path: &str, durable: &mut bool) -> Option<Vec<Diagnostic>> {
        #[cfg(test)]
        if FAIL_SYNC.with(std::cell::Cell::get) {
            return Some(problem(path, Code::Io, "injected sync failure"));
        }
        match self.get(path, None) {
            Ok(Some(directory)) => match directory.sync() {
                Ok(synced) => {
                    *durable &= synced;
                    None
                }
                Err(error) => Some(io(path, &error)),
            },
            Ok(None) => None,
            Err(error) => Some(io(path, &error)),
        }
    }
}

/// A leftover the cleanup could not remove: by hand, unless its removal
/// took effect and only waits for another program to close it, as on
/// Windows on some file systems.
fn unremoved(path: &str, error: &AccessError) -> Diagnostic {
    let message = if error.removal_pending() {
        "is removed once another program that has it open closes it; there is nothing to do"
            .to_owned()
    } else {
        format!("could not be removed ({error}); remove it by hand")
    };
    diagnostic::file(path, Code::Io.as_str(), message)
}

/// What publishing read of the files it changes and of the directories
/// that hold them, checked again just before anything is renamed.
#[derive(Default)]
struct Known {
    /// Each changed file as it was, `None` where there was none: a file
    /// written there keeps this access, and a failed publish restores it.
    files: BTreeMap<String, Option<Access>>,
    /// Every directory there was above each changed file, up to the root.
    /// A new file gets the access the nearest gives new files, and a new
    /// directory its access.
    directories: BTreeMap<String, Access>,
    /// Who may reach the files and directories read: one audience, which
    /// every file staged must have too.
    audience: Option<Audience>,
}

impl Known {
    /// The access of the nearest directory above `path` that was there.
    fn nearest(&self, path: &str) -> Option<&Access> {
        let mut directory = split(path).0;
        loop {
            if let Some(access) = self.directories.get(directory) {
                return Some(access);
            }
            if directory.is_empty() {
                return None;
            }
            directory = split(directory).0;
        }
    }

    /// The access a new file at `path` gets, from the nearest directory
    /// above it that was there.
    fn new_file(&self, path: &str) -> Option<Access> {
        self.nearest(path).map(Access::new_file)
    }

    /// The access the directories made for a file at `path` get.
    fn new_directory(&self, path: &str) -> Option<&Access> {
        self.nearest(path)
    }
}

/// `name` in the directory `directory`, the root when empty.
fn joined(directory: &str, name: &str) -> String {
    if directory.is_empty() {
        name.to_owned()
    } else {
        format!("{directory}/{name}")
    }
}

fn shown(path: &str) -> &str {
    if path.is_empty() { "." } else { path }
}

/// Reads the access of every file the plan changes and of every directory
/// above each, up to the root, and checks that they all have the same
/// audience, where the platform compares them. A transaction moves content
/// between the files it changes, a renamed file's or a moved object's, and
/// its inverse recreates deleted files, and directories pruned since, with
/// the access the directory above them gives; so no file may be readable
/// by anyone another is not.
fn survey(
    directories: &mut Directories<'_>,
    changed: &[&FileChange],
) -> Result<Known, Vec<Diagnostic>> {
    let mut known = Known::default();
    for file in changed {
        let (parent, name) = split(&file.path);
        let existing = match directories.get(parent, None) {
            Ok(Some(directory)) => directory.access(name),
            Ok(None) => Ok(None),
            Err(error) => Err(error),
        }
        .map_err(|error| io(&file.path, &error))?;
        known.files.insert(file.path.clone(), existing);
        // Each directory above, up to the root or one already read.
        let mut directory = parent;
        while !known.directories.contains_key(directory) {
            let found = match directories.get(directory, None) {
                Ok(Some(handle)) => handle.own_access().map(Some),
                Ok(None) => Ok(None),
                Err(error) => Err(error),
            }
            .map_err(|error| io(shown(directory), &error))?;
            if let Some(access) = found {
                known.directories.insert(directory.to_owned(), access);
            }
            if directory.is_empty() {
                break;
            }
            directory = split(directory).0;
        }
    }
    let mut audiences = known
        .files
        .iter()
        .filter_map(|(path, access)| Some((path.as_str(), access.as_ref()?.audience(false))))
        .chain(
            known
                .directories
                .iter()
                .map(|(path, access)| (shown(path), access.audience(true))),
        );
    // A mode whose classes do not nest, such as 0604, lets who may read
    // depend on who owns the entry, and a replacement is owned by the user
    // applying, so it is refused.
    let unnested = known
        .files
        .iter()
        .filter_map(|(path, access)| Some((path.as_str(), access.as_ref()?, false)))
        .chain(
            known
                .directories
                .iter()
                .map(|(path, access)| (shown(path), access, true)),
        )
        .find(|(_, access, directory)| !access.nested(*directory));
    if let Some((path, _, directory)) = unnested {
        return Err(problem(
            path,
            Code::Io,
            format!(
                "its mode lets others {} what it denies its group, or its group what it denies its owner, so who may is up to who owns it, which publishing would change",
                if directory { "search" } else { "read" }
            ),
        ));
    }
    if let Some((first, expected)) = audiences.next() {
        if let Some((other, _)) = audiences.find(|(_, found)| *found != expected) {
            return Err(problem(
                other,
                Code::Io,
                format!(
                    "{other} and {first} can be reached by different users; the files a transaction changes must be readable, and the directories above them searchable, by the same classes, by the same group where only the group may, by the same owner where not everyone may, and under the same labels"
                ),
            ));
        }
        known.audience = Some(expected);
    }
    Ok(known)
}

/// The first directory, among the root and those there are above each
/// changed file, that is on a file system whose access control lists
/// publishing does not read, and that file system's name.
fn foreign(
    directories: &mut Directories<'_>,
    changed: &[&FileChange],
) -> Result<Option<(String, String)>, Vec<Diagnostic>> {
    let mut seen = BTreeSet::new();
    let mounts = Mounts::read();
    for file in changed {
        let mut directory = split(&file.path).0;
        while seen.insert(directory.to_owned()) {
            #[cfg(test)]
            if let Some((path, name)) = FOREIGN.with(std::cell::Cell::get)
                && path == directory
            {
                return Ok(Some((directory.to_owned(), name.to_owned())));
            }
            let found = match directories.get(directory, None) {
                Ok(Some(handle)) => handle.unchecked_file_system(&mounts),
                Ok(None) => Ok(None),
                Err(error) => Err(error),
            }
            .map_err(|error| io(shown(directory), &error))?;
            if let Some(name) = found {
                return Ok(Some((directory.to_owned(), name)));
            }
            if directory.is_empty() {
                break;
            }
            directory = split(directory).0;
        }
    }
    Ok(None)
}

/// On Linux, refuses a tree on a file system whose access control lists
/// publishing does not read, unless the caller accepts that with
/// `unchecked_access`.
fn refuse_foreign(
    directories: &mut Directories<'_>,
    changed: &[&FileChange],
    unchecked_access: bool,
) -> Result<(), Vec<Diagnostic>> {
    if unchecked_access {
        return Ok(());
    }
    match foreign(directories, changed)? {
        None => Ok(()),
        Some((directory, name)) => Err(problem(
            shown(&directory),
            Code::Io,
            format!(
                "{}; it is refused unless the caller accepts that with unchecked access, so nothing was written",
                foreign_message(&directory, &name)
            ),
        )),
    }
}

/// What is not checked in a directory on a file system whose access
/// control lists publishing does not read.
fn foreign_message(directory: &str, name: &str) -> String {
    format!(
        "{} is on a file system publishing does not check ({name}): it checks only the local ones whose access control lists it reads (ext2, ext3, ext4, XFS, Btrfs, tmpfs, F2FS, ZFS and bcachefs), told by their mounts, so {UNKEPT_LISTS}",
        shown(directory)
    )
}

/// Checks that the access publishing read is still what is on disk, so
/// that no file is published with access that changed since.
fn check_access(directories: &mut Directories<'_>, known: &Known) -> Result<(), Vec<Diagnostic>> {
    let changed = |path: &str| {
        problem(
            shown(path),
            Code::Conflict,
            "its permissions or owner changed while the transaction was being applied; nothing was written",
        )
    };
    for (path, before) in &known.files {
        let (parent, name) = split(path);
        let now = match directories.get(parent, None) {
            Ok(Some(directory)) => directory.access(name),
            Ok(None) => Ok(None),
            Err(error) => Err(error),
        }
        .map_err(|error| io(path, &error))?;
        if now != *before {
            return Err(changed(path));
        }
    }
    for (path, before) in &known.directories {
        let now = match directories.get(path, None) {
            Ok(Some(directory)) => directory.own_access().map(Some),
            Ok(None) => Ok(None),
            Err(error) => Err(error),
        }
        .map_err(|error| io(shown(path), &error))?;
        if now.as_ref() != Some(before) {
            return Err(changed(path));
        }
    }
    Ok(())
}

/// Stages every new file: one written where a file is with that file's
/// access, a new one with what a new file there gets. Beside each deleted
/// file an empty file is staged too, as its inverse would make it: a
/// deleted file must be one its inverse can make again, with the access,
/// labels and list it had. That file goes with the deleted one. On failure
/// removes every staging file it wrote, the failed one included, and the
/// directories it created.
fn stage_all<'f>(
    directories: &mut Directories<'_>,
    known: &Known,
    changed: &[&'f FileChange],
) -> Result<Vec<&'f str>, PublishError> {
    let mut staged = Vec::new();
    for file in changed {
        let (access, text) = match (&file.after, known.files.get(&file.path)) {
            (Some(text), Some(Some(access))) => (Some(*access), text.as_bytes()),
            (Some(text), _) => (known.new_file(&file.path), text.as_bytes()),
            (None, Some(Some(_))) => (known.new_file(&file.path), &b""[..]),
            (None, _) => continue,
        };
        // A file made where there was none, or made again by an inverse,
        // gets the label the system's policy gives its name, which renaming
        // would not give it.
        let new = file.after.is_none() || !matches!(known.files.get(&file.path), Some(Some(_)));
        staged.push(file.path.as_str());
        // Writing removes whatever was at the staging name first, so the
        // directory may change even if the write fails.
        directories.changed.insert(split(&file.path).0.to_owned());
        let (parent, name) = split(&file.path);
        let result = directories
            .get(parent, known.new_directory(&file.path))
            .and_then(|directory| {
                let directory =
                    directory.ok_or_else(|| AccessError::Unexpected(file.path.clone()))?;
                if new {
                    directory.check_final_name(&staging_name(name), name)?;
                }
                directory.write(&staging_name(name), access.as_ref(), text)?;
                // The new inode must have no access publishing could not
                // keep, such as a list or label the system gave it.
                let given = directory.access(&staging_name(name))?;
                // Each staged file must be readable by the users who may
                // read the files and search the directories the transaction
                // changes: one replacing a file, by those who could read
                // it; beside a deleted file, the one its inverse would make
                // again, too; and a new file as well, so that a later
                // transaction, its inverse among them, can change it. The
                // owner it gets, the user applying, counts where not
                // everyone may read.
                let expected = known.audience.or_else(|| match known.files.get(&file.path) {
                    Some(Some(before)) => Some(before.audience(false)),
                    _ => access.map(|access| access.audience(false)),
                });
                if let (Some(given), Some(expected)) = (given, expected)
                    && given.audience(false) != expected
                {
                    return Err(AccessError::Io(
                        file.path.clone(),
                        std::io::Error::new(
                            std::io::ErrorKind::Unsupported,
                            match (&file.before, &file.after) {
                                (_, None) => "a file made here again, as its inverse would make it, could be read by other users than this one",
                                (None, Some(_)) => "a file made here could be read by other users than the files and directories the transaction changes, such as by being this user's, or by the read bits its directory gives new files, so no transaction could change it again",
                                (Some(_), Some(_)) => "the file written here could be read by other users than the one it replaces, such as by being another user's",
                            },
                        ),
                    ));
                }
                Ok(())
            });
        if let Err(error) = result {
            discard(directories, &staged);
            directories.remove_created();
            return Err(directories
                .outcome(false, io(&file.path, &error))
                .err()
                .unwrap_or_else(|| not_applied(Vec::new())));
        }
    }
    Ok(staged)
}

/// Checks that every file is as it was planned.
fn check_again(root: &SourceRoot, files: &[FileChange]) -> Result<(), Vec<Diagnostic>> {
    let limit =
        u64::try_from(tilewright_jsonc::Limits::default().max_input_bytes).unwrap_or(u64::MAX);
    for file in files {
        let changed = || {
            problem(
                &file.path,
                Code::Conflict,
                "the file changed while the transaction was being applied; nothing was written",
            )
        };
        let current = match root.read(&file.path, limit) {
            Ok(current) => current,
            // A file grown past what can be read, or replaced by a link,
            // a directory or a special file, changed too.
            Err(AccessError::TooLarge(_) | AccessError::Link(_) | AccessError::Unexpected(_)) => {
                return Err(changed());
            }
            Err(error) => return Err(io(&file.path, &error)),
        };
        let found = current.map(|bytes| {
            use sha2::Digest as _;
            <[u8; 32]>::from(sha2::Sha256::digest(&bytes))
        });
        if found != digest(file.before.as_deref()) {
            return Err(changed());
        }
    }
    Ok(())
}

/// Whether Windows takes a path component for a device: `CON`, `PRN`,
/// `AUX`, `NUL`, `COM0` to `COM9` or `LPT0` to `LPT9`, in any case and with
/// any extension, and with spaces before it.
pub(crate) fn device_name(component: &str) -> bool {
    let stem = component
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_lowercase();
    match stem.as_bytes() {
        [b'c', b'o', b'n'] | [b'p', b'r', b'n'] | [b'a', b'u', b'x'] | [b'n', b'u', b'l'] => true,
        [b'c', b'o', b'm', digit] | [b'l', b'p', b't', digit] => digit.is_ascii_digit(),
        _ => false,
    }
}

impl Plan {
    /// What publishing this plan would not check, which it refuses unless
    /// the caller accepts it with [`PublishOptions::unchecked_access`], in
    /// words for the caller to show its user: [`UNCHECKED_ACCESS`] on macOS
    /// and Windows, and on Linux, where the tree, or a directory above a
    /// file the plan changes, is on a file system other than the local
    /// ones whose access control lists publishing reads (ext2, ext3, ext4,
    /// XFS, Btrfs, tmpfs, F2FS, ZFS and bcachefs, each told by the type of
    /// its mount in `/proc/self/mountinfo` and its `statfs` magic number),
    /// that, naming the file system, or why it could not be told: overlayfs
    /// and other stacked, network and host-shared file systems need
    /// consent. `None` when publishing checks everything, or is not
    /// supported here. Ask before writing the inverse, so that a refusal
    /// writes nothing.
    ///
    /// # Errors
    /// The `tx.io` or `tx.path` diagnostics of a directory that could not
    /// be read.
    pub fn unchecked_access(&self) -> Result<Option<String>, Vec<Diagnostic>> {
        if !PUBLISH_SUPPORTED {
            return Ok(None);
        }
        if let Some(unchecked) = UNCHECKED_ACCESS {
            return Ok(Some(unchecked.to_owned()));
        }
        let mut directories = Directories::new(&self.source);
        let changed: Vec<&FileChange> =
            self.files.iter().filter(|file| file.is_changed()).collect();
        Ok(foreign(&mut directories, &changed)?
            .map(|(directory, name)| foreign_message(&directory, &name)))
    }

    /// A file of the plan whose path another file system could take for
    /// another's: two that differ only in the case of their letters, which
    /// macOS and Windows by default take for one file, or one with a
    /// component that ends in a dot or a space, which Windows drops; and on
    /// Windows one with a component that names a device.
    fn path_aliases(&self) -> Option<Vec<Diagnostic>> {
        let mut seen: BTreeMap<String, &str> = BTreeMap::new();
        for file in &self.files {
            if file
                .path
                .split('/')
                .any(|component| component.ends_with(['.', ' ']))
            {
                return Some(problem(
                    &file.path,
                    Code::Path,
                    "a component of the path ends in a dot or a space, which Windows drops from a name; nothing was written",
                ));
            }
            if cfg!(windows) && file.path.split('/').any(device_name) {
                return Some(problem(
                    &file.path,
                    Code::Path,
                    "a component of the path names a device on Windows, such as CON or NUL, whatever its extension; nothing was written",
                ));
            }
            // Every prefix, so that two directories made for different files
            // cannot be one.
            for (end, _) in file
                .path
                .match_indices('/')
                .chain(std::iter::once((file.path.len(), "")))
            {
                let prefix = &file.path[..end];
                if let Some(other) = seen.insert(prefix.to_ascii_lowercase(), prefix)
                    && other != prefix
                {
                    return Some(problem(
                        &file.path,
                        Code::Path,
                        format!(
                            "{prefix} and {other} differ only in case, which some file systems do not tell apart; nothing was written"
                        ),
                    ));
                }
            }
        }
        None
    }

    /// Checks that each file of the plan, and each directory on its way,
    /// that is on disk has there exactly the name the plan gives it. A file
    /// system that ignores case, as macOS and Windows do by default, finds
    /// `TREE.jsonc` for `tree.jsonc`, which validation, keyed by name, would
    /// take for another file. Where no entry has the exact name, the file
    /// system is asked whether it finds one by it, by its own rules of case
    /// and spelling. Each directory is listed once, and its entries counted
    /// as a load counts them: below `planes/` and `defs/`, which a load
    /// lists, against the load's entry budget and without the entries the
    /// plan's own files take the place of, so that a plan whose load fitted
    /// fits here too; the root and the directories a load reads files from
    /// without listing them, such as `profile/`, against a budget of their
    /// own as large, and one more for the lock file publishing made in the
    /// root on Windows.
    fn named_exactly(&self, root: &SourceRoot) -> Result<(), Vec<Diagnostic>> {
        let overlay = self.overlay();
        let mut listed: BTreeMap<String, Option<BTreeSet<String>>> = BTreeMap::new();
        let mut loaded = self.load.maximum_entries;
        let mut elsewhere = self.load.maximum_entries.saturating_add(1);
        for file in &self.files {
            let mut directory = String::new();
            for component in file.path.split('/') {
                if !listed.contains_key(&directory) {
                    let listed_by_load = ["planes", "defs"]
                        .iter()
                        .any(|top| directory == *top || directory.starts_with(&format!("{top}/")));
                    let budget = if listed_by_load {
                        &mut loaded
                    } else {
                        &mut elsewhere
                    };
                    let too_many = || {
                        problem(
                            shown(&directory),
                            Code::Limit,
                            if directory.is_empty() {
                                "the root has more entries than a load may read"
                            } else if listed_by_load {
                                "the directories on the way to the files have more entries than a load reads"
                            } else {
                                "with the root, the directories on the way to the files that a load does not list have more entries than a load may read"
                            },
                        )
                    };
                    // The plan's own entries here, which take the place of
                    // whatever is on disk at their names.
                    let prefix = if directory.is_empty() {
                        String::new()
                    } else {
                        format!("{directory}/")
                    };
                    let own = |name: &str| overlay.contains_key(&format!("{prefix}{name}"));
                    let owned = overlay
                        .range(prefix.clone()..)
                        .map_while(|(key, _)| key.strip_prefix(prefix.as_str()))
                        .filter(|rest| !rest.contains('/'))
                        .count();
                    let names = root
                        .names(&directory, budget.saturating_add(owned))
                        .map_err(|error| match error {
                            AccessError::TooLarge(_) => too_many(),
                            other => io(shown(&directory), &other),
                        })?;
                    let names = match names {
                        Some((names, count)) => {
                            let counted =
                                count - names.iter().filter(|name| own(name.as_str())).count();
                            if counted > *budget {
                                return Err(too_many());
                            }
                            *budget -= counted;
                            Some(names)
                        }
                        None => None,
                    };
                    listed.insert(directory.clone(), names);
                }
                // Nothing is on disk from a missing directory on.
                let Some(Some(names)) = listed.get(&directory) else {
                    break;
                };
                let path = joined(&directory, component);
                if !names.contains(component) {
                    // No entry has the name, but the file system may still
                    // find one by it, by its own rules of case and spelling.
                    if root.exists(&path).map_err(|error| io(&path, &error))? {
                        let other = names
                            .iter()
                            .find(|name| name.eq_ignore_ascii_case(component))
                            .map_or_else(|| "another name".to_owned(), Clone::clone);
                        return Err(problem(
                            &file.path,
                            Code::Path,
                            format!(
                                "{path} is named {other} on disk; paths that the file system takes for one may name one file, so nothing was written"
                            ),
                        ));
                    }
                    break;
                }
                directory = path;
            }
        }
        Ok(())
    }

    /// Validates the tree with the plan's files again, and its terrain
    /// addresses against it, since files the plan did not read may have
    /// changed since it was made. The world the plan validated is the
    /// base, so only files changed since then are parsed again; every file
    /// is read and hashed (see [`tilewright_source::load_next`]).
    fn validate_again(&self, root: &SourceRoot) -> Result<(), Vec<Diagnostic>> {
        let world = tilewright_source::load_next(root, &self.load, &self.world, &self.overlay())?;
        let limit = crate::limits::DIAGNOSTICS;
        let mut problems: Vec<Diagnostic> = self
            .terrain
            .iter()
            .filter_map(|(plane, grid, at)| {
                crate::terrain_problem(&world, plane, grid).map(|message| Diagnostic {
                    message,
                    ..at.clone()
                })
            })
            .take(limit)
            .collect();
        // The last place goes to a note that there are more.
        if problems.len() == limit {
            problems.truncate(limit - 1);
            let name = problems[0].path.clone();
            problems.push(diagnostic::file(
                &name,
                Code::Limit.as_str(),
                format!(
                    "more than {} problems; the rest are not reported",
                    limit - 1
                ),
            ));
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems)
        }
    }

    /// Writes the plan's files with the default [`PublishOptions`], which
    /// refuse wherever [`Plan::unchecked_access`] names something publishing
    /// does not check: on macOS and Windows, and on Linux on any file system
    /// but the local ones whose access control lists it reads. See
    /// [`Plan::publish_with`].
    ///
    /// # Errors
    /// As [`Plan::publish_with`].
    pub fn publish(&self) -> Result<Published, PublishError> {
        self.publish_with(&PublishOptions::default())
    }

    /// Writes the plan's files. The root's lock is held throughout. Every
    /// file the plan touched or consulted must still be as it was planned,
    /// and the tree with the plan's files must still validate, since files
    /// the plan did not touch may have changed since it was made. A
    /// directory deleting files emptied is removed, unless its mode or group
    /// is not that of the directory above it, which an inverse would give
    /// it: then it is left, empty.
    ///
    /// # Errors
    /// Returns a [`PublishError`]. With nothing written: a `tx.conflict`
    /// diagnostic when a file changed or another edit holds the lock, the
    /// loader's diagnostics when the result no longer validates, and `tx.io`
    /// or `tx.path` ones when staging fails. A failure while renaming
    /// restores the files already published and names any it could not.
    /// Cleanup that could not be done and directories that could not be
    /// synced are reported too, with `cleaned` or `durable` unset, whether
    /// or not every file was published. Where [`PUBLISH_SUPPORTED`] is
    /// false, publishing is refused with a `tx.io` diagnostic; so it is
    /// where [`Plan::unchecked_access`] names what is not checked and
    /// `options` do not accept it; and a plan with a path that another
    /// file system could take for another's (two that differ only in case,
    /// a component ending in a dot or a space, on Windows a device name, or
    /// a name the file system finds otherwise named on disk) with a
    /// `tx.path` one. Each time nothing is written.
    pub fn publish_with(&self, options: &PublishOptions) -> Result<Published, PublishError> {
        if !PUBLISH_SUPPORTED {
            return Err(not_applied(problem(".", Code::Io, UNSUPPORTED)));
        }
        if let Some(unchecked) = UNCHECKED_ACCESS
            && !options.unchecked_access
        {
            return Err(not_applied(problem(
                ".",
                Code::Io,
                format!(
                    "publishing here does not check everything ({unchecked}); it is refused unless the caller accepts that with unchecked access, so nothing was written"
                ),
            )));
        }
        if let Some(problems) = self.path_aliases() {
            return Err(not_applied(problems));
        }
        let root = &self.source;
        let _lock = root.lock().map_err(|error| {
            not_applied(match error {
                AccessError::Locked => problem(".", Code::Conflict, error.to_string()),
                other => io(".", &other),
            })
        })?;
        if let Err(problems) = self.named_exactly(root) {
            return Err(not_applied(problems));
        }
        let mut directories = Directories::new(root);
        // Files are written first and removed last, so that whatever stops
        // a publish halfway, a renamed file is never only removed.
        let mut changed: Vec<&FileChange> =
            self.files.iter().filter(|file| file.is_changed()).collect();
        changed.sort_by_key(|file| file.after.is_none());
        let surveyed = refuse_foreign(&mut directories, &changed, options.unchecked_access)
            .and_then(|()| survey(&mut directories, &changed));
        let known = match surveyed {
            Ok(known) => known,
            Err(problems) => return directories.outcome(false, problems),
        };
        let staged = stage_all(&mut directories, &known, &changed)?;

        #[cfg(test)]
        if let Some(hook) = BEFORE_CHECK.with(|hook| hook.borrow_mut().take()) {
            hook();
        }

        let checked = check_again(root, &self.files).and_then(|()| self.validate_again(root));
        // Last, as close to publishing as can be: the access the staged
        // files were given must still be what it came from.
        let checked = checked.and_then(|()| check_access(&mut directories, &known));
        if let Err(problems) = checked {
            discard(&mut directories, &staged);
            directories.remove_created();
            return directories.outcome(false, problems);
        }
        let mut published: Vec<&FileChange> = Vec::new();
        for (step, file) in changed.iter().enumerate() {
            let (parent, name) = split(&file.path);
            let result = publish_one(
                &mut directories,
                parent,
                name,
                file.after.is_some(),
                step,
                &mut published,
                file,
            );
            if let Err(error) = result {
                let unrestored = roll_back(&mut directories, &known, &published);
                discard(&mut directories, &staged);
                directories.remove_created();
                let message = if unrestored.is_empty() {
                    format!("{error}; every file published before it was restored")
                } else {
                    format!(
                        "{error}; restoring failed for: {}; apply the inverse to restore the rest",
                        diagnostic::listed(unrestored.into_iter())
                    )
                };
                return directories.outcome(false, problem(&file.path, Code::Io, message));
            }
        }
        // Staging files left beside the files of this plan by an earlier,
        // interrupted apply go too, and the directories deleting files
        // emptied.
        for file in &self.files {
            // Beside a file that is not there, such a staging file may have
            // been all its directories held.
            if directories.clean(&staging_path(&file.path), false) && file.after.is_none() {
                directories.prune(&file.path);
            }
        }
        for file in &changed {
            if file.after.is_none() {
                directories.prune(&file.path);
            }
        }
        directories.outcome(true, Vec::new())
    }
}

/// Publishes one file: renames its staged text into place, or removes it.
/// The file is recorded as published as soon as its target changed, and a
/// deleted one just before it is removed.
fn publish_one<'f>(
    directories: &mut Directories<'_>,
    parent: &str,
    name: &str,
    write: bool,
    step: usize,
    published: &mut Vec<&'f FileChange>,
    file: &'f FileChange,
) -> Result<(), AccessError> {
    #[cfg(test)]
    if FAIL_STEP.with(std::cell::Cell::get) == Some(step) {
        return Err(AccessError::Io(
            name.to_owned(),
            std::io::Error::other("injected failure"),
        ));
    }
    let _ = step;
    if write {
        let Some(directory) = directories.get(parent, None)? else {
            return Err(AccessError::Unexpected(parent.to_owned()));
        };
        directory.rename(&staging_name(name), name)?;
    } else {
        // The staging file beside it, the empty one staged to check its
        // access or one left by an interrupted apply, goes first, so that
        // failing to remove it leaves the target untouched; its removal is
        // recorded to sync whatever happens next. The target's access was
        // noted, and checked, before publishing began.
        // A failure here is reported once, by the cleanup that follows.
        directories.remove(&staging_path(&file.path), false)?;
        let Some(directory) = directories.get(parent, None)? else {
            return Err(AccessError::Unexpected(parent.to_owned()));
        };
        let removed = directory.remove_file(name);
        // A removal that failed and left the file as it was is not rolled
        // back; one that took effect, or that Windows left pending while
        // another program has the file open, is.
        let untouched = match &removed {
            Ok(_) => false,
            Err(error) => !error.removal_pending() && matches!(directory.access(name), Ok(Some(_))),
        };
        if !untouched {
            published.push(file);
            directories.changed.insert(parent.to_owned());
        }
        removed?;
        return Ok(());
    }
    published.push(file);
    directories.changed.insert(parent.to_owned());
    Ok(())
}

/// Removes the staging files of `staged`.
fn discard(directories: &mut Directories<'_>, staged: &[&str]) {
    for path in staged {
        directories.clean(&staging_path(path), false);
    }
}

/// Restores published files from their text before, each with the access
/// it had; returns the paths that could not be restored.
fn roll_back<'f>(
    directories: &mut Directories<'_>,
    known: &Known,
    published: &[&'f FileChange],
) -> Vec<&'f str> {
    let mut unrestored = Vec::new();
    for file in published.iter().rev() {
        let (parent, name) = split(&file.path);
        let restored = match &file.before {
            Some(text) => {
                let access = known.files.get(&file.path).copied().flatten();
                directories
                    .get(parent, known.new_directory(&file.path))
                    .and_then(|directory| {
                        let directory =
                            directory.ok_or_else(|| AccessError::Unexpected(parent.to_owned()))?;
                        directory.write(&staging_name(name), access.as_ref(), text.as_bytes())?;
                        // Restored only with no access beyond its mode bits,
                        // and for the users who could read it.
                        let given = directory.access(&staging_name(name))?;
                        if let (Some(given), Some(access)) = (given, access)
                            && given.audience(false) != access.audience(false)
                        {
                            return Err(AccessError::Io(
                                file.path.clone(),
                                std::io::Error::new(
                                    std::io::ErrorKind::Unsupported,
                                    "restored, it could be read by other users than before",
                                ),
                            ));
                        }
                        directory.rename(&staging_name(name), name)
                    })
            }
            None => directories.get(parent, None).and_then(|directory| {
                directory
                    .ok_or_else(|| AccessError::Unexpected(parent.to_owned()))?
                    .remove_file(name)
                    .map(|_| ())
            }),
        };
        directories.changed.insert(parent.to_owned());
        if restored.is_err() {
            unrestored.push(file.path.as_str());
            // A staging file the failed restore left goes, or is reported.
            directories.clean(&staging_path(&file.path), false);
        }
    }
    unrestored
}
