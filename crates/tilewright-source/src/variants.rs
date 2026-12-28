// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Variants and mixes of a prototype (`docs/spec/FORMAT.md` section 11.1):
//! the looks one kind of object has, and how often each one stands
//! somewhere.
//!
//! [`World::object_variant`](crate::World::object_variant) and
//! [`World::object_fields`](crate::World::object_fields) are the one
//! resolver the compiler, editors and other tools share: they pick an
//! object's variant by its place, so the same world always shows the same
//! one.

use crate::{
    Code, FieldValue, Object,
    index::Holder,
    read::Reader,
    schema::{References, Schema, read_overrides},
    transitions::{MAXIMUM_VARIANTS, MAXIMUM_WEIGHT, Weights, variant_hash},
};
use std::{collections::BTreeMap, sync::Arc};
use tilewright_jsonc::Value;

/// The mix of an object that names neither a mix nor a variant, which every
/// prototype with variants has.
pub const DEFAULT_MIX: &str = "default";

/// Most mixes a prototype may have.
pub const MAXIMUM_MIXES: usize = 64;

/// What an object says about its variant.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VariantChoice {
    /// The mix of its prototype that its place picks from.
    Mix(String),
    /// Exactly this variant of its prototype.
    Variant(String),
}

/// One variant of a prototype.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectVariant {
    pub id: String,
    /// The object fields it sets, in source order.
    pub fields: Vec<(String, FieldValue)>,
}

/// One mix of a prototype: variants with weights, and a seed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Mix {
    seed: u32,
    /// Variant IDs with their weights, in document order.
    entries: Vec<(String, u32)>,
    weights: Weights,
}

impl Mix {
    #[must_use]
    pub const fn seed(&self) -> u32 {
        self.seed
    }

    /// Variant IDs with their weights, in document order: at least one.
    #[must_use]
    pub fn entries(&self) -> &[(String, u32)] {
        &self.entries
    }

    /// The ID of the variant that the tile `[x, y]` of `layer`, in plane
    /// coordinates, picks: by the hash and the rule that pick a terrain
    /// transition's variants (`docs/spec/FORMAT.md` section 13).
    #[must_use]
    pub fn pick(&self, layer: i32, [x, y]: [i64; 2]) -> &str {
        let index = self.weights.pick(variant_hash(self.seed, layer, x, y));
        // A mix always has an entry, and the index is one of them.
        self.entries.get(index).map_or("", |(id, _)| id.as_str())
    }
}

/// The variants of a prototype and the mixes they stand in.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectVariants {
    variants: BTreeMap<String, ObjectVariant>,
    mixes: BTreeMap<String, Mix>,
}

impl ObjectVariants {
    /// Variants by ID.
    #[must_use]
    pub const fn variants(&self) -> &BTreeMap<String, ObjectVariant> {
        &self.variants
    }

    /// Mixes by ID; [`DEFAULT_MIX`] is one of them.
    #[must_use]
    pub const fn mixes(&self) -> &BTreeMap<String, Mix> {
        &self.mixes
    }

    /// The variant an object with this choice has at tile `tile` of
    /// `layer`, in plane coordinates. `None` only for a choice that names
    /// a variant or mix the prototype does not have, which no loaded object
    /// does.
    #[must_use]
    pub fn pick(
        &self,
        choice: Option<&VariantChoice>,
        layer: i32,
        tile: [i64; 2],
    ) -> Option<&ObjectVariant> {
        let mix = match choice {
            Some(VariantChoice::Variant(id)) => return self.variants.get(id),
            Some(VariantChoice::Mix(id)) => id,
            None => DEFAULT_MIX,
        };
        self.variants.get(self.mixes.get(mix)?.pick(layer, tile))
    }
}

/// The fields of `object` with those of its variant: the object's own, then
/// each of the variant's that the object does not set itself.
pub(crate) fn fields_with<'a>(
    object: &'a Object,
    variant: Option<&'a ObjectVariant>,
) -> Vec<(&'a str, &'a FieldValue)> {
    let borrow = |(name, value): &'a (String, FieldValue)| (name.as_str(), value);
    let mut fields: Vec<_> = object.fields.iter().map(borrow).collect();
    if let Some(variant) = variant {
        // Sorted, so the work stays close to the number of fields.
        let mut own: Vec<&str> = fields.iter().map(|(name, _)| *name).collect();
        own.sort_unstable();
        fields.extend(
            variant
                .fields
                .iter()
                .map(borrow)
                .filter(|(name, _)| own.binary_search(name).is_err()),
        );
    }
    fields
}

/// Reads the `variants` and `mixes` of the prototype `proto`, the
/// definition `root`, and records them unless they have problems, which are
/// reported.
pub(crate) fn read_variants<'a>(
    reader: &Reader<'a>,
    (root, holder): (&'a Value, Holder<'_>),
    proto: &str,
    object_fields: &Arc<Schema>,
    references: &mut References,
) {
    let read = read_maps(reader, (root, holder), object_fields, references);
    if let Some(variants) = read {
        references.prototype_read(proto, variants);
    }
}

