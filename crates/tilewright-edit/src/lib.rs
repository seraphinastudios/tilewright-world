// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Transactions over Tilewright world sources (`docs/spec/TRANSACTIONS.md`).
//!
//! A transaction is a document of operations against a base revision of a
//! source tree. Operations address content by identity: tiles by plane,
//! layer and position, objects by their place among a tile's objects or by
//! their uid, values by document path and pointer. Chunks are not named;
//! files are created and removed as content appears and disappears.
//!
//! [`plan`] carries a transaction out in memory: every edit is a lossless
//! span edit, the result is validated with the normal loader, and nothing is
//! written. The [`Plan`] holds the edited files, the validated world, the
//! transaction sealed with base and result digests, and its exact inverse.
//! [`Plan::publish`] writes it: under the root's lock it stages each file
//! beside its target, checks the files and validates the result again, and
//! renames the staged files into place, restoring what it published if a
//! later step fails. Each file changes atomically; the set of files does
//! not, so the inverse is also the way to repair an interrupted apply.
//! Where publishing does not check everything, as [`Plan::unchecked_access`]
//! says (on macOS and Windows, and on Linux on any file system but the
//! local ones whose access control lists it reads, overlayfs and file
//! systems it cannot tell included), it is refused unless
//! the caller accepts that with [`Plan::publish_with`] and
//! [`PublishOptions::unchecked_access`]. Ask before writing the inverse.
//!
//! That the inverse is a valid transaction does not mean it can be carried
//! out: it may read, do or record more than the transaction did.
//! [`Plan::check_undo`] carries it out in memory on the tree the plan
//! leaves, then its own inverse on the tree that leaves, and so on until
//! undo and redo settle, with every check planning makes except
//! validation, so that a caller that keeps inverses for undo can refuse,
//! before saving it, a step whose undo or redo would pass a limit.
//!
//! ```no_run
//! use std::path::Path;
//! use tilewright_edit::{Options, Transaction, plan};
//!
//! let text = std::fs::read_to_string("place-tree.jsonc").unwrap();
//! let transaction = Transaction::parse("place-tree.jsonc", text).map_err(|problems| problems.len())?;
//! let plan = plan(Path::new("content"), &transaction, &Options::default())
//!     .map_err(|problems| problems.len())?;
//! // A step that could not be undone is refused before anything is
//! // written.
//! plan.check_undo().map_err(|problems| problems.len())?;
//! // Publishing that does not check everything is refused by default, so
//! // ask first, before writing anything.
//! if let Some(unchecked) = plan.unchecked_access().map_err(|problems| problems.len())? {
//!     eprintln!("not applied: publishing here does not check everything: {unchecked}");
//!     return Ok(());
//! }
//! // The inverse is the recovery record: written atomically and synced,
//! // before anything is published.
//! let durable = tilewright_edit::write_new(Path::new("undo.jsonc"), plan.inverse()).unwrap();
//! if !durable {
//!     eprintln!("the inverse's name may not be durable yet");
//! }
//! plan.publish().map_err(|error| error.problems.len())?;
//! # Ok::<(), usize>(())
//! ```

mod diagnostic;
mod engine;
mod limit;
mod operations;
mod publish;
mod render;
mod splice;
mod terrain;
mod transaction;
mod uids;

pub use limit::{Limit, LimitKind, LimitOrigin, Refusal};
pub use publish::{
    PUBLISH_CONFINED, PUBLISH_SUPPORTED, PublishError, PublishOptions, Published, UNCHECKED_ACCESS,
};
pub use transaction::{Digests, FORMAT, Transaction};

use engine::{Failure, Names, Primitive, Workspace};
use limit::Limit as FoundLimit;
use render::json_string;
use sha2::{Digest as _, Sha256};
use splice::Step;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};
use tilewright_jsonc::{Document, Limits, write_json_string};
use tilewright_source::{Diagnostic, LoadOptions, Overlay, SourceRoot, World};

/// Bounds on a transaction, enforced while it is read and carried out.
pub mod limits {
    /// Most operations in one transaction.
    pub const OPERATIONS: usize = 100_000;
    /// Most files one transaction touches, and most entries of `base` or
    /// `result`.
    pub const FILES: usize = 10_000;
    /// Most steps in a pointer.
    pub const POINTER: usize = 64;
    /// Most terrain cells in one transaction.
    pub const CELLS: usize = 1_000_000;
    /// Largest index in a pointer or address.
    pub const INDEX: usize = 250_000;
    /// Most bytes read from the files a transaction touches. A transaction
    /// that can resume has as much again for those it finds already at
    /// their result; while its base is checked, a file is read as far as
    /// both allowances left together, since which it counts against is
    /// known only once it is read.
    pub const READ_BYTES: u64 = 256 << 20;
    /// Most work, in bytes: each operation costs its own size, the size of
    /// each document it reads, once per operation, and the size of each
    /// edit it makes, which parses its file again. Whatever an operation
    /// does within a document is bounded by a constant times these sizes.
    pub const WORK: u64 = 4 << 30;
    /// Most diagnostics reported for one transaction.
    pub const DIAGNOSTICS: usize = 1_000;
}

/// The read and work budgets of planning a transaction, which can only be
/// tighter than [`limits::READ_BYTES`] and [`limits::WORK`]: the
/// [`Default`] is those limits, and each `with_` method sets one budget,
/// lowering a value above its limit to the limit.
///
/// [`plan_in_within`] plans within them, and the [`Plan`] keeps them, so
/// [`Plan::check_undo`] carries out each round within the same budgets. A
/// transaction refused under tighter budgets may still plan under the
/// default ones, as [`plan`] and the CLI use: tighter budgets bound what a
/// caller spends, not what the format allows. Whatever plans under tighter
/// budgets plans under the default ones, with the same result.
///
/// ```
/// use tilewright_edit::{Budgets, limits};
///
/// let budgets = Budgets::default().with_read_bytes(64 << 20).with_work(1 << 40);
/// assert_eq!(budgets.read_bytes(), 64 << 20);
/// assert_eq!(budgets.work(), limits::WORK); // lowered to the limit
/// assert_eq!(Budgets::default().read_bytes(), limits::READ_BYTES);
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Budgets {
    read_bytes: u64,
    work: u64,
}

