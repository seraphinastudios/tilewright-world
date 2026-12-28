// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Loads and validates a Tilewright world source tree
//! (`docs/spec/FORMAT.md`) into a typed, game-neutral [`World`].
//!
//! Loading is bounded and fail-closed: only the files the format defines are
//! read, symbolic links and unexpected files are errors, every document is
//! parsed as strict JSONC under the format's limits, and every problem is
//! reported as a [`Diagnostic`] with its file, byte span and a stable code.
//! A world is returned only when there are no diagnostics at all.
//!
//! A profile's terrain transitions ([`transitions`]) derive edge, corner and
//! variant tiles from painted terrain; [`Transitions::resolve_chunk`] is the
//! one resolver the compiler, editors and other tools share. An object's
//! variant is picked by its place in the same way:
//! [`World::object_variant`] and [`World::object_fields`] resolve it.
//!
//! [`load_indexed_in`] also returns a [`ReferenceIndex`]: every reference
//! the loader checks, such as an object's prototype or a zone's parent,
//! with what it names, what holds it and its byte span, for finding what
//! names something before it is removed or renamed ([`index`]). A
//! [`World`] lists the files its revision covers ([`World::files`]).
//! [`load_next`] and [`load_indexed_next`] load a later revision from a
//! world loaded before: every file is read and hashed again, and when
//! only chunk files changed and the base was loaded under the same
//! limits (and, for [`load_indexed_next`], with the index passed), the
//! unchanged chunks are taken from the base instead of being parsed; see
//! [`load_next`] for the conditions.
//!
//! The root path is resolved as the caller gives it and may be a link;
//! nothing beneath it is followed. On Unix every path component beneath the
//! root is opened through its parent directory's handle without following
//! symbolic links, so a link swapped into the tree during a load is never
//! followed. Other platforms check each component by
//! path before using it; that is a best effort which a local process changing
//! the tree during the load can race. Race-free loading is Unix-only.
//!
//! ```no_run
//! let world = tilewright_source::load(std::path::Path::new("content"))
//!     .map_err(|diagnostics| diagnostics.len())?;
//! println!("{} planes", world.planes().len());
//! # Ok::<(), usize>(())
//! ```

mod access;
mod chunk;
mod defs;
mod diagnostic;
mod files;
pub mod index;
mod movement;
mod next;
mod plane;
mod profile;
mod read;
mod schema;
mod stairwell;
pub mod transitions;
mod uid;
mod variants;

use std::{collections::BTreeMap, path::Path, sync::Arc};
use tilewright_jsonc::Limits;

pub use access::{
    Access, AccessError, Audience, LOCK_NAME, Mounts, SourceDirectory, SourceLock, SourceRoot,
};
use diagnostic::Diagnostics;
pub use diagnostic::{Code, Diagnostic};
pub use files::{SourceFile, is_jsonc_path};
pub use index::ReferenceIndex;
pub use movement::{Edge, Edges, Move};
pub use read::{is_identifier, is_namespace};
pub use schema::{FieldSpec, FieldType, MAXIMUM_FIELD_DEPTH, MAXIMUM_LIST_ITEMS, Schema};
pub use transitions::{ResolvedChunk, TerrainSource, Transitions};
pub use variants::{DEFAULT_MIX, MAXIMUM_MIXES, Mix, ObjectVariant, ObjectVariants, VariantChoice};

/// Tiles along each side of a chunk in format 1.
pub const CHUNK_SIZE: u16 = 32;

/// Most ground layers a profile may declare.
pub const MAXIMUM_GROUND_LAYERS: usize = 8;

/// The features beyond format 1.0 that this toolkit reads: the names a
/// world's `needs` may list (`docs/spec/FORMAT.md` section 4.1). Version
/// 1.0 defines none.
// No world with a name loads while this is empty, so the change that adds
// the first name tests the way from its source tree to its pack.
pub const FEATURES: &[&str] = &[];

/// Most features a world's `needs` may list.
pub const MAXIMUM_NEEDS: usize = 64;

/// Largest `layer_height` a profile may declare. A stacked elevation,
/// `layer × layer_height + height + z`, then stays within the format's
/// integer range for every 32-bit layer, height and `z`.
pub const MAXIMUM_LAYER_HEIGHT: u32 = 65_535;

