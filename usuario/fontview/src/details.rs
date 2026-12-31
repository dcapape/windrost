//! The third page: what the file says about itself.

use crate::blocks;
use crate::buffer::{Buffer, area, color};
use crate::font::Font;
use crate::library::Family;
use crate::paint::SEVERAL_LINES;
use ordenes::either;
use ttf_parser::{Permissions, name_id};

const MARGIN: i32 = 28;
const NAMES: i32 = 190;

/// Each fact with its name.
pub struct Details(Vec<(&'static str, String)>);

/// What a feature of OpenType does, for those that are seen most.
fn feature(tag: &str) -> Option<&'static str> {
    Some(match tag {
        "liga" => either!("ligaduras", "ligatures"),
        "dlig" => either!("ligaduras de adorno", "discretionary ligatures"),
        "smcp" => either!("versalitas", "small capitals"),
        "c2sc" => either!("mayúsculas como versalitas", "capitals as small capitals"),
        "onum" => either!("números de estilo antiguo", "old-style figures"),
        "lnum" => either!("números de la altura de las mayúsculas", "lining figures"),
        "tnum" => either!("números del mismo ancho", "tabular figures"),
        "pnum" => either!("números de ancho propio", "proportional figures"),
        "frac" => either!("fracciones", "fractions"),
        "sups" => either!("superíndices", "superscripts"),
        "subs" => either!("subíndices", "subscripts"),
        "ordn" => either!("ordinales", "ordinals"),
        "zero" => either!("cero con barra", "slashed zero"),
        "swsh" => either!("rasgos", "swashes"),
        "hist" => either!("formas históricas", "historical forms"),
        "salt" => either!("formas alternativas", "stylistic alternates"),
        "kern" => either!("espaciado por parejas", "kerning"),
        "case" => either!("signos para mayúsculas", "case-sensitive forms"),
        _ => return None,
    })
}

fn features(font: &Font) -> String {
    let tables = font.face().tables();
    let all = [tables.gsub, tables.gpos].into_iter().flatten();
    let tags = all.flat_map(|table| table.features.into_iter().map(|one| one.tag.to_string()));
    let mut tags: Vec<String> = tags.collect();
    tags.sort();
    tags.dedup();
    let sets = tags.iter().filter(|tag| tag.starts_with("ss")).count();
    let mut found: Vec<String> = tags
        .iter()
        .filter_map(|tag| Some(format!("{} ({tag})", feature(tag)?)))
        .collect();
    match sets {
        0 => {}
        1 => found.push(either!("un conjunto de estilo", "a stylistic set").into()),
        _ => found.push(either!(
            format!("{sets} conjuntos de estilo"),
            format!("{sets} stylistic sets")
        )),
    }
    found.join(", ")
}

/// `1234567` with its thousands apart.
fn grouped(number: usize) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push(' ');
        }
        text.push(digit);
    }
    text
}