impl Budgets {
    /// These budgets with at most `read_bytes` read from the files a
    /// transaction touches ([`limits::READ_BYTES`] at most).
    #[must_use]
    pub const fn with_read_bytes(self, read_bytes: u64) -> Self {
        Self {
            read_bytes: if read_bytes < limits::READ_BYTES {
                read_bytes
            } else {
                limits::READ_BYTES
            },
            ..self
        }
    }

    /// These budgets with at most `work` bytes of work ([`limits::WORK`]
    /// at most).
    #[must_use]
    pub const fn with_work(self, work: u64) -> Self {
        Self {
            work: if work < limits::WORK {
                work
            } else {
                limits::WORK
            },
            ..self
        }
    }

    /// Most bytes read from the files a transaction touches; see
    /// [`limits::READ_BYTES`].
    #[must_use]
    pub const fn read_bytes(&self) -> u64 {
        self.read_bytes
    }

    /// Most work, in bytes; see [`limits::WORK`].
    #[must_use]
    pub const fn work(&self) -> u64 {
        self.work
    }
}

impl Default for Budgets {
    fn default() -> Self {
        Self {
            read_bytes: limits::READ_BYTES,
            work: limits::WORK,
        }
    }
}

/// Stable diagnostic codes of transactions. Problems with the edited world
/// itself use the loader's codes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Code {
    /// The transaction document is malformed.
    Shape,
    /// A precondition failed: a base digest, an expected value, or the
    /// content an operation needs.
    Conflict,
    /// Replaying the transaction gives other bytes than its `result`.
    Result,
    /// A path a transaction may not touch, or a link in the way.
    Path,
    /// A bound of [`limits`] was exceeded.
    Limit,
    /// Reading or writing failed, or publishing is refused on this
    /// platform or for the access of the files.
    Io,
}

impl Code {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Shape => "tx.shape",
            Self::Conflict => "tx.conflict",
            Self::Result => "tx.result",
            Self::Path => "tx.path",
            Self::Limit => "tx.limit",
            Self::Io => "tx.io",
        }
    }
}

/// How to carry out a transaction.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Options {
    /// Bounds of the validating load.
    pub load: LoadOptions,
    /// Replay the operations on the tree as it is, ignoring the recorded
    /// `base` and `result`: the sealed transaction then records the new
    /// base. Operation preconditions still apply.
    pub rebase: bool,
}

/// One file a transaction touched or consulted.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileChange {
    pub path: String,
    /// The file before, `None` when absent.
    pub before: Option<String>,
    /// The file after, `None` when absent.
    pub after: Option<String>,
}

impl FileChange {
    #[must_use]
    pub fn is_changed(&self) -> bool {
        self.before != self.after
    }
}

/// SHA-256 of a file's bytes, or `None` for an absent file.
#[must_use]
pub fn digest(text: Option<&str>) -> Option<[u8; 32]> {
    text.map(|text| Sha256::digest(text.as_bytes()).into())
}

/// A transaction carried out in memory.
#[derive(Debug)]
pub struct Plan {
    root: PathBuf,
    /// The transaction's name, which its diagnostics use.
    name: String,
    /// The plane and grid of each terrain operation, checked again when
    /// publishing, with a conflict at the operation to report.
    terrain: Vec<(String, String, Diagnostic)>,
    /// The root opened while planning; publishing and validating again
    /// use it, not the path.
    source: SourceRoot,
    load: LoadOptions,
    /// The budgets it was planned within, which the undo check keeps.
    budgets: Budgets,
    files: Vec<FileChange>,
    world: World,
    sealed: String,
    inverse: String,
}

impl Plan {
    /// Every file the transaction touched or consulted, by path.
    #[must_use]
    pub fn files(&self) -> &[FileChange] {
        &self.files
    }

    /// The validated world after the transaction.
    #[must_use]
    pub const fn world(&self) -> &World {
        &self.world
    }

    /// The budgets it was planned within, which [`Plan::check_undo`]
    /// carries out each round within too.
    #[must_use]
    pub const fn budgets(&self) -> Budgets {
        self.budgets
    }

    /// The transaction with `base` and `result` recording the digests of
    /// every file it touched or consulted, before and after.
    #[must_use]
    pub fn sealed(&self) -> &str {
        &self.sealed
    }

    /// The inverse transaction: applied after this one, it restores every
    /// file byte for byte. [`Plan::check_undo`] checks that it can be
    /// carried out then.
    #[must_use]
    pub fn inverse(&self) -> &str {
        &self.inverse
    }

    /// The path supplied when the source root was opened, for display
    /// only. Publishing uses the retained [`SourceRoot`], not this path.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }
}

/// Writes `text` to a new file at `path` atomically: it is written beside
/// the target, synced and renamed into place, and an existing file is never
/// replaced. Returns whether the new name is durable too: `false` when its
/// directory could not be synced, as on platforms that cannot sync a
/// directory, where only the file's bytes are.
///
/// # Errors
/// Fails if `path` exists or cannot be written.
pub fn write_new(path: &Path, text: &str) -> std::io::Result<bool> {
    use std::io::Write as _;
    let directory = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    temporary.write_all(text.as_bytes())?;
    temporary.as_file().sync_all()?;
    temporary
        .persist_noclobber(path)
        .map_err(|error| error.error)?;
    // The file exists from here on; failing to sync its directory only
    // means its name may not be durable yet.
    #[cfg(unix)]
    return Ok(std::fs::File::open(directory)
        .and_then(|directory| directory.sync_all())
        .is_ok());
    #[cfg(not(unix))]
    Ok(false)
}

/// The name of the file a file is staged in beside its target.
#[must_use]
pub fn staging_name(name: &str) -> String {
    format!(".{name}.tilewright-tmp")
}

