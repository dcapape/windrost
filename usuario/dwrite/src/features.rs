//! Qué ajustes de letra tiene una fuente para una escritura y a qué letras tocan.

use crate::fonts::Font;
use alloc::vec::Vec;
use ttf_parser::gpos::PositioningSubtable;
use ttf_parser::gsub::{SingleSubstitution, SubstitutionSubtable};
use ttf_parser::opentype_layout::{
    ChainedContextLookup, ContextLookup, Coverage, LayoutTable, LookupSubtable,
    SequenceLookupRecord,
};
use ttf_parser::{GlyphId, LazyArray16, Tag};
use unicode_script::Script;

/// Los que se usan sin pedirlos.
const USUAL: [&[u8; 4]; 7] = [
    b"ccmp", b"locl", b"rlig", b"calt", b"clig", b"liga", b"rclt",
];

/// Los ajustes de esa escritura: su nombre y sus números de búsqueda.
fn features(table: LayoutTable<'static>, script: Script) -> Vec<(Tag, Vec<u16>)> {
    let name = script.short_name().to_ascii_lowercase();
    let name: Option<[u8; 4]> = name.as_bytes().try_into().ok();
    let names = [name.as_ref(), Some(b"DFLT"), Some(b"latn")];
    let mut names = names.into_iter().flatten().map(Tag::from_bytes);
    let Some(own) = names.find_map(|name| table.scripts.find(name)) else {
        return Vec::new();
    };
    let languages = own.default_language.into_iter().chain(own.languages);
    let Some(language) = languages.into_iter().next() else {
        return Vec::new();
    };
    let indices = language.feature_indices.into_iter();
    indices
        .filter_map(|index| table.features.get(index))
        .map(|feature| (feature.tag, feature.lookup_indices.into_iter().collect()))
        .collect()
}

/// Las letras a las que tocan esas búsquedas y, con `is_deep`, las que hagan ellas a su vez.
fn covered<T: LookupSubtable<'static>>(
    table: LayoutTable<'static>,
    mut pending: Vec<u16>,
    is_deep: bool,
    read: impl Fn(T) -> (Coverage<'static>, Vec<u16>),
) -> Vec<Coverage<'static>> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(&index) = pending.get(at) {
        at += 1;
        let Some(lookup) = table.lookups.get(index) else {
            continue;
        };
        for (coverage, others) in lookup.subtables.into_iter::<T>().map(&read) {
            found.push(coverage);
            for other in others.into_iter().filter(|_| is_deep) {
                if !pending.contains(&other) {
                    pending.push(other);
                }
            }
        }
    }
    found
}

fn chosen(table: LayoutTable<'static>, script: Script, wanted: impl Fn(Tag) -> bool) -> Vec<u16> {
    let all = features(table, script).into_iter();
    let chosen = all.filter(|(tag, _)| wanted(*tag));
    chosen.flat_map(|(_, lookups)| lookups).collect()
}

fn substitutions(
    font: &Font,
    script: Script,
    is_deep: bool,
    wanted: impl Fn(Tag) -> bool,
) -> Vec<Coverage<'static>> {
    let Some(table) = font.face.tables().gsub else {
        return Vec::new();
    };
    let first = chosen(table, script, wanted);
    covered(table, first, is_deep, |subtable: SubstitutionSubtable| {
        let others = match &subtable {
            SubstitutionSubtable::Context(context) => nested(context),
            SubstitutionSubtable::ChainContext(context) => nested_in_chain(context),
            _ => Vec::new(),
        };
        (subtable.coverage(), others)
    })
}

/// Las que se juntan con otra que tienen delante para hacer una sola.
fn joined(font: &Font, script: Script, wanted: Tag) -> Vec<GlyphId> {
    let Some(table) = font.face.tables().gsub else {
        return Vec::new();
    };
    let lookups = chosen(table, script, |tag| tag == wanted).into_iter();
    lookups
        .filter_map(|index| table.lookups.get(index))
        .flat_map(|lookup| lookup.subtables.into_iter::<SubstitutionSubtable>())
        .filter_map(|subtable| match subtable {
            SubstitutionSubtable::Ligature(own) => Some(own.ligature_sets),
            _ => None,
        })
        .flat_map(|sets| sets.into_iter().flatten())
        .flat_map(|ligature| ligature.components)
        .collect()
}