/// Bounds on what a load may read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LoadOptions {
    /// Limits for every JSONC document. They can only tighten the format's
    /// limits: a value above [`Limits::default`] is lowered to it.
    pub limits: Limits,
    /// Most files read in one load.
    pub maximum_files: usize,
    /// Most directory entries listed in one load, counted before they are
    /// examined, a directory that holds no file, which the layout ignores,
    /// as much as any. Publishing a transaction lists the directories on
    /// the way to its files against as large a budget, `profile/` included,
    /// so planning or publishing its undo can need one more entry for each
    /// directory it made (`docs/spec/TRANSACTIONS.md` section 8.1).
    pub maximum_entries: usize,
    /// Most bytes read in one load.
    pub maximum_total_bytes: u64,
    /// Most diagnostics kept, at least one; past this, one `source.budget`
    /// diagnostic notes that the rest were dropped.
    pub maximum_diagnostics: usize,
}

impl Default for LoadOptions {
    fn default() -> Self {
        Self {
            limits: Limits::default(),
            maximum_files: 500_000,
            maximum_entries: 1_000_000,
            maximum_total_bytes: 8 * 1024 * 1024 * 1024,
            maximum_diagnostics: 10_000,
        }
    }
}

/// A validated world source tree.
///
/// A `World` can only be produced by a load, such as [`load`] or
/// [`load_with`], so every one has passed validation; its parts are read through accessors and cannot be
/// changed in place.
///
/// ```compile_fail
/// # fn planes(world: tilewright_source::World) {
/// let planes = world.planes; // the fields are private
/// # }
/// ```
#[derive(Clone, Debug)]
pub struct World {
    needs: Vec<String>,
    profile: Profile,
    planes: BTreeMap<String, Plane>,
    definitions: BTreeMap<(String, String), Definition>,
    variants: BTreeMap<String, Arc<ObjectVariants>>,
    object_uids: BTreeMap<String, ObjectLocation>,
    source_digest: [u8; 32],
    files: BTreeMap<String, SourceFile>,
    /// The document limits it was loaded under, within the format's, which
    /// [`load_next`] must match to take anything from it. Not part of its
    /// value: two worlds are equal whatever limits they were loaded under.
    limits: Limits,
}

impl PartialEq for World {
    fn eq(&self, other: &Self) -> bool {
        // Every field is named, so a new one must be compared or skipped
        // here on purpose.
        let Self {
            needs,
            profile,
            planes,
            definitions,
            variants,
            object_uids,
            source_digest,
            files,
            limits: _,
        } = self;
        *needs == other.needs
            && *profile == other.profile
            && *planes == other.planes
            && *definitions == other.definitions
            && *variants == other.variants
            && *object_uids == other.object_uids
            && *source_digest == other.source_digest
            && *files == other.files
    }
}

impl World {
    /// The features beyond format 1.0 that the world uses, each one of
    /// [`FEATURES`], in the order `world.jsonc` lists them.
    #[must_use]
    pub fn needs(&self) -> &[String] {
        &self.needs
    }

    #[must_use]
    pub const fn profile(&self) -> &Profile {
        &self.profile
    }

    /// Planes by ID.
    #[must_use]
    pub const fn planes(&self) -> &BTreeMap<String, Plane> {
        &self.planes
    }

    /// Definitions keyed by `(type, id)`.
    #[must_use]
    pub const fn definitions(&self) -> &BTreeMap<(String, String), Definition> {
        &self.definitions
    }

    /// The variants and mixes of the prototype `proto`, if it has any.
    #[must_use]
    pub fn variants(&self, proto: &str) -> Option<&ObjectVariants> {
        self.variants.get(proto).map(Arc::as_ref)
    }

    /// The variant `object` has when it stands on tile `tile` of `layer`,
    /// in plane coordinates (`docs/spec/FORMAT.md` section 11.1); for an
    /// inventory entry, the tile of the object that is on a tile. `None`
    /// when its prototype has no variants. The object need not be one of
    /// this world's chunks: an editor can ask for one it has not placed.
    /// `None` too, then, for a prototype, mix or variant this world does not
    /// have; [`World::variants`] tells these apart.
    #[must_use]
    pub fn object_variant(
        &self,
        object: &Object,
        layer: i32,
        tile: [i64; 2],
    ) -> Option<&ObjectVariant> {
        self.variants(&object.proto)?
            .pick(object.variant.as_ref(), layer, tile)
    }