/// The tree as the plan leaves it, over the files on disk: every file it
/// touched or consulted, as it read or left it, and no staging file beside
/// any of them.
fn overlay(files: &[FileChange]) -> Overlay {
    // Every file the transaction read is validated as it read it, changed
    // or not, so that one snapshot is carried out and validated.
    let mut overlay = Overlay::new();
    for file in files {
        overlay.insert(file.path.clone(), file.after.clone());
        overlay.insert(staging_path(&file.path), None);
    }
    overlay
}

impl Plan {
    pub(crate) fn overlay(&self) -> Overlay {
        overlay(&self.files)
    }
}

/// The staging path of `path`.
pub(crate) fn staging_path(path: &str) -> String {
    match path.rsplit_once('/') {
        Some((directory, name)) => format!("{directory}/{}", staging_name(name)),
        None => staging_name(path),
    }
}

/// The problems of one plan, at spans of the transaction. The last place
/// of the diagnostic limit is kept for a note that there may be more.
struct Problems<'a> {
    name: &'a str,
    lines: diagnostic::Lines<'a>,
    found: Vec<(Diagnostic, Option<FoundLimit>)>,
    /// Whether a problem was dropped, or checking stopped, at the limit.
    more: bool,
}

impl<'a> Problems<'a> {
    fn new(transaction: &'a Transaction) -> Self {
        Self {
            name: &transaction.name,
            lines: diagnostic::Lines::new(transaction.text()),
            found: Vec::new(),
            more: false,
        }
    }

    fn report(&mut self, span: tilewright_jsonc::Span, failure: Failure) {
        if self.full() {
            return;
        }
        self.found.push((
            diagnostic::at(
                self.name,
                &self.lines,
                span.start,
                span.end,
                failure.code.as_str(),
                failure.message,
            ),
            failure.limit,
        ));
    }

    /// Whether no more problems are kept; checking should stop, and a note
    /// will say there may be more.
    fn full(&mut self) -> bool {
        let full = self.found.len() >= limits::DIAGNOSTICS - 1;
        self.more |= full;
        full
    }

    fn is_empty(&self) -> bool {
        self.found.is_empty()
    }

    /// The problems in order, with the note if there may be more.
    fn finish(self) -> Refusal {
        let mut found = self.found;
        limit::sort(&mut found);
        if self.more {
            found.push((more_note(self.name), Some(diagnostics_limit())));
        }
        Refusal::new(found)
    }
}

/// The limit on the diagnostics of one transaction.
fn diagnostics_limit() -> FoundLimit {
    FoundLimit::count(LimitKind::Diagnostics, limits::DIAGNOSTICS)
}

/// The note, in the last place of a transaction's problems, that there may
/// be more than are reported.
fn more_note(name: &str) -> Diagnostic {
    diagnostic::file(
        name,
        Code::Limit.as_str(),
        format!(
            "{} problems are reported, as many as may be; there may be more",
            limits::DIAGNOSTICS - 1
        ),
    )
}

/// Checks the recorded base. Returns the files already at their result,
/// which are done when every operation names one file: an interrupted
/// apply of such a transaction can be applied again.
fn check_base(
    workspace: &mut Workspace<'_>,
    transaction: &Transaction,
    problems: &mut Problems<'_>,
) -> BTreeSet<String> {
    let mut done = BTreeSet::new();
    let Some((span, base)) = &transaction.base else {
        return done;
    };
    let resumable = transaction.documents_only();
    workspace.set_resuming(resumable && transaction.result.is_some());
    for (path, expected) in base {
        if workspace.exhausted() || problems.full() {
            break;
        }
        if let Err(failure) = workspace.exists(path) {
            problems.report(*span, failure);
            continue;
        }
        let found = digest(
            workspace
                .entries
                .get(path)
                .and_then(|entry| entry.current.text()),
        );
        let result = transaction
            .result
            .as_ref()
            .and_then(|result| result.get(path));
        let is_done = found != *expected && resumable && result == Some(&found);
        if let Err(failure) = workspace.settle(path, is_done) {
            problems.report(*span, failure);
            continue;
        }
        if is_done {
            done.insert(path.clone());
        } else if found != *expected {
            problems.report(
                *span,
                Failure::conflict(format!(
                    "{path} has changed since the transaction's base; rebase the transaction"
                )),
            );
        }
    }
    workspace.set_resuming(false);
    done
}

/// Removes the chunks that tile operations left without content.
fn remove_empty_chunks(
    workspace: &mut Workspace<'_>,
    chunks: &BTreeSet<String>,
) -> Result<(), Failure> {
    for path in chunks {
        if workspace.exists(path)? && terrain::chunk_is_empty(workspace.document(path)?.root()) {
            workspace.delete(path)?;
        }
    }
    Ok(())
}

/// Checks that the transaction touched only files its base lists, and that
/// it gave the bytes its result records.
fn check_recorded(
    workspace: &Workspace<'_>,
    transaction: &Transaction,
    problems: &mut Problems<'_>,
) {
    if let Some((span, base)) = &transaction.base {
        for path in workspace.entries.keys() {
            if problems.full() {
                return;
            }
            if !base.contains_key(path) {
                problems.report(
                    *span,
                    Failure::conflict(format!(
                        "the transaction touches {path}, which its base does not list; rebase the transaction"
                    )),
                );
            }
        }
    }
    // Nothing more could be reported, so the result is not worth hashing.
    if problems.full() {
        return;
    }
    if let Some(result) = &transaction.result {
        let computed: Digests = workspace
            .entries
            .iter()
            .map(|(path, entry)| (path.clone(), digest(entry.current.text())))
            .collect();
        let differing: BTreeSet<&String> = computed
            .keys()
            .chain(result.keys())
            .filter(|path| computed.get(*path) != result.get(*path))
            .collect();
        if !differing.is_empty() {
            problems.report(
                transaction.document.root().span(),
                Failure {
                    code: Code::Result,
                    message: format!(
                        "replaying the transaction gives other bytes than its result records for {}",
                        diagnostic::listed(differing.iter().map(|path| path.as_str()))
                    ),
                    limit: None,
                },
            );
        }
    }
}