fn positions(font: &Font, script: Script, wanted: Tag) -> Vec<Coverage<'static>> {
    let Some(table) = font.face.tables().gpos else {
        return Vec::new();
    };
    let first = chosen(table, script, |tag| tag == wanted);
    covered(table, first, true, |subtable: PositioningSubtable| {
        let others = match &subtable {
            PositioningSubtable::Context(context) => nested(context),
            PositioningSubtable::ChainContext(context) => nested_in_chain(context),
            _ => Vec::new(),
        };
        (subtable.coverage(), others)
    })
}

fn numbers(lookups: LazyArray16<SequenceLookupRecord>) -> Vec<u16> {
    let numbers = lookups.into_iter().map(|one| one.lookup_list_index);
    numbers.collect()
}

/// Los demás ajustes que hace uno que mira las letras de alrededor.
fn nested(context: &ContextLookup) -> Vec<u16> {
    match *context {
        ContextLookup::Format1 { sets, .. } | ContextLookup::Format2 { sets, .. } => {
            let rules = sets.into_iter().flatten();
            rules.flat_map(|rule| numbers(rule.lookups)).collect()
        }
        ContextLookup::Format3 { lookups, .. } => numbers(lookups),
    }
}

fn nested_in_chain(context: &ChainedContextLookup) -> Vec<u16> {
    match *context {
        ChainedContextLookup::Format1 { sets, .. } | ChainedContextLookup::Format2 { sets, .. } => {
            let rules = sets.into_iter().flatten();
            rules.flat_map(|rule| numbers(rule.lookups)).collect()
        }
        ChainedContextLookup::Format3 { lookups, .. } => numbers(lookups),
    }
}

/// Las letras que pueden cambiar al ponerlas juntas.
pub struct Usual(Vec<Coverage<'static>>);

impl Usual {
    pub fn of(font: &Font, script: Script) -> Self {
        let is_usual = |tag: Tag| USUAL.iter().any(|name| tag == Tag::from_bytes(name));
        Self(substitutions(font, script, false, is_usual))
    }

    pub fn touches(&self, glyph: u16) -> bool {
        self.0.iter().any(|own| own.contains(GlyphId(glyph)))
    }
}

/// Todos, con sus cuatro letras como las guarda Windows.
pub fn tags(font: &Font, script: Script) -> Vec<u32> {
    let tables = font.face.tables();
    let both = [tables.gsub, tables.gpos].into_iter().flatten();
    let tags = both.flat_map(|table| features(table, script));
    let mut tags: Vec<u32> = tags.map(|(tag, _)| tag.0.swap_bytes()).collect();
    tags.sort_unstable();
    tags.dedup();
    tags
}

/// Si ese ajuste cambia cada una de esas letras.
pub fn applies(font: &Font, script: Script, tag: u32, glyphs: &[u16]) -> Vec<u8> {
    let tag = Tag(tag.swap_bytes());
    let mut found = substitutions(font, script, true, |own| own == tag);
    found.extend(positions(font, script, tag));
    let joined = joined(font, script, tag);
    let is_touched = |&glyph: &u16| {
        let glyph = GlyphId(glyph);
        (joined.contains(&glyph) || found.iter().any(|own| own.contains(glyph))) as u8
    };
    glyphs.iter().map(is_touched).collect()
}

/// Con qué se cambian las letras al escribir de arriba abajo, en cualquier escritura.
fn upright_lookups(font: &Font) -> impl Iterator<Item = SubstitutionSubtable<'static>> {
    let table = font.face.tables().gsub;
    let features = table.into_iter().flat_map(|table| {
        let own = table.features.into_iter();
        let own = own.filter(|feature| feature.tag == Tag::from_bytes(b"vert"));
        own.flat_map(move |feature| feature.lookup_indices)
            .filter_map(move |index| table.lookups.get(index))
    });
    features.flat_map(|lookup| lookup.subtables.into_iter::<SubstitutionSubtable>())
}

pub fn has_upright(font: &Font) -> bool {
    upright_lookups(font).next().is_some()
}

/// El dibujo que tiene una letra cuando va de pie, si es otro.
pub fn upright(font: &Font, glyph: u16) -> Option<u16> {
    let id = GlyphId(glyph);
    upright_lookups(font).find_map(|subtable| match subtable {
        SubstitutionSubtable::Single(SingleSubstitution::Format1 { coverage, delta }) => {
            let is_changed = coverage.contains(id);
            is_changed.then(|| glyph.wrapping_add_signed(delta))
        }
        SubstitutionSubtable::Single(SingleSubstitution::Format2 {
            coverage,
            substitutes,
        }) => substitutes.get(coverage.get(id)?).map(|glyph| glyph.0),
        _ => None,
    })
}