/// The variants of the definition `root`: `Some(None)` for one without any,
/// and `None` for one whose problems have been reported.
#[allow(clippy::option_option)]
fn read_maps<'a>(
    reader: &Reader<'a>,
    (root, holder): (&'a Value, Holder<'_>),
    object_fields: &Arc<Schema>,
    references: &mut References,
) -> Option<Option<ObjectVariants>> {
    let (variants, mixes) = match (root.member("variants"), root.member("mixes")) {
        (None, None) => return Some(None),
        (Some(variants), Some(mixes)) => (&variants.value, &mixes.value),
        (Some(present), None) | (None, Some(present)) => {
            reader.report(
                present.key_span,
                Code::MissingKey,
                "a prototype has both \"variants\" and \"mixes\", or neither",
            );
            return None;
        }
    };
    let variants = read_map(
        reader,
        variants,
        MAXIMUM_VARIANTS,
        "variants",
        |id, value| {
            let fields = read_overrides(reader, holder, value, object_fields, references)?;
            Some(ObjectVariant {
                id: id.to_owned(),
                fields,
            })
        },
    );
    // Mixes are checked against the variants the document names, whether or
    // not each of them read.
    let named = root.get("variants");
    let has = |id: &str| named.is_some_and(|variants| variants.get(id).is_some());
    let mixes_value = mixes;
    let mixes = read_map(reader, mixes, MAXIMUM_MIXES, "mixes", |_, value| {
        read_mix(reader, value, &has)
    });
    if mixes_value.as_object().is_some() && mixes_value.get(DEFAULT_MIX).is_none() {
        reader.report(
            mixes_value.span(),
            Code::MissingKey,
            format!("mixes must have the mix \"{DEFAULT_MIX}\""),
        );
        return None;
    }
    Some(Some(ObjectVariants {
        variants: variants?,
        mixes: mixes?,
    }))
}

/// Reads an object of 1 to `maximum` entries keyed by identifiers. Every
/// entry is read, so each reports its own problems.
fn read_map<'a, T>(
    reader: &Reader<'a>,
    value: &'a Value,
    maximum: usize,
    what: &str,
    mut read: impl FnMut(&str, &'a Value) -> Option<T>,
) -> Option<BTreeMap<String, T>> {
    let members = reader.members(value)?;
    // The count is capped before the entries are read.
    if members.is_empty() || members.len() > maximum {
        reader.report(
            value.span(),
            Code::Range,
            format!("{what} must have 1 to {maximum} entries"),
        );
        return None;
    }
    let mut entries = BTreeMap::new();
    let mut ok = true;
    for member in members {
        let named = reader.key_identifier(member);
        match read(&member.key, &member.value) {
            Some(entry) if named => {
                entries.insert(member.key.clone(), entry);
            }
            _ => ok = false,
        }
    }
    ok.then_some(entries)
}

/// Reads a mix: `{"seed", "of": [...]}`.
fn read_mix<'a>(reader: &Reader<'a>, value: &'a Value, has: &impl Fn(&str) -> bool) -> Option<Mix> {
    let mix = reader.object(value, &["seed", "of"])?;
    let seed = match mix.get("seed") {
        Some(seed) => reader.u32(seed, 0),
        None => Some(0),
    };
    let of = reader.required(mix, "of")?;
    let items = reader.array(of)?;
    if items.is_empty() || items.len() > MAXIMUM_VARIANTS {
        reader.report(
            of.span(),
            Code::Range,
            format!("a mix must list 1 to {MAXIMUM_VARIANTS} variants"),
        );
        return None;
    }
    let mut entries: Vec<(String, u32)> = Vec::with_capacity(items.len());
    let mut ok = true;
    for item in items {
        let Some((id, weight, span)) = read_entry(reader, item) else {
            ok = false;
            continue;
        };
        // At most 256 entries, so a scan is enough.
        if entries.iter().any(|(other, _)| *other == id) {
            reader.report(span, Code::Duplicate, format!("\"{id}\" is listed twice"));
            ok = false;
        } else if !has(&id) {
            reader.report(
                span,
                Code::Reference,
                format!("the prototype has no variant \"{id}\""),
            );
            ok = false;
        }
        entries.push((id, weight));
    }
    let seed = seed?;
    ok.then(|| Mix {
        seed,
        weights: Weights::new(entries.iter().map(|(_, weight)| *weight)),
        entries,
    })
}

/// One entry of a mix, a variant ID or `{"variant": id, "weight": n}`: its
/// variant, its weight and where the variant is named.
fn read_entry<'a>(
    reader: &Reader<'a>,
    value: &'a Value,
) -> Option<(String, u32, tilewright_jsonc::Span)> {
    match value {
        Value::String { .. } => Some((reader.identifier(value)?, 1, value.span())),
        Value::Object { .. } => {
            let entry = reader.object(value, &["variant", "weight"])?;
            let variant = reader.required(entry, "variant");
            let weight = match entry.get("weight") {
                Some(weight) => reader
                    .integer(weight, 1, i64::from(MAXIMUM_WEIGHT))
                    .and_then(|weight| u32::try_from(weight).ok()),
                None => Some(1),
            };
            let variant = variant?;
            Some((reader.identifier(variant)?, weight?, variant.span()))
        }
        _ => {
            reader.report(
                value.span(),
                Code::Type,
                format!(
                    "expected a variant or {{\"variant\", \"weight\"}}, found {}",
                    value.kind()
                ),
            );
            None
        }
    }
}