/// The terrain operations whose address `problem` finds wrong, reported
/// at the operation.
fn check_terrain_addresses(
    transaction: &Transaction,
    problem: impl Fn(&str, &str) -> Option<String>,
) -> Option<Refusal> {
    let mut problems = Problems::new(transaction);
    for operation in &transaction.operations {
        if problems.full() {
            break;
        }
        if let transaction::Action::TerrainSet { plane, grid, .. } = &operation.action
            && let Some(message) = problem(plane, grid)
        {
            problems.report(operation.span, Failure::conflict(message));
        }
    }
    if problems.is_empty() {
        None
    } else {
        Some(problems.finish())
    }
}

/// Why a terrain address does not name a grid of `world`, if it does not.
pub(crate) fn terrain_problem(world: &World, plane: &str, grid: &str) -> Option<String> {
    if !world.planes().contains_key(plane) {
        Some(format!("plane \"{plane}\" does not exist"))
    } else if grid != "height"
        && grid != "zone"
        && !world
            .profile()
            .ground_layers
            .iter()
            .any(|layer| layer == grid)
    {
        Some(format!(
            "\"{grid}\" is not a grid: name a ground layer of the profile, height or zone"
        ))
    } else {
        None
    }
}

/// The edited tree, loaded and with every terrain address checked against
/// it. A tree that does not load is reported with the loader's diagnostics;
/// a terrain operation that wrote cells where the tree has no such grid is
/// one reason it may not.
///
/// With a `base` world it is loaded with [`tilewright_source::load_next`],
/// which gives what [`tilewright_source::load_edited_in`] gives.
fn load_result(
    (source, base): (&SourceRoot, Option<&World>),
    load: &LoadOptions,
    transaction: &Transaction,
    files: &[FileChange],
) -> Result<World, Refusal> {
    let overlay = overlay(files);
    let world = match base {
        Some(base) => tilewright_source::load_next(source, load, base, &overlay),
        None => tilewright_source::load_edited_in(source, load, &overlay),
    }
    .map_err(Refusal::plain)?;
    match check_terrain_addresses(transaction, |plane, grid| {
        terrain_problem(&world, plane, grid)
    }) {
        None => Ok(world),
        Some(problems) => Err(problems),
    }
}

/// Carries out the operations in order. A failed one changes nothing and
/// is reported, and the rest are still carried out, until a budget is
/// spent or the diagnostic limit reached.
fn run_operations(
    workspace: &mut Workspace<'_>,
    transaction: &Transaction,
    done: &BTreeSet<String>,
    chunks: &mut BTreeSet<String>,
    problems: &mut Problems<'_>,
) {
    for operation in &transaction.operations {
        // Past a budget or the diagnostic limit, carrying on could only
        // cost more; what is reported already rejects the transaction.
        if workspace.exhausted() || problems.full() {
            break;
        }
        let finished = operation
            .action
            .document_path()
            .is_some_and(|path| done.contains(path));
        if finished {
            continue;
        }
        if let Err(failure) = workspace.begin(operation.span.len()) {
            problems.report(operation.span, failure);
            break;
        }
        if let Err(failures) = operations::run(workspace, transaction, operation, chunks) {
            workspace.roll_back();
            for (span, failure) in failures {
                problems.report(span, failure);
            }
        }
    }
}

/// The terrain addresses publishing checks again, each with a conflict at
/// its operation to report.
fn terrain_addresses(transaction: &Transaction) -> Vec<(String, String, Diagnostic)> {
    let lines = diagnostic::Lines::new(transaction.text());
    transaction
        .operations
        .iter()
        .filter_map(|operation| match &operation.action {
            transaction::Action::TerrainSet { plane, grid, .. } => Some((
                plane.clone(),
                grid.clone(),
                diagnostic::at(
                    &transaction.name,
                    &lines,
                    operation.span.start,
                    operation.span.end,
                    Code::Conflict.as_str(),
                    "",
                ),
            )),
            _ => None,
        })
        .collect()
}

/// Carries out `transaction` in memory on the tree at `source`, with the
/// files of `under` laid over it, and checks what it recorded, within
/// `budgets`. Messages use `names`. A `base` world, loaded before, saves
/// work when the uid index loads the tree.
fn carry_out<'r>(
    (source, under, base): (&'r SourceRoot, &'r Overlay, Option<&World>),
    names: Names,
    transaction: &Transaction,
    options: &Options,
    budgets: Budgets,
) -> Result<Workspace<'r>, Refusal> {
    let mut workspace = Workspace::new(source, under, names, budgets);
    let mut problems = Problems::new(transaction);
    let done = if options.rebase {
        BTreeSet::new()
    } else {
        check_base(&mut workspace, transaction, &mut problems)
    };
    // Uid addresses resolve through the world as loaded, and as the
    // operations go on to edit it.
    if problems.is_empty() && transaction.addresses_uids() {
        workspace.uids = Some(uids::Index::load((source, base), &options.load, under));
    }
    let mut chunks = BTreeSet::new();
    if problems.is_empty() {
        run_operations(
            &mut workspace,
            transaction,
            &done,
            &mut chunks,
            &mut problems,
        );
    }
    if problems.is_empty()
        && let Err(failure) = remove_empty_chunks(&mut workspace, &chunks)
    {
        problems.report(transaction.document.root().span(), failure);
    }
    if !options.rebase && problems.is_empty() {
        check_recorded(&workspace, transaction, &mut problems);
    }
    if problems.is_empty() {
        Ok(workspace)
    } else {
        Err(problems.finish())
    }
}

/// Every file the workspace touched or consulted, before and after.
fn file_changes(workspace: &Workspace<'_>) -> Vec<FileChange> {
    workspace
        .entries
        .iter()
        .map(|(path, entry)| FileChange {
            path: path.clone(),
            before: entry.base.clone(),
            after: entry.current.text().map(str::to_owned),
        })
        .collect()
}