    /// The field overrides of `object` with its variant's, as
    /// [`World::object_variant`] picks it: the object's own in source order,
    /// then those of the variant that the object does not set. These are
    /// the fields the object has in a pack; its prototype's apply under
    /// them.
    #[must_use]
    pub fn object_fields<'a>(
        &'a self,
        object: &'a Object,
        layer: i32,
        tile: [i64; 2],
    ) -> Vec<(&'a str, &'a FieldValue)> {
        variants::fields_with(object, self.object_variant(object, layer, tile))
    }

    /// SHA-256 over every file read, as defined in `docs/spec/PACK.md`.
    #[must_use]
    pub const fn source_digest(&self) -> [u8; 32] {
        self.source_digest
    }

    /// Every file the load read, which [`World::source_digest`] covers, by
    /// root-relative `/`-separated path, each with its length and SHA-256
    /// as read. An overlay's files are listed as the overlay gave them. A
    /// file the layout lets the loader ignore, such as one under
    /// `profile/` that the profile does not name, is not read, so it is
    /// not listed, and changing it does not change the digest.
    #[must_use]
    pub const fn files(&self) -> &BTreeMap<String, SourceFile> {
        &self.files
    }

    /// Every object uid of the world, with where its object is. Uids are
    /// unique in the whole world, so a uid alone names one object.
    #[must_use]
    pub const fn object_uids(&self) -> &BTreeMap<String, ObjectLocation> {
        &self.object_uids
    }

    /// Where the object with `uid` is.
    #[must_use]
    pub fn object_location(&self, uid: &str) -> Option<&ObjectLocation> {
        self.object_uids.get(uid)
    }

    /// The object with `uid`.
    #[must_use]
    pub fn object(&self, uid: &str) -> Option<&Object> {
        let location = self.object_uids.get(uid)?;
        self.planes
            .get(&location.plane)?
            .chunks
            .get(&location.chunk)?
            .object(&location.path)
    }
}

/// Where an object is: its chunk, and its place in the chunk.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ObjectLocation {
    pub plane: String,
    /// The chunk's key in [`Plane::chunks`]: `(layer, cx, cy)`.
    pub chunk: (i32, i64, i64),
    /// The object's index in the chunk's `objects`, then, for an inventory
    /// entry, its index in the inventory of each object down to it. A
    /// top-level object's path has one index.
    pub path: Vec<usize>,
}

/// The game profile.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub id: String,
    pub version: String,
    pub projection: Projection,
    pub render_layers: Vec<String>,
    /// Ground layers in profile order; each chunk stores one grid per entry.
    pub ground_layers: Vec<String>,
    /// Schemas by definition type. Roles that name the same schema path
    /// share one schema.
    pub definition_types: BTreeMap<String, Arc<Schema>>,
    pub object_fields: Arc<Schema>,
    pub zone_properties: Arc<Schema>,
    /// Height units per layer: layer `L` sits at `L × layer_height`, and
    /// tile heights stay relative to their layer. `None` when the profile
    /// does not stack layers.
    pub layer_height: Option<u32>,
    pub movement: Option<Movement>,
    /// The terrain transitions the profile names (`docs/spec/FORMAT.md`
    /// section 13), which derive edge, corner and variant tiles from
    /// painted terrain.
    pub transitions: Option<Arc<Transitions>>,
    /// Canonical JSON of the profile document.
    pub canonical: String,
}

impl Profile {
    /// The position of a render layer in the profile's order.
    #[must_use]
    pub fn render_layer_index(&self, name: &str) -> Option<usize> {
        self.render_layers.iter().position(|layer| layer == name)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Projection {
    Isometric {
        tile_width: u32,
        tile_height: u32,
    },
    TopDown {
        tile_size: u32,
        /// How many height units one side of a tile is long, when the
        /// profile says; see [`Projection::tile_length`].
        tile_length: Option<u32>,
    },
}

impl Projection {
    /// How many height units one side of a tile is long
    /// (`docs/spec/FORMAT.md` section 5.2), the scale a view with real
    /// depth needs: what a top-down projection's `tile_length` says, or
    /// what follows from an isometric one's tile sizes. `None` when the
    /// projection does not tell: a top-down one without `tile_length`, or
    /// an isometric one whose `tile_height` is not smaller than its
    /// `tile_width`.
    #[must_use]
    pub fn tile_length(self) -> Option<f64> {
        match self {
            Self::Isometric {
                tile_width,
                tile_height,
            } => {
                let (width, height) = (u64::from(tile_width), u64::from(tile_height));
                // The squares are exact, so only the conversion and the
                // root round.
                let difference = (width * width)
                    .checked_sub(height * height)
                    .filter(|difference| *difference != 0)?;
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "rounding to the nearest double is what the format says"
                )]
                let squared = difference as f64 / 2.0;
                Some(squared.sqrt())
            }
            Self::TopDown { tile_length, .. } => tile_length.map(f64::from),
        }
    }
}

