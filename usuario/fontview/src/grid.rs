//! The second page: all the characters of the font, by blocks, and the chosen one in large.

use crate::blocks;
use crate::buffer::{Buffer, area, color};
use crate::font::{Character, Font};
use crate::native::Rect;
use crate::paint::{ONE_LINE, SEVERAL_LINES};
use ordenes::either;
use std::ops::Range;

const MARGIN: i32 = 20;
const CELL: i32 = 48;
const HEADING: i32 = 38;
/// That of the chosen one, on the right.
const PANEL: i32 = 230;

struct Row {
    top: i32,
    kind: Kind,
}

enum Kind {
    Heading(Option<usize>, usize),
    /// The places of its characters.
    Cells(Range<usize>),
}

pub struct Grid {
    rows: Vec<Row>,
    columns: usize,
    pub height: i32,
}

/// Which way the keyboard goes.
#[derive(Clone, Copy)]
pub enum Step {
    Left,
    Right,
    Up,
    Down,
}

impl Grid {
    pub fn new(font: &Font, width: i32) -> Self {
        let columns = ((width - PANEL - 2 * MARGIN) / CELL).max(1) as usize;
        let (mut rows, mut top, mut start) = (Vec::new(), 4, 0);
        let block = |one: &Character| blocks::of(one.code);
        for group in font.characters().chunk_by(|a, b| block(a) == block(b)) {
            rows.push(Row {
                top,
                kind: Kind::Heading(block(&group[0]), group.len()),
            });
            top += HEADING;
            for at in (0..group.len()).step_by(columns) {
                let end = (at + columns).min(group.len());
                rows.push(Row {
                    top,
                    kind: Kind::Cells(start + at..start + end),
                });
                top += CELL;
            }
            start += group.len();
        }
        Self {
            rows,
            columns,
            height: top + MARGIN,
        }
    }

    /// Those that are seen.
    fn seen(&self, scroll: i32, height: i32) -> &[Row] {
        let first = self.rows.partition_point(|row| row.top + CELL < scroll);
        let last = self.rows.partition_point(|row| row.top < scroll + height);
        &self.rows[first..last.max(first)]
    }

    /// The place of the character at a point of the page.
    pub fn at(&self, x: i32, y: i32) -> Option<usize> {
        let row = self
            .rows
            .partition_point(|row| row.top <= y)
            .checked_sub(1)?;
        let row = &self.rows[row];
        let column = usize::try_from((x - MARGIN).div_euclid(CELL)).ok()?;
        match &row.kind {
            Kind::Cells(range) if y < row.top + CELL => range.clone().nth(column),
            _ => None,
        }
    }

    /// From where to where the row of that one goes.
    pub fn row_of(&self, chosen: usize) -> Option<(i32, i32)> {
        let has = |row: &&Row| matches!(&row.kind, Kind::Cells(range) if range.contains(&chosen));
        let row = self.rows.iter().find(has)?;
        // With the heading, if it is right above.
        Some((row.top - HEADING, row.top + CELL))
    }

    pub fn step(&self, chosen: usize, step: Step, count: usize) -> usize {
        let last = count.saturating_sub(1);
        let cells = |row: &Row| match &row.kind {
            Kind::Cells(range) => Some(range.clone()),
            _ => None,
        };
        let rows: Vec<Range<usize>> = self.rows.iter().filter_map(cells).collect();
        let Some(at) = rows.iter().position(|range| range.contains(&chosen)) else {
            return 0;
        };
        let column = chosen - rows[at].start;
        let other = match step {
            Step::Left => return chosen.saturating_sub(1),
            Step::Right => return (chosen + 1).min(last),
            Step::Up => at.checked_sub(1),
            Step::Down => Some(at + 1).filter(|&at| at < rows.len()),
        };
        other.map_or(chosen, |at| {
            let row = &rows[at];
            (row.start + column).min(row.end - 1)
        })
    }

    /// How many rows are on a page.
    pub fn rows_in(height: i32) -> usize {
        (height / CELL - 1).max(1) as usize
    }