/// What carrying a transaction out records: the transaction sealed, and
/// its inverse, as text and parsed.
struct Records {
    sealed: String,
    inverse: String,
    parsed_inverse: Transaction,
}

/// The sealed transaction and the inverse, each of which must be a
/// transaction within the limits.
fn records(
    transaction: &Transaction,
    workspace: &Workspace<'_>,
    files: &[FileChange],
    names: Names,
) -> Result<Records, Refusal> {
    let sealed = seal(transaction, files);
    // Past the size of a transaction, that size is the bound; a form that
    // does not parse for another reason has no one bound.
    let too_large = |what: &str, detail: &str, bound: Option<u64>| {
        Refusal::new(vec![(
            diagnostic::file(
                &transaction.name,
                Code::Limit.as_str(),
                format!(
                    "{what} would exceed the limits of a transaction{detail}; split the transaction"
                ),
            ),
            Some(FoundLimit::library(LimitKind::Records, bound)),
        )])
    };
    let size = u64::try_from(Limits::default().max_input_bytes).unwrap_or(u64::MAX);
    let inverse =
        inverse(workspace).map_err(|TooLarge| too_large(names.inverse, "", Some(size)))?;
    let detail = |found: &[Diagnostic]| {
        found.first().map_or_else(String::new, |problem| {
            format!(": {} ({})", problem.message, problem.code)
        })
    };
    if let Err(found) = Transaction::parse(&transaction.name, sealed.as_str()) {
        return Err(too_large(names.sealed, &detail(&found), None));
    }
    let parsed_inverse = Transaction::parse(&transaction.name, inverse.as_str())
        .map_err(|found| too_large(names.inverse, &detail(&found), None))?;
    Ok(Records {
        sealed,
        inverse,
        parsed_inverse,
    })
}

/// Carries out `transaction` on the tree at `root` in memory and validates
/// the result. Nothing is written.
///
/// # Errors
/// Returns the transaction's problems, each at its operation, or the
/// diagnostics of the edited world.
pub fn plan(
    root: &Path,
    transaction: &Transaction,
    options: &Options,
) -> Result<Plan, Vec<Diagnostic>> {
    plan_in(&SourceRoot::new(root), transaction, options)
}

/// Carries out `transaction` on an already opened source root in memory
/// and validates the result. Nothing is written. The plan owns a clone
/// of `root`, so the caller may drop its handle after planning.
///
/// Use the same [`SourceRoot`] with [`tilewright_source::load_edited_in`]
/// and this function to retain the selected root from loading through
/// planning and publishing, without reopening its original path. On Unix
/// (including Linux and macOS), accesses use the opened directory handle;
/// moving the directory or replacing its original path does not redirect
/// them. Elsewhere the root retains the absolute path resolved when it
/// was opened: changing the working directory or retargeting the original
/// root link does not redirect it, but replacing that resolved path can.
/// The platform's publishing safeguards and consent requirements remain
/// those of [`Plan::publish_with`].
///
/// # Errors
/// Returns the transaction's problems, each at its operation, or the
/// diagnostics of the edited world, including failure to access or clone
/// the opened root. It never falls back to reopening the original path.
pub fn plan_in(
    root: &SourceRoot,
    transaction: &Transaction,
    options: &Options,
) -> Result<Plan, Vec<Diagnostic>> {
    plan_in_within(root, transaction, options, Budgets::default())
}

/// Plans `transaction` as [`plan_in`] does, within `budgets`, which can
/// only be tighter than the default ones. The plan keeps them, so its
/// [`Plan::check_undo`] uses them too. A budget it would exceed refuses
/// it with the `tx.limit` diagnostic that [`plan_in`] gives at the limit.
///
/// # Errors
/// As [`plan_in`].
pub fn plan_in_within(
    root: &SourceRoot,
    transaction: &Transaction,
    options: &Options,
    budgets: Budgets,
) -> Result<Plan, Vec<Diagnostic>> {
    plan_in_within_detailed(root, transaction, options, budgets).map_err(Refusal::into_diagnostics)
}

/// Plans `transaction` as [`plan_in_within`] does, and when it is refused
/// says, beside the same diagnostics, which limit each `tx.limit` among
/// them reports ([`Refusal::limit`]): so a caller can tell a refusal at
/// its own [`Budgets`] from one at a limit no budget widens, without
/// reading messages.
///
/// # Errors
/// The diagnostics [`plan_in_within`] returns, in the same order, with
/// their limits.
pub fn plan_in_within_detailed(
    root: &SourceRoot,
    transaction: &Transaction,
    options: &Options,
    budgets: Budgets,
) -> Result<Plan, Refusal> {
    plan_detailed((root, None), transaction, options, budgets)
}

/// Plans `transaction` as [`plan_in`] does, given `base`, a world loaded
/// from `root` before, such as the revision the edit starts from. The
/// plan, or the refusal, is the one [`plan_in`] gives, whatever `base` is:
/// `base` only saves work. The edited world, and the world before it when
/// the transaction addresses objects by uid, are loaded with
/// [`tilewright_source::load_next`] from `base`, which reads and hashes
/// every file again but parses only the files that changed since `base`
/// (or every file, when one that is not a chunk did). A `base` loaded
/// with other JSONC limits than `options.load` saves nothing, without any
/// sign, so load it with the same limits. Publishing such a plan
/// validates the tree again as any plan's publishing does.
///
/// # Errors
/// As [`plan_in`].
pub fn plan_from(
    root: &SourceRoot,
    base: &World,
    transaction: &Transaction,
    options: &Options,
) -> Result<Plan, Vec<Diagnostic>> {
    plan_from_within_detailed(root, base, transaction, options, Budgets::default())
        .map_err(Refusal::into_diagnostics)
}