/// The profile's movement limits, which the reference rule of
/// `docs/spec/FORMAT.md` section 5.1 interprets for analysis tools:
/// [`Movement::step`] judges one move between side neighbours, and
/// [`Movement::edges`] (or [`Profile::movement_edges`]) every judged edge
/// of a layer. Whether a tile can be stood on and what a fall costs are
/// the game's, and a game may move differently.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Movement {
    /// The largest climb or drop between side neighbours that is a step,
    /// 0 to 4,294,967,295 (no limit).
    pub max_step: u32,
    /// The height one fall covers: a drop `d` larger than `max_step`
    /// counts `ceil(|d| / fall_unit)` falls. 1 to 4,294,967,295; 0, which
    /// no loaded profile holds, counts as 1.
    pub fall_unit: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlaneKind {
    Shared,
    Instanced,
    PerPlayer,
}

impl PlaneKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Shared => "shared",
            Self::Instanced => "instanced",
            Self::PerPlayer => "per_player",
        }
    }
}

/// One plane with its zones, anchors, stairwells and chunks.
#[derive(Clone, Debug, PartialEq)]
pub struct Plane {
    pub id: String,
    pub title: Option<String>,
    pub kind: PlaneKind,
    pub chunk_size: u16,
    pub default_zone: Option<String>,
    /// Canonical JSON of `plane.jsonc`.
    pub canonical: String,
    pub zones: BTreeMap<String, Zone>,
    pub anchors: BTreeMap<String, Anchor>,
    pub stairwells: BTreeMap<String, Stairwell>,
    /// Chunks keyed by `(layer, cx, cy)`.
    pub chunks: BTreeMap<(i32, i64, i64), Chunk>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    pub id: String,
    pub parent: Option<String>,
    pub name: Option<String>,
    /// Canonical JSON of the zone entry.
    pub canonical: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Anchor {
    pub layer: i32,
    pub at: [i64; 2],
}

/// One exit spanning several layers: steps on adjacent layers, used end to
/// end in one move.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Stairwell {
    pub id: String,
    /// Steps in source order, at least two, each on the layer next to the
    /// one before it, in one direction, and at most one tile away on each
    /// axis.
    pub steps: Vec<StairwellStep>,
    pub direction: StairwellDirection,
    /// Whether consumers draw only the step on the viewer's layer.
    pub hidden_on_other_layers: bool,
    /// Canonical JSON of the `custom` object.
    pub custom: Option<String>,
    /// Canonical JSON of the stairwell entry.
    pub canonical: String,
}

impl Stairwell {
    /// Whether `steps` form a stairwell: at least two, each on the layer
    /// next to the one before it, all going up or all going down, and at
    /// most one tile away from the step before it on each axis.
    #[must_use]
    pub fn connects(steps: &[StairwellStep]) -> bool {
        let [first, second, ..] = steps else {
            return false;
        };
        let up = second.layer > first.layer;
        steps.windows(2).all(|pair| pair[0].leads_to(&pair[1], up))
    }

    /// The step on the lowest layer.
    #[must_use]
    pub fn lower_end(&self) -> Option<&StairwellStep> {
        self.steps.iter().min_by_key(|step| step.layer)
    }

    /// The step on the highest layer.
    #[must_use]
    pub fn upper_end(&self) -> Option<&StairwellStep> {
        self.steps.iter().max_by_key(|step| step.layer)
    }
}

/// One step of a stairwell, in plane coordinates.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StairwellStep {
    pub layer: i32,
    pub at: [i64; 2],
    pub proto: String,
}

impl StairwellStep {
    /// Whether `next` may follow this step in a stairwell that goes `up`
    /// (or down): it is on the next layer that way and at most one tile
    /// away on each axis.
    #[must_use]
    pub fn leads_to(&self, next: &Self, up: bool) -> bool {
        adjacent((self.layer, self.at), (next.layer, next.at), up)
    }
}

/// Whether a step at position `next` (layer and plane coordinates) may
/// follow one at `before` in a stairwell that goes `up` (or down).
pub(crate) fn adjacent(before: (i32, [i64; 2]), next: (i32, [i64; 2]), up: bool) -> bool {
    let change = if up { 1 } else { -1 };
    i64::from(next.0) - i64::from(before.0) == change
        && before
            .1
            .iter()
            .zip(next.1)
            .all(|(before, after)| (i128::from(*before) - i128::from(after)).abs() <= 1)
}