    pub fn draw(
        &self,
        buffer: &mut Buffer,
        font: &Font,
        (scroll, chosen, is_focused): (i32, usize, bool),
        (small, normal): (usize, usize),
    ) {
        let right = MARGIN + self.columns as i32 * CELL;
        let all = font.characters();
        let (up, down) = font.line();
        let size = (CELL as f32 * 0.8 / (up + down)).min(CELL as f32 * 0.56);
        let base = (CELL as f32 + (up - down) * size) / 2.0;
        for row in self.seen(scroll, buffer.height) {
            let top = row.top - scroll;
            match &row.kind {
                Kind::Heading(block, count) => {
                    let place = area(MARGIN, top + 12, right, top + 34);
                    let text = format!("{}  ·  {count}", blocks::name(*block));
                    buffer.text(&text, place, normal, color::GRAY, ONE_LINE);
                }
                Kind::Cells(range) => {
                    for (column, at) in range.clone().enumerate() {
                        let left = MARGIN + column as i32 * CELL;
                        let cell = area(left, top, left + CELL - 4, top + CELL - 4);
                        if at == chosen {
                            let border = match is_focused {
                                true => color::ACCENT,
                                false => color::CHOSEN,
                            };
                            buffer.frame_round(cell, 6.0, border, color::CHOSEN);
                        } else {
                            buffer.fill_round(cell, 6.0, color::PANEL);
                        }
                        let run = font.alone(all[at].glyph);
                        let wide = (CELL - 4) as f32;
                        let x = left as f32 + (wide - run.width(size)) / 2.0;
                        let at = (x, top as f32 + base - 2.0);
                        buffer.sample(font, &run, at, size, f32::MAX, color::TEXT);
                    }
                }
            }
        }
        if let Some(chosen) = all.get(chosen) {
            draw_panel(buffer, font, *chosen, small, normal);
        }
    }

    /// Where the button to copy goes.
    pub fn button(width: i32) -> Rect {
        let left = width - PANEL + 16;
        area(left, 268, width - 20, 298)
    }
}

fn draw_panel(buffer: &mut Buffer, font: &Font, one: Character, small: usize, normal: usize) {
    const SIDE: i32 = 194;
    let left = buffer.width - PANEL;
    buffer.fill(area(left, 0, buffer.width, buffer.height), color::WHITE);
    let square = area(left + 16, 16, left + 16 + SIDE, 16 + SIDE);
    buffer.frame_round(square, 8.0, color::LINE, color::WHITE);
    let (up, down) = font.line();
    let run = font.alone(one.glyph);
    // Very wide ones also fit.
    let wide = run.width(1.0).max(0.1);
    let size = (SIDE as f32 * 0.8 / (up + down)).min(SIDE as f32 * 0.85 / wide);
    let base = square.top as f32 + (SIDE as f32 + (up - down) * size) / 2.0;
    let x = square.left as f32 + (SIDE as f32 - run.width(size)) / 2.0;
    buffer.sample(font, &run, (x, base), size, f32::MAX, color::TEXT);

    let title = area(left + 16, 220, buffer.width - 16, 244);
    let code = format!("U+{:04X}", one.code);
    buffer.text(&code, title, normal, color::TEXT, ONE_LINE);
    let place = area(left + 16, 242, buffer.width - 16, 262);
    let block = blocks::name(blocks::of(one.code));
    buffer.text(block, place, small, color::GRAY, ONE_LINE);

    let button = Grid::button(buffer.width);
    buffer.frame_round(button, 5.0, color::LINE, color::PANEL);
    let text = area(button.left, button.top, button.right, button.bottom);
    // Centred.
    const CENTER: u32 = 1;
    let copy = either!("Copiar  (Ctrl+C)", "Copy  (Ctrl+C)");
    buffer.text(copy, text, small, color::TEXT, ONE_LINE | CENTER);

    let mut utf8 = String::new();
    if let Some(letter) = char::from_u32(one.code) {
        for byte in letter.encode_utf8(&mut [0; 4]).bytes() {
            utf8 += &format!("{byte:02X} ");
        }
    }
    let facts = either!(
        format!(
            "Decimal: {}\r\nUTF-8: {utf8}\r\nHTML: &#x{:X};\r\nGlifo: {}\r\nAncho: {} de {}",
            one.code,
            one.code,
            one.glyph,
            run.width(font.face().units_per_em().into()),
            font.face().units_per_em(),
        ),
        format!(
            "Decimal: {}\r\nUTF-8: {utf8}\r\nHTML: &#x{:X};\r\nGlyph: {}\r\nWidth: {} of {}",
            one.code,
            one.code,
            one.glyph,
            run.width(font.face().units_per_em().into()),
            font.face().units_per_em(),
        )
    );
    let place = area(left + 16, 312, buffer.width - 12, 440);
    buffer.text(&facts, place, small, color::GRAY, SEVERAL_LINES);
}