/// Plans `transaction` as [`plan_from`] does, within `budgets`, and says
/// which limit each `tx.limit` of a refusal reports, as
/// [`plan_in_within_detailed`] does.
///
/// # Errors
/// As [`plan_in_within_detailed`].
pub fn plan_from_within_detailed(
    root: &SourceRoot,
    base: &World,
    transaction: &Transaction,
    options: &Options,
    budgets: Budgets,
) -> Result<Plan, Refusal> {
    plan_detailed((root, Some(base)), transaction, options, budgets)
}

/// Plans `transaction` on `root`, given an optional `base` world.
fn plan_detailed(
    (root, base): (&SourceRoot, Option<&World>),
    transaction: &Transaction,
    options: &Options,
    budgets: Budgets,
) -> Result<Plan, Refusal> {
    let source = root.try_clone();
    // The edited world's diagnostics are a transaction's too, and the
    // loader's note of those it dropped takes the last place.
    let options = &Options {
        load: LoadOptions {
            maximum_diagnostics: options
                .load
                .maximum_diagnostics
                .min(limits::DIAGNOSTICS - 1),
            ..options.load
        },
        ..*options
    };
    let on_disk = Overlay::new();
    let workspace = carry_out(
        (&source, &on_disk, base),
        Names::OWN,
        transaction,
        options,
        budgets,
    )?;
    let files = file_changes(&workspace);
    let world = load_result((&source, base), &options.load, transaction, &files)?;
    let Records {
        sealed, inverse, ..
    } = records(transaction, &workspace, &files, Names::OWN)?;
    let terrain = terrain_addresses(transaction);
    // The plan keeps the very root it was carried out on.
    drop(workspace);
    Ok(Plan {
        root: root.path().to_path_buf(),
        name: transaction.name.clone(),
        terrain,
        source,
        load: options.load,
        budgets,
        files,
        world,
        sealed,
        inverse,
    })
}

/// Carries out `transaction` as [`plan`] does on the tree at `source` with
/// the files of `under` laid over it, but without loading the result, as
/// a round of the undo check. Returns the files it touched or consulted,
/// and its inverse.
fn carry_out_round(
    (source, under, base): (&SourceRoot, &Overlay, &World),
    transaction: &Transaction,
    options: &Options,
    budgets: Budgets,
) -> Result<(Vec<FileChange>, Transaction), Refusal> {
    let workspace = carry_out(
        (source, under, Some(base)),
        Names::NESTED,
        transaction,
        options,
        budgets,
    )?;
    let files = file_changes(&workspace);
    let records = records(transaction, &workspace, &files, Names::NESTED)?;
    Ok((files, records.parsed_inverse))
}

/// What each round of the undo check carries out, as its refusal says:
/// the undo, the redo, and again each once more.
const ROUNDS: [&str; 4] = [
    "the transaction could not be undone: its inverse would be refused",
    "the transaction could not be redone once undone: the inverse of its inverse would be refused",
    "the transaction could not be undone again once redone: the inverse of its redo would be refused",
    "the transaction could not be redone a second time: the inverse of its second undo would be refused",
];

impl Plan {
    /// Checks, in memory and before anything is written, that this plan
    /// can be undone, the undo redone, and so on, as often as wanted.
    ///
    /// It carries out [`Plan::inverse`], the undo, on the tree this plan
    /// leaves; then the undo's own inverse, the redo, on the tree that
    /// leaves; and so on, each round on the tree the one before leaves,
    /// until a round's inverse is the transaction of the round before it,
    /// byte for byte. From then on, undo and redo alternate between two
    /// transactions it carried out, each on the tree it would then meet.
    /// That happens by the fourth round. (An inverse holds, for each file,
    /// only the edits since the file was last, between operations, as it
    /// began or absent, and if that last state is absence, the creation of
    /// the text it began with. So a later round can be shorter than the
    /// one two before it: when this plan passes through the state it ends
    /// in, or through the one it began in, as placing an object and then
    /// moving it does within the move, or when it deletes a file and makes
    /// it again, without the file being as it began after that, which
    /// leaves the rounds only deleting and creating the file.)
    ///
    /// Each round is carried out as [`plan_in_within`] would carry it out
    /// then, within the budgets this plan was planned within
    /// ([`Plan::budgets`]), with every check it makes except validating its
    /// result: the `base` digests, every operation, every budget (the files
    /// it reads count against the read budget, [`limits::READ_BYTES`] by
    /// default, as the round before left them, and their documents against
    /// the work budget, [`limits::WORK`] by default), the counts of
    /// files and operations, the recorded `result`, and that its own
    /// sealed form and inverse are transactions within the limits. Nothing
    /// is read from disk: an inverse names only files this plan changed,
    /// whose text it holds.
    ///
    /// Validating is left out. The redos leave the tree this plan
    /// validated; the undos restore the tree this plan was carried out on,
    /// which was not validated, file for file: a directory may be left
    /// that holds no file, which the loader ignores. So when that tree
    /// validated under the same [`LoadOptions`] (as a tree an editor
    /// loaded, or the one an earlier plan left, does), and nothing else
    /// changes the files, every undo and redo of this plan, published in
    /// turn, plans. Not guaranteed: at the entry budget of [`LoadOptions`],
    /// planning or publishing an undo can need one more entry for each
    /// directory this plan made, which publishing left in place or the undo
    /// leaves empty, under `profile/` too, and this check does not reserve
    /// them; other changes to files recorded in an undo or redo's `base`
    /// digests can cause a `tx.conflict`, as for any transaction; other
    /// files changed meanwhile may make the tree it leaves fail validation;
    /// and publishing may fail for reasons of its own, such as permissions
    /// or input and output.
    ///
    /// It is bounded as carrying out is, once for each of at most four
    /// rounds, and costs nothing when it is not called.
    ///
    /// # Errors
    /// Returns, on the transaction's name and without a position, what
    /// would refuse the round that fails, with that problem's code:
    /// `tx.limit` for a budget or a limit.
    pub fn check_undo(&self) -> Result<(), Vec<Diagnostic>> {
        self.check_undo_detailed()
            .map_err(Refusal::into_diagnostics)
    }