/// Which way a stairwell may be used.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum StairwellDirection {
    /// From either end to the other.
    #[default]
    Both,
    /// Only from the upper end to the lower end.
    Down,
    /// Only from the lower end to the upper end.
    Up,
}

impl StairwellDirection {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Both => "both",
            Self::Down => "down",
            Self::Up => "up",
        }
    }

    /// The direction a source or pack spells `text`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "both" => Some(Self::Both),
            "down" => Some(Self::Down),
            "up" => Some(Self::Up),
            _ => None,
        }
    }
}

/// A character grid: one palette value per tile.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Grid {
    /// Values in palette declaration order.
    pub palette: Vec<String>,
    /// `chunk_size²` cells, row-major; a cell is a palette index plus one,
    /// or 0 for an empty tile.
    pub cells: Vec<u16>,
}

impl Grid {
    /// The value of a cell, or `None` for an empty tile.
    #[must_use]
    pub fn value(&self, index: usize) -> Option<&str> {
        let cell = usize::from(*self.cells.get(index)?);
        cell.checked_sub(1)
            .and_then(|palette| self.palette.get(palette))
            .map(String::as_str)
    }
}

/// One chunk of one layer.
#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    /// Source path, relative to the root.
    pub path: String,
    /// One grid per profile ground layer, in profile order.
    pub ground: Vec<Grid>,
    /// `chunk_size²` tile heights, row-major.
    pub heights: Vec<i32>,
    /// Zone per tile; empty cells take the plane's default zone.
    pub zones: Grid,
    pub objects: Vec<Object>,
}

impl Chunk {
    /// The object at `path`: an index into `objects`, then one into the
    /// inventory of each object down to it, as in [`ObjectLocation::path`].
    #[must_use]
    pub fn object(&self, path: &[usize]) -> Option<&Object> {
        let (first, rest) = path.split_first()?;
        rest.iter()
            .try_fold(self.objects.get(*first)?, |object, index| {
                object.inventory.get(*index)
            })
    }

    /// Every object of the chunk, inventory entries included, in
    /// depth-first order: each object comes before its inventory entries,
    /// and those before the object after it. An object's position in this
    /// order is its index in the chunk (`docs/spec/FORMAT.md` section 7).
    #[must_use]
    pub fn depth_first(&self) -> DepthFirst<'_> {
        DepthFirst {
            levels: vec![self.objects.iter()],
        }
    }
}

/// The objects of a chunk in depth-first order; see [`Chunk::depth_first`].
#[derive(Clone, Debug)]
pub struct DepthFirst<'c> {
    /// The objects left at each depth, outermost first.
    levels: Vec<std::slice::Iter<'c, Object>>,
}

impl<'c> Iterator for DepthFirst<'c> {
    type Item = &'c Object;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let level = self.levels.last_mut()?;
            if let Some(object) = level.next() {
                self.levels.push(object.inventory.iter());
                return Some(object);
            }
            self.levels.pop();
        }
    }
}

/// A placed object or an inventory entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Object {
    /// The object's stable ID, unique in the world.
    pub uid: Option<String>,
    /// Chunk-local tile; `None` for inventory entries.
    pub at: Option<[u16; 2]>,
    pub proto: String,
    /// The mix or variant of the prototype that the object names; without
    /// one, its place picks from [`DEFAULT_MIX`] when the prototype has
    /// variants.
    pub variant: Option<VariantChoice>,
    pub layer: Option<String>,
    pub sub_layer: i16,
    pub z: i32,
    /// Its own field overrides; [`World::object_fields`] gives them with its
    /// variant's.
    pub fields: Vec<(String, FieldValue)>,
    pub portal: Option<Portal>,
    pub inventory: Vec<Object>,
    /// Canonical JSON of the `custom` object.
    pub custom: Option<String>,
}