impl Details {
    pub fn new(family: &Family, font: &Font) -> Self {
        let mut all = Vec::new();
        let mut add = |name, value: Option<String>| {
            if let Some(value) = value.filter(|value| !value.is_empty()) {
                all.push((name, value));
            }
        };
        let face = font.face();
        add(
            either!("Nombre completo", "Full name"),
            font.text(name_id::FULL_NAME),
        );
        // It is the one that programs have to ask for, and is not always that of the family.
        let own = font.text(name_id::FAMILY);
        add(
            either!("En los programas", "In programs"),
            own.filter(|own| *own != font.family),
        );
        add(
            either!("Hace de", "Stands for"),
            family.stands_for.map(|windows| {
                either!(
                    format!("{windows}: la reciben los programas y documentos que la piden"),
                    format!("{windows}: programs and documents that ask for it get this one")
                )
            }),
        );
        add(
            either!("Estilo", "Style"),
            Some(either!(
                format!("{}, grosor {}", font.style, font.weight),
                format!("{}, weight {}", font.style, font.weight)
            )),
        );
        add(either!("Versión", "Version"), font.text(name_id::VERSION));
        add(either!("Diseño", "Designer"), font.text(name_id::DESIGNER));
        add(
            either!("Fabricante", "Manufacturer"),
            font.text(name_id::MANUFACTURER),
        );
        add(
            either!("Descripción", "Description"),
            font.text(name_id::DESCRIPTION),
        );
        add("Copyright", font.text(name_id::COPYRIGHT_NOTICE));
        add(either!("Licencia", "License"), font.text(name_id::LICENSE));
        add(
            either!("Dirección de la licencia", "License address"),
            font.text(name_id::LICENSE_URL),
        );
        add(
            either!("En documentos", "In documents"),
            face.permissions().map(|permission| {
                match permission {
                    Permissions::Installable => either!(
                        "se puede incluir en ellos sin límites",
                        "it can be embedded without limits"
                    ),
                    Permissions::Editable => either!(
                        "se puede incluir en los que se editan",
                        "it can be embedded in those that are edited"
                    ),
                    Permissions::PreviewAndPrint => either!(
                        "se puede incluir para verlos e imprimirlos",
                        "it can be embedded to view and print them"
                    ),
                    Permissions::Restricted => either!(
                        "no se puede incluir sin permiso de su dueño",
                        "it cannot be embedded without permission of its owner"
                    ),
                }
                .into()
            }),
        );
        add(either!("Archivo", "File"), Some(font.path.clone()));
        let kind = match (face.tables().glyf, face.is_variable()) {
            (Some(_), false) => "TrueType",
            (None, false) => "OpenType (CFF)",
            (Some(_), true) => either!("TrueType variable", "variable TrueType"),
            (None, true) => either!("OpenType variable", "variable OpenType"),
        };
        let kib = grouped(font.data.len().div_ceil(1024));
        add(
            either!("Formato", "Format"),
            Some(either!(
                format!("{kind}, {kib} KB"),
                format!("{kind}, {kib} KB")
            )),
        );
        let is_fixed = match face.is_monospaced() {
            true => either!(", todos del mismo ancho", ", all of the same width"),
            false => "",
        };
        let glyphs = grouped(face.number_of_glyphs().into());
        let count = grouped(font.characters().len());
        add(
            either!("Contenido", "Contents"),
            Some(either!(
                format!("{count} caracteres, con {glyphs} glifos{is_fixed}"),
                format!("{count} characters, with {glyphs} glyphs{is_fixed}")
            )),
        );
        let block = |code: u32| blocks::of(code);
        let groups = font
            .characters()
            .chunk_by(|a, b| block(a.code) == block(b.code));
        let mut found: Vec<(&str, usize)> = Vec::new();
        for group in groups {
            let name = blocks::name(block(group[0].code));
            match found.iter_mut().find(|one| one.0 == name) {
                Some(one) => one.1 += group.len(),
                None => found.push((name, group.len())),
            }
        }
        let found: Vec<String> = found
            .into_iter()
            .map(|(name, count)| format!("{name} ({count})"))
            .collect();
        add(either!("Bloques", "Blocks"), Some(found.join(", ")));
        add(
            either!("Funciones OpenType", "OpenType features"),
            Some(features(font)),
        );
        Self(all)
    }

    /// Draws it and returns how high it is.
    pub fn draw(&self, buffer: &mut Buffer, scroll: i32, font: usize) -> i32 {
        const GAP: i32 = 11;
        let mut top = 18 - scroll;
        let right = buffer.width - MARGIN;
        for (name, value) in &self.0 {
            let place = area(MARGIN, top, MARGIN + NAMES - 12, top + 40);
            buffer.text(name, place, font, color::GRAY, SEVERAL_LINES);
            let place = area(MARGIN + NAMES, top, right, i32::MAX / 2);
            top += buffer.text(value, place, font, color::TEXT, SEVERAL_LINES) + GAP;
        }
        top + scroll + MARGIN
    }

    /// To copy it.
    pub fn text(&self) -> String {
        let lines = self.0.iter();
        lines
            .map(|(name, value)| format!("{name}: {value}\r\n"))
            .collect()
    }
}