    /// Checks that this plan can be undone and redone, as
    /// [`Plan::check_undo`] does, and when a round is refused says, beside
    /// the same diagnostics, which limit each `tx.limit` among them
    /// reports: the limit that refused the round ([`Refusal::limit`]).
    ///
    /// # Errors
    /// The diagnostics [`Plan::check_undo`] returns, in the same order,
    /// with their limits.
    pub fn check_undo_detailed(&self) -> Result<(), Refusal> {
        let options = Options {
            load: self.load,
            rebase: false,
        };
        // The tree this plan leaves, as far as an inverse reads it: the
        // files it changed, as it leaves them.
        let mut tree: Overlay = self
            .files
            .iter()
            .filter(|file| file.is_changed())
            .map(|file| (file.path.clone(), file.after.clone()))
            .collect();
        let mut current = Transaction::parse_detailed(&self.name, self.inverse.as_str())
            .map_err(|problems| self.refused("its inverse is not a transaction", problems))?;
        let mut previous: Option<Transaction> = None;
        for what in ROUNDS {
            let (files, next) = carry_out_round(
                (&self.source, &tree, &self.world),
                &current,
                &options,
                self.budgets,
            )
            .map_err(|problems| self.refused(what, problems))?;
            // Carrying out is deterministic, and every other round meets
            // the same tree, as each round's recorded `result` makes sure:
            // a round whose inverse is the transaction of the round before
            // it closes the cycle.
            if previous
                .as_ref()
                .is_some_and(|previous| previous.text() == next.text())
            {
                return Ok(());
            }
            for file in files {
                tree.insert(file.path, file.after);
            }
            previous = Some(std::mem::replace(&mut current, next));
        }
        Err(Refusal::plain(vec![diagnostic::file(
            &self.name,
            Code::Result.as_str(),
            "the transaction could not be checked for undo: its undo and redo do not settle into a cycle by the fourth round; this is an internal error",
        )]))
    }

    /// The problems of a round of the undo check, on the transaction's
    /// name, each after `what` failed; the note that there may be more
    /// stays last.
    fn refused(&self, what: &str, problems: Refusal) -> Refusal {
        let mut problems = problems.into_pairs();
        let note = problems
            .last()
            .is_some_and(|last| last.0 == more_note(&self.name))
            .then(|| problems.pop())
            .flatten();
        let mut found: Vec<(Diagnostic, Option<FoundLimit>)> = problems
            .into_iter()
            .map(|(problem, limit)| {
                let split = if problem.code == Code::Limit.as_str()
                    && !problem.message.ends_with("; split the transaction")
                {
                    "; split the transaction"
                } else {
                    ""
                };
                (
                    diagnostic::file(
                        &self.name,
                        problem.code,
                        format!("{what}: {}{split}", problem.message),
                    ),
                    limit,
                )
            })
            .collect();
        limit::sort(&mut found);
        found.extend(note);
        Refusal::new(found)
    }
}

/// A digest list: one `{"path", "sha256"}` entry per line, in path order,
/// with continuation lines at `indent`.
fn digests_text<'a>(
    entries: impl Iterator<Item = (&'a str, Option<[u8; 32]>)>,
    indent: &str,
) -> String {
    let lines: Vec<String> = entries
        .map(|(path, digest)| {
            let digest = digest.map_or_else(
                || "null".to_owned(),
                |digest| format!("\"{}\"", transaction::hex(&digest)),
            );
            format!(
                "{indent}  {{\"path\": {}, \"sha256\": {digest}}}",
                json_string(path)
            )
        })
        .collect();
    if lines.is_empty() {
        "[]".to_owned()
    } else {
        format!("[\n{}\n{indent}]", lines.join(",\n"))
    }
}

/// The transaction's text with `base` and `result` set to the digests of
/// `files` before and after; every other byte is kept.
fn seal(transaction: &Transaction, files: &[FileChange]) -> String {
    let mut text = transaction.text().to_owned();
    for key in ["base", "result"] {
        let Ok(document) = Document::parse(text.as_str(), &Limits::default()) else {
            break;
        };
        let root = document.root();
        let members = root.as_object().unwrap_or_default();
        let position = members
            .iter()
            .position(|member| member.key == key)
            .or_else(|| members.iter().position(|member| member.key == "operations"))
            .unwrap_or(members.len());
        let indent = splice::item_indentation(document.source(), root, position);
        let value = digests_text(
            files.iter().map(|file| {
                let text = if key == "base" {
                    &file.before
                } else {
                    &file.after
                };
                (file.path.as_str(), digest(text.as_deref()))
            }),
            &indent,
        );
        text = if let Some(current) = root.get(key) {
            splice::splice(document.source(), current.span(), &value)
        } else {
            let key_text = json_string(key);
            let insertion = splice::Insertion {
                key: Some((key, &key_text)),
                value: &value,
                layout: None,
                colon: None,
            };
            match splice::insert(document.source(), root, position, &insertion) {
                Ok(inserted) => inserted.text,
                Err(_) => text,
            }
        };
    }
    text
}

/// Most bytes of file text in one string of an inverse: escaped, even a
/// piece of control characters stays within the JSONC line limit.
const TEXT_PIECE: usize = 128 << 10;

/// Text built up to a limit, so that output an untrusted transaction makes
/// can never grow past the size of a transaction.
struct Bounded {
    text: String,
    limit: usize,
}

/// The output went past its limit.
struct TooLarge;

impl Bounded {
    fn push(&mut self, text: &str) -> Result<(), TooLarge> {
        if self.text.len().saturating_add(text.len()) > self.limit {
            return Err(TooLarge);
        }
        self.text.push_str(text);
        Ok(())
    }

    /// Appends `text` as a JSON string, checking the limit as it goes.
    fn push_json(&mut self, text: &str) -> Result<(), TooLarge> {
        self.push("\"")?;
        let mut escaped = String::new();
        for (index, character) in text.char_indices() {
            escaped.clear();
            write_json_string(&text[index..index + character.len_utf8()], &mut escaped);
            self.push(&escaped[1..escaped.len() - 1])?;
        }
        self.push("\"")
    }