/// A field value. Arrays and objects, the values of `json`, `list` and
/// `object` fields, are kept as canonical JSON.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldValue {
    Null,
    Bool(bool),
    Integer(i64),
    Number(f64),
    String(String),
    Json(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Portal {
    Location {
        plane: Option<String>,
        layer: i32,
        at: [i64; 2],
    },
    Anchor {
        plane: Option<String>,
        anchor: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Definition {
    pub fields: Vec<(String, FieldValue)>,
    /// Canonical JSON of the definition document.
    pub canonical: String,
}

/// Loads a source tree with default bounds.
///
/// # Errors
/// Returns every diagnostic found, sorted by path and position.
pub fn load(root: &Path) -> Result<World, Vec<Diagnostic>> {
    load_with(root, &LoadOptions::default())
}

/// Loads a source tree.
///
/// # Errors
/// Returns every diagnostic found, sorted by path and position.
pub fn load_with(root: &Path, options: &LoadOptions) -> Result<World, Vec<Diagnostic>> {
    load_edited(root, options, &Overlay::new())
}

/// Edits applied over the files of a tree for [`load_edited`], keyed by
/// root-relative `/`-separated path: `Some(text)` replaces or creates the
/// file, and `None` removes it.
pub type Overlay = BTreeMap<String, Option<String>>;

/// Loads a source tree as it would be with `overlay` applied, without
/// writing anything. Overlay files are read under the same limits and
/// budget as files on disk, and a directory that holds one exists. One
/// that the overlay leaves without a file holds none, and is ignored where
/// the layout ignores such a directory (FORMAT.md section 2). An overlay of
/// more entries than `maximum_entries` is refused before anything is read.
///
/// # Errors
/// Returns every diagnostic found, sorted by path and position.
pub fn load_edited(
    root: &Path,
    options: &LoadOptions,
    overlay: &Overlay,
) -> Result<World, Vec<Diagnostic>> {
    load_edited_in(&SourceRoot::new(root), options, overlay)
}

/// Loads the tree of an opened root as [`load_edited`] does, through the
/// handle rather than its path, so that what is validated is the directory
/// the caller opened.
///
/// # Errors
/// Returns every diagnostic found, sorted by path and position.
pub fn load_edited_in(
    root: &SourceRoot,
    options: &LoadOptions,
    overlay: &Overlay,
) -> Result<World, Vec<Diagnostic>> {
    load_recording(root, options, overlay, (false, None)).map(|(world, _)| world)
}

/// Loads the next revision of a world: the tree of an opened root, with
/// `overlay` applied, as [`load_edited_in`] loads it, given `base`, a world
/// loaded before, such as the revision an edit started from. The result
/// is the one [`load_edited_in`] gives with the same arguments, the same
/// world or the same diagnostics, whatever `base` is; `base` only saves
/// work.
///
/// Every file is read and hashed again, so a file changed since `base`
/// was loaded, by anyone, is found exactly as a full load finds it. What
/// is saved is parsing: when every file read outside `planes/*/layers/`
/// (`world.jsonc`, the profile, its schemas and transitions, the
/// definitions and every plane's documents) is one `base` read, with the
/// same bytes, and they are the same set of files, so that a new or
/// removed one alone turns reuse off, and `base` was loaded under the same
/// document limits, a chunk file whose length and SHA-256 are those
/// `base` read is not parsed, and `base`'s chunk is taken. Such a chunk checks as it did for
/// `base`, as everything it names reads as it did, except for its uids,
/// which must be unique in the whole world: when a chunk parsed again
/// holds a uid that a chunk taken holds, the tree is loaded again without
/// `base`, so the duplicate is reported where a full load reports it.
/// When any of those other files differs, or the limits do, every file is
/// parsed, as in a full load. That is still correct but gives no sign: a
/// `base` loaded with other [`LoadOptions::limits`] than `options` saves
/// nothing, so load the base with the same limits.
///
/// The cost is then about that of reading and hashing the tree, listing
/// its directories, parsing the changed chunks and the files that are not
/// chunks, and copying `base`'s chunks and uid index.
///
/// # Errors
/// Returns every diagnostic found, sorted by path and position, as
/// [`load_edited_in`] does.
pub fn load_next(
    root: &SourceRoot,
    options: &LoadOptions,
    base: &World,
    overlay: &Overlay,
) -> Result<World, Vec<Diagnostic>> {
    let base = (base.limits == within_format(options.limits)).then_some((base, None));
    load_recording(root, options, overlay, (false, base)).map(|(world, _)| world)
}

/// Loads the tree of an opened root as [`load_edited_in`] does, and also
/// returns the index of its references: every reference the loader
/// checks or follows, with its target, role, holder, file and span (see
/// [`index`]). The world, and on failure the diagnostics, are those
/// [`load_edited_in`] gives, with one exception: a tree whose index would
/// be too large to number is refused (see below).
///
/// Indexing costs memory in proportion to the references, about 36 bytes
/// each plus their distinct strings, and some time to sort them; the
/// other loads record nothing. Recording stops at the load's first
/// diagnostic, as the load then fails, so a broken tree costs about what
/// a plain load of it does. A tree with more references, distinct strings
/// or holders than 32 bits number is refused with a `source.budget`
/// diagnostic, which only an indexed load gives.
///
/// ```no_run
/// use tilewright_source::{LoadOptions, Overlay, SourceRoot, index::Target};
///
/// let root = SourceRoot::new(std::path::Path::new("content"));
/// let (_, index) = tilewright_source::load_indexed_in(&root, &LoadOptions::default(), &Overlay::new())
///     .map_err(|diagnostics| diagnostics.len())?;
/// for reference in index.to(Target::Definition { kind: "proto", id: "tree" }) {
///     println!("{} {:?} {:?}", reference.file(), reference.span(), reference.role());
/// }
/// # Ok::<(), usize>(())
/// ```
///
/// # Errors
/// Returns every diagnostic found, sorted by path and position, as
/// [`load_edited_in`] does; or, for a tree that otherwise loads but whose
/// references, distinct strings or holders are too many to number, one
/// `source.budget` diagnostic at `.`.
pub fn load_indexed_in(
    root: &SourceRoot,
    options: &LoadOptions,
    overlay: &Overlay,
) -> Result<(World, ReferenceIndex), Vec<Diagnostic>> {
    load_recording(root, options, overlay, (true, None)).map(indexed)
}

/// Loads the next revision of a world with its index: the tree of an
/// opened root, with `overlay` applied, as [`load_indexed_in`] loads it,
/// given `base`, a world and the index loaded with it before, such as the
/// revision an edit started from. The result is the one
/// [`load_indexed_in`] gives with the same arguments, the same world and
/// index or the same diagnostics, whatever `base` is; `base` only saves
/// work.
///
/// It takes chunks from the base world as [`load_next`] does, under the
/// same conditions, and copies the references of each chunk it takes from
/// the base index, instead of parsing the chunk again to record them; the
/// references of the chunks it parses are recorded as [`load_indexed_in`]
/// records them, and the index is then sorted as a whole. The index must
/// be the one loaded with the world, by [`load_indexed_in`] or
/// [`load_indexed_next`]: one loaded from a tree with another
/// [`World::source_digest`] saves nothing, and the tree is loaded and
/// indexed in full.
///
/// The cost is then about that of [`load_next`], plus copying the
/// references of the chunks taken and sorting all of them.
///
/// # Errors
/// Returns every diagnostic found, sorted by path and position, as
/// [`load_indexed_in`] does, including its `source.budget` diagnostic for
/// an index too large to number: references copied count as recorded
/// ones do.
pub fn load_indexed_next(
    root: &SourceRoot,
    options: &LoadOptions,
    (base, base_index): (&World, &ReferenceIndex),
    overlay: &Overlay,
) -> Result<(World, ReferenceIndex), Vec<Diagnostic>> {
    let base = (base.limits == within_format(options.limits)
        && base_index.source_digest() == base.source_digest)
        .then_some((base, Some(base_index)));
    load_recording(root, options, overlay, (true, base)).map(indexed)
}

/// The world of an indexed load and its finished index, which names the
/// world's source digest.
fn indexed((world, recorder): (World, Option<index::Recorder>)) -> (World, ReferenceIndex) {
    let mut index = recorder.map(index::Recorder::finish).unwrap_or_default();
    index.set_source_digest(world.source_digest);
    (world, index)
}

/// Loads the tree, recording its references when `record` is set, and
/// taking unchanged chunks from `base` as [`load_next`] does. A load that
/// records takes chunks only with the index loaded with the base world,
/// from which it copies their references; without one it takes nothing.
fn load_recording(
    root: &SourceRoot,
    options: &LoadOptions,
    overlay: &Overlay,
    (record, base): (bool, Option<(&World, Option<&ReferenceIndex>)>),
) -> Result<(World, Option<index::Recorder>), Vec<Diagnostic>> {
    let base = base
        .filter(|(_, index)| !record || index.is_some())
        .map(|(world, index)| (world, index.filter(|_| record)));
    // At least one diagnostic is kept, so a failed load always says why.
    let options = &LoadOptions {
        limits: within_format(options.limits),
        maximum_diagnostics: options.maximum_diagnostics.max(1),
        ..*options
    };
    // Each entry adds, replaces or removes a directory entry; more than a
    // load may list cannot load, and is not looked at.
    if overlay.len() > options.maximum_entries {
        return Err(vec![Diagnostic::file(
            ".",
            Code::Budget,
            format!(
                "the edits hold more than {} entries",
                options.maximum_entries
            ),
        )]);
    }
    // Every key must be a path a file could have, so no entry costs more
    // than a path does.
    if let Some(key) = overlay
        .keys()
        .find(|key| key.is_empty() || access::checked(key).is_err())
    {
        let shown = if key.len() <= 128 {
            format!("{key:?}")
        } else {
            format!("a path of {} bytes", key.len())
        };
        return Err(vec![Diagnostic::file(
            ".",
            Code::Path,
            format!("the edits name {shown}, which is not a path a file of the tree can have"),
        )]);
    }
    let mut diagnostics = Diagnostics::new(options.maximum_diagnostics);
    let mut tree = files::Tree::in_root(root.platform(), options, overlay, diagnostics.total());
    let mut references = schema::References::new(record, diagnostics.total());
    let mut reuse = base.map(|(world, index)| next::Reuse::new(world, index));
    let world = load_tree(
        &mut tree,
        (&mut references, reuse.as_mut()),
        &mut diagnostics,
    );
    // A uid read again that a chunk taken holds is a duplicate, which a
    // full load reports where it reads the second; so it is loaded fully.
    if reuse
        .as_ref()
        .is_some_and(|reuse| reuse.collides(references.claimed_uids()))
    {
        return load_recording(root, options, overlay, (record, None));
    }
    diagnostics.append(tree.take_diagnostics());
    match world {
        Some(world) if diagnostics.is_empty() => {
            let recorder = references.into_recorder();
            // An index that could not hold every reference is refused,
            // never cut short.
            if recorder.as_ref().is_some_and(index::Recorder::overflowed) {
                return Err(vec![Diagnostic::file(
                    ".",
                    Code::Budget,
                    "the tree has more references, strings or holders than an index can number",
                )]);
            }
            Ok((
                World {
                    source_digest: tree.digest(),
                    files: tree.take_files(),
                    ..world
                },
                recorder,
            ))
        }
        _ => Err(diagnostics.finish()),
    }
}

/// `limits`, each lowered to the format's own limit where it is higher.
fn within_format(limits: Limits) -> Limits {
    let format = Limits::default();
    Limits {
        max_input_bytes: limits.max_input_bytes.min(format.max_input_bytes),
        max_depth: limits.max_depth.min(format.max_depth),
        max_values: limits.max_values.min(format.max_values),
        max_array_items: limits.max_array_items.min(format.max_array_items),
        max_object_keys: limits.max_object_keys.min(format.max_object_keys),
        max_string_bytes: limits.max_string_bytes.min(format.max_string_bytes),
        max_number_bytes: limits.max_number_bytes.min(format.max_number_bytes),
        max_comments: limits.max_comments.min(format.max_comments),
        max_comment_bytes: limits.max_comment_bytes.min(format.max_comment_bytes),
        max_lines: limits.max_lines.min(format.max_lines),
        max_line_bytes: limits.max_line_bytes.min(format.max_line_bytes),
    }
}

fn load_tree(
    tree: &mut files::Tree,
    (references, mut reuse): (&mut schema::References, Option<&mut next::Reuse<'_>>),
    diagnostics: &mut Diagnostics,
) -> Option<World> {
    let manifest = profile::read_manifest(tree, references, diagnostics)?;
    let (mut profile, transitions_path) =
        profile::read_profile(tree, &manifest.profile, references, diagnostics)?;
    let definitions = defs::read_definitions(tree, &profile, references, diagnostics);
    // A transitions document that fails has reported why, so the load
    // fails with it.
    if let Some(path) = transitions_path {
        profile.transitions =
            transitions::read_transitions(tree, &path, &profile, references, diagnostics)
                .map(Arc::new);
    }
    let mut planes = BTreeMap::new();
    for plane in plane::read_planes(
        tree,
        &profile,
        &manifest.planes,
        (references, reuse.as_deref_mut()),
        diagnostics,
    ) {
        planes.insert(plane.id.clone(), plane);
    }
    let object_uids = match reuse {
        Some(reuse) => reuse.index(&planes),
        None => uid::index(&planes),
    };
    Some(World {
        needs: manifest.needs,
        profile,
        planes,
        definitions,
        variants: references.variants(),
        object_uids,
        source_digest: [0; 32],
        files: BTreeMap::new(),
        limits: tree.limits(),
    })
}

#[cfg(test)]
mod tests;
