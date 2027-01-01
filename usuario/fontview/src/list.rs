//! The families, on the left: each name written with its own font.

use crate::buffer::{Buffer, area, color};
use crate::font::Font;
use crate::library::Family;
use crate::paint::ONE_LINE;
use ordenes::either;

pub const ROW: i32 = 54;

/// The one that represents the family: the most usual of its styles.
pub fn plain(family: &Family) -> usize {
    let far = |font: &Font| (font.is_italic, font.weight.abs_diff(400));
    let fonts = family.fonts.iter().enumerate();
    let best = fonts.min_by_key(|(_, font)| far(font));
    best.map_or(0, |(at, _)| at)
}

fn note(family: &Family) -> String {
    let count = family.fonts.len();
    let styles = match count {
        1 => either!("un estilo", "one style").into(),
        _ => either!(format!("{count} estilos"), format!("{count} styles")),
    };
    match family.stands_for {
        _ if family.is_open => either!(
            format!("{styles}  ·  abierta de un archivo"),
            format!("{styles}  ·  opened from a file")
        ),
        Some(windows) => either!(
            format!("{styles}  ·  hace de {windows}"),
            format!("{styles}  ·  stands for {windows}")
        ),
        None => styles,
    }
}

/// `families` are those that are listed, and `chosen` a place in them.
pub fn draw(
    buffer: &mut Buffer,
    families: &[&Family],
    (scroll, chosen, hot, is_focused): (i32, Option<usize>, Option<usize>, bool),
    small: usize,
    interface: usize,
) {
    const SIZE: f32 = 21.0;
    const INDENT: i32 = 14;
    buffer.fill(area(0, 0, buffer.width, buffer.height), color::PANEL);
    if families.is_empty() {
        let place = area(INDENT, 12, buffer.width - 8, 34);
        let text = either!("No hay ninguna así.", "There is none like that.");
        buffer.text(text, place, small, color::GRAY, ONE_LINE);
    }
    let first = (scroll / ROW).max(0) as usize;
    for (at, family) in families.iter().enumerate().skip(first) {
        let top = at as i32 * ROW - scroll;
        if top >= buffer.height {
            break;
        }
        let row = area(6, top + 1, buffer.width - 6, top + ROW - 1);
        if chosen == Some(at) {
            buffer.fill_round(row, 6.0, color::CHOSEN);
            if is_focused {
                let mark = area(6, top + 15, 9, top + ROW - 15);
                buffer.fill(mark, color::ACCENT);
            }
        } else if hot == Some(at) {
            buffer.fill_round(row, 6.0, color::HOT);
        }
        let font = family.fonts[plain(family)];
        let right = buffer.width - 10;
        if font.covers(&family.name) {
            let run = font.shape(&family.name);
            let place = (INDENT as f32, (top + 28) as f32);
            // A very wide one is made smaller instead of being cut.
            let width = (right - INDENT) as f32;
            let size = (SIZE * width / run.width(SIZE).max(1.0)).min(SIZE);
            buffer.sample(font, &run, place, size, right as f32, color::TEXT);
        } else {
            let place = area(INDENT, top + 8, right, top + 32);
            buffer.text(&family.name, place, interface, color::TEXT, ONE_LINE);
        }
        let place = area(INDENT, top + 33, right, top + 50);
        buffer.text(&note(family), place, small, color::GRAY, ONE_LINE);
    }
}