    /// Appends a value's exact text on lines of its own, so that the
    /// operation's own text never lengthens one of the value's lines.
    fn push_value(&mut self, value: &str) -> Result<(), TooLarge> {
        self.push("\n")?;
        self.push(value)?;
        self.push("\n")
    }

    /// Appends exact file text as an array of strings, each at most
    /// [`TEXT_PIECE`] bytes of the text and on its own line, so that no
    /// string or line passes the limits of a transaction.
    fn push_text(&mut self, text: &str) -> Result<(), TooLarge> {
        self.push("[")?;
        let mut rest = text;
        let mut first = true;
        while !rest.is_empty() || first {
            let mut end = rest.len().min(TEXT_PIECE);
            while !rest.is_char_boundary(end) {
                end -= 1;
            }
            self.push(if first { "\n" } else { ",\n" })?;
            first = false;
            self.push_json(&rest[..end])?;
            rest = &rest[end..];
        }
        self.push("\n]")
    }

    /// Appends a pointer with each step on a line of its own, so that long
    /// keys never share a line.
    fn pointer(&mut self, pointer: &[Step]) -> Result<(), TooLarge> {
        self.push("[")?;
        for (index, step) in pointer.iter().enumerate() {
            self.push(if index > 0 { ",\n" } else { "\n" })?;
            match step {
                Step::Key(key) => self.push_json(key)?,
                Step::Index(index) => self.push(&index.to_string())?,
            }
        }
        self.push("\n]")
    }
}

/// Writes one inverse operation of the file at `path`.
fn write_operation(
    output: &mut Bounded,
    path: &str,
    base: &str,
    primitive: &Primitive,
) -> Result<(), TooLarge> {
    output.push("{\"op\": ")?;
    let kind = match primitive {
        Primitive::Set { .. } => "set",
        Primitive::Insert { .. } => "insert",
        Primitive::Remove { .. } => "remove",
        Primitive::Create { .. } | Primitive::CreateBase => "document.create",
        Primitive::Delete => "document.delete",
    };
    output.push_json(kind)?;
    output.push(", \"path\": ")?;
    output.push_json(path)?;
    match primitive {
        Primitive::Set { pointer, value } => {
            output.push(", \"pointer\": ")?;
            output.pointer(pointer)?;
            output.push(", \"value\": ")?;
            output.push_value(value)?;
        }
        Primitive::Insert {
            pointer,
            index,
            key,
            value,
            layout,
        } => {
            let mut full = pointer.clone();
            full.push(Step::Index(*index));
            output.push(", \"pointer\": ")?;
            output.pointer(&full)?;
            if let Some((key, colon)) = key {
                output.push(", \"key\": ")?;
                output.push_value(key)?;
                output.push(", \"colon\": ")?;
                output.push_text(colon)?;
            }
            output.push(", \"value\": ")?;
            output.push_value(value)?;
            output.push(", \"before\": ")?;
            output.push_text(&layout.before)?;
            output.push(", \"after\": ")?;
            output.push_text(&layout.after)?;
        }
        Primitive::Remove { pointer, separator } => {
            output.push(", \"pointer\": ")?;
            output.pointer(pointer)?;
            output.push(", \"separator\": ")?;
            output.push_text(separator)?;
        }
        Primitive::Create { text } => {
            output.push(", \"text\": ")?;
            output.push_text(text)?;
        }
        Primitive::CreateBase => {
            output.push(", \"text\": ")?;
            output.push_text(base)?;
        }
        Primitive::Delete => {}
    }
    output.push("}")
}

/// The exact inverse of what the workspace kept: per changed file, in path
/// order, the inverse steps of its entry, last first, which are the edits
/// since it was last, between operations, as it began or absent, and if
/// that last state is absence, the creation of the text it began with. A
/// file the transaction created is deleted, and one it deleted is created
/// again with its text. Building it stops as soon as it would be larger
/// than a transaction may be.
fn inverse(workspace: &Workspace<'_>) -> Result<String, TooLarge> {
    let changed: Vec<(&String, &engine::Entry)> = workspace
        .entries
        .iter()
        .filter(|(_, entry)| entry.is_changed())
        .collect();
    let base = digests_text(
        changed
            .iter()
            .map(|(path, entry)| (path.as_str(), digest(entry.current.text()))),
        "  ",
    );
    let result = digests_text(
        changed
            .iter()
            .map(|(path, entry)| (path.as_str(), digest(entry.base.as_deref()))),
        "  ",
    );
    let mut output = Bounded {
        text: String::new(),
        limit: Limits::default().max_input_bytes,
    };
    output.push("{\n  \"format\": ")?;
    output.push_json(FORMAT)?;
    output.push(",\n  \"base\": ")?;
    output.push(&base)?;
    output.push(",\n  \"result\": ")?;
    output.push(&result)?;
    output.push(",\n  \"operations\": [")?;
    let mut first = true;
    for (path, entry) in &changed {
        let mut write = |primitive: &Primitive| -> Result<(), TooLarge> {
            output.push(if first { "\n    " } else { ",\n    " })?;
            first = false;
            let base = entry.base.as_deref().unwrap_or_default();
            write_operation(&mut output, path, base, primitive)
        };
        match (&entry.base, entry.current.text()) {
            (None, _) => write(&Primitive::Delete)?,
            (Some(_), None) => write(&Primitive::CreateBase)?,
            (Some(_), Some(_)) => {
                for primitive in entry.inverse.iter().rev() {
                    write(primitive)?;
                }
            }
        }
    }
    output.push(if first { "]\n}\n" } else { "\n  ]\n}\n" })?;
    Ok(output.text)
}

// Most tests publish, which is supported on Linux, macOS and Windows.
#[cfg(all(test, any(target_os = "linux", target_os = "macos", windows)))]
mod tests;
