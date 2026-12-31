//! The first page: the text of the user in one size and then in many, and the alphabet.

use crate::buffer::{Buffer, area, color};
use crate::font::{FIRST_DRAWING, Font, Run};
use crate::paint::ONE_LINE;
use ordenes::either;

pub const MARGIN: i32 = 28;
const SIZES: [i32; 8] = [12, 14, 18, 24, 36, 48, 60, 72];
const ALPHABET: [&str; 4] = [
    "ABCDEFGHIJKLMNÑOPQRSTUVWXYZ",
    "abcdefghijklmnñopqrstuvwxyz",
    "0123456789",
    "áéíóúüç ¿?¡! «» “” ‘’ () [] {} .,:;… @#&%€$ + − × = / * —",
];
const ALPHABET_SIZE: i32 = 28;

/// What is written until the user writes something else.
pub fn usual_text() -> &'static str {
    either!(
        "El veloz murciélago hindú comía feliz cardillo y kiwi. La cigüeña tocaba el saxofón \
         detrás del palenque de paja.",
        "The quick brown fox jumps over the lazy dog. Sphinx of black quartz, judge my vow."
    )
}

/// What is shown of a font of drawings.
pub fn own_text(font: &Font) -> String {
    let all = font.characters();
    let has_drawings = all.iter().any(|one| one.code >= FIRST_DRAWING);
    let codes = all
        .iter()
        .filter(|one| !has_drawings || one.code >= FIRST_DRAWING);
    let letters = codes.filter_map(|one| char::from_u32(one.code));
    let mut text = String::new();
    for (at, letter) in letters.take(60).enumerate() {
        if at > 0 && at % 6 == 0 {
            text.push(' ');
        }
        text.push(letter);
    }
    text
}

/// A line of the page.
struct Line {
    run: Run,
    /// Where the letters stand.
    base: i32,
    size: i32,
    label: Option<String>,
}

pub struct Page {
    lines: Vec<Line>,
    /// Where there is a line between two parts, with the title of the second one.
    parts: Vec<(i32, &'static str)>,
    pub height: i32,
}

/// Cuts the text into the lines that fit in that width.
fn wrap(font: &Font, text: &str, size: f32, width: f32) -> Vec<Run> {
    let mut lines = Vec::new();
    let mut line = String::new();
    let space = font.shape(" ").width(size);
    let mut used = 0.0;
    for word in text.split_whitespace() {
        let mut rest = word;
        loop {
            let wide = font.shape(rest).width(size);
            let before = if line.is_empty() { 0.0 } else { space };
            if used + before + wide <= width {
                if !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(rest);
                used += before + wide;
                break;
            }
            if !line.is_empty() {
                lines.push(font.shape(&line));
                line.clear();
                used = 0.0;
                continue;
            }
            // Not even alone: it is cut where it fits.
            let ends = rest
                .char_indices()
                .map(|(at, letter)| at + letter.len_utf8());
            let ends: Vec<usize> = ends.collect();
            let fits = |&end: &usize| font.shape(&rest[..end]).width(size) <= width;
            let count = ends.partition_point(fits).max(1);
            let end = ends[count - 1];
            lines.push(font.shape(&rest[..end]));
            rest = &rest[end..];
            if rest.is_empty() {
                break;
            }
        }
    }
    if !line.is_empty() {
        lines.push(font.shape(&line));
    }
    lines
}

/// Where the samples of all the sizes start, after their size.
const LABEL: i32 = 40;

impl Page {
    pub fn new(font: &Font, text: &str, size: i32, width: i32) -> Self {
        const GAP: i32 = 22;
        const TITLE: i32 = 34;
        let (up, down) = font.line();
        let across = (width - 2 * MARGIN).max(40) as f32;
        let (mut lines, mut parts) = (Vec::new(), Vec::new());
        let mut top = 18;
        let mut put = |top: &mut i32, run: Run, size: i32, label: Option<String>| {
            let base = *top + (up * size as f32).ceil() as i32;
            *top = base + (down * size as f32).ceil() as i32;
            lines.push(Line {
                run,
                base,
                size,
                label,
            });
        };
        for run in wrap(font, text, size as f32, across) {
            put(&mut top, run, size, None);
        }
        top += GAP;
        parts.push((top, either!("Todos los tamaños", "All the sizes")));
        top += TITLE;
        for size in SIZES {
            put(&mut top, font.shape(text), size, Some(size.to_string()));
            top += 6;
        }
        let kept = ALPHABET.map(|line| {
            let has =
                |letter: &char| *letter == ' ' || font.covers(letter.encode_utf8(&mut [0; 4]));
            line.chars().filter(has).collect::<String>()
        });
        if kept.iter().any(|line| !line.trim().is_empty()) {
            top += GAP;
            parts.push((top, either!("Letras y signos", "Letters and signs")));
            top += TITLE;
            for line in kept {
                for run in wrap(font, &line, ALPHABET_SIZE as f32, across) {
                    put(&mut top, run, ALPHABET_SIZE, None);
                    top += 4;
                }
            }
        }
        Self {
            lines,
            parts,
            height: top + GAP,
        }
    }

    pub fn draw(&self, buffer: &mut Buffer, font: &Font, scroll: i32, small: usize) {
        let right = buffer.width - MARGIN;
        for &(top, title) in &self.parts {
            let top = top - scroll;
            buffer.fill(area(MARGIN, top, right, top + 1), color::LINE);
            let place = area(MARGIN, top + 8, right, top + 26);
            buffer.text(title, place, small, color::GRAY, ONE_LINE);
        }
        for line in &self.lines {
            let base = line.base - scroll;
            // The letters can stick out of their line.
            if base < -line.size || base > buffer.height + 2 * line.size {
                continue;
            }
            let mut left = MARGIN;
            if let Some(label) = &line.label {
                let place = area(MARGIN, base - 14, MARGIN + LABEL, base + 4);
                buffer.text(label, place, small, color::GRAY, ONE_LINE);
                left += LABEL;
            }
            let (at, size) = ((left as f32, base as f32), line.size as f32);
            buffer.sample(font, &line.run, at, size, right as f32, color::TEXT);
        }
        // What does not fit in the width is hidden.
        buffer.fill(area(right, 0, buffer.width, buffer.height), color::WHITE);
    }
}
