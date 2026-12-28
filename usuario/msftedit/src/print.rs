//! `EM_FORMATRANGE`: the text in pages, for the printer or for display.

use crate::layout::*;
use crate::native::*;
use crate::rich::Rich;
use crate::system::GetDeviceCaps;
use crate::view::{self, Look};

/// `FORMATRANGE`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Asked {
    context: u64,
    /// The device it is measured for.
    target: u64,
    area: Rect,
    page: Rect,
    range: [i32; 2],
}

/// The text laid out for a page, which is valid from one to the next.
pub struct Printing {
    fonts: Fonts,
    layout: Layout,
    room: i32,
    /// The last thing measured, for `EM_DISPLAYBAND`.
    band: (u64, core::ops::Range<usize>),
}

const TWIPS: i64 = 1440;

impl Rich {
    /// Measures what fits on a page, and draws it if requested. Returns where to continue.
    pub fn format_range(&mut self, asked: &mut Asked, draws: bool) -> usize {
        const VERTICAL_DPI: i32 = 90;
        let target = if asked.target == 0 {
            asked.context
        } else {
            asked.target
        };
        // SAFETY: it only reads a number from a context of the program's.
        let dpi = unsafe { GetDeviceCaps(target, VERTICAL_DPI) }.max(1);
        let pixels = |twips: i32| (twips as i64 * dpi as i64 / TWIPS) as i32;
        let room = pixels(asked.area.width()).max(1);
        let kept = self.printing.take();
        let kept = kept.filter(|old| (old.fonts.dpi, old.room) == (dpi, room));
        let mut printing = kept.unwrap_or_else(|| Printing {
            fonts: Fonts::new(target, dpi),
            layout: Layout::new(),
            room,
            band: (0, 0..0),
        });
        let mut measure = Measure {
            document: &self.document,
            faces: &self.faces,
            fonts: &mut printing.fonts,
            password: self.password,
        };
        if printing.layout.lines.is_empty() {
            let room = Room {
                width: room,
                wraps: true,
            };
            printing.layout.arrange(&mut measure, room);
        }
        let lines = &printing.layout.lines;
        let end = self.document.text().len();
        let last = match asked.range[1] {
            0.. => (asked.range[1] as usize).min(end),
            _ => end,
        };
        let first = (asked.range[0].max(0) as usize).min(end);
        if first >= last {
            self.printing = Some(printing);
            return self.document.length();
        }
        let from = printing.layout.line_of(first, false);
        let top = lines[from].top;
        let height = pixels(asked.area.height());
        let fits = |line: &&Line| line.start < last && line.top + line.height - top <= height;
        // At least one, or it would never end.
        let count = lines[from..].iter().take_while(fits).count().max(1);
        let band = from..from + count;
        let bottom = &lines[band.end - 1];
        let used = bottom.top + bottom.height - top;
        if draws {
            draw(
                asked,
                dpi,
                &lines[band.clone()],
                &mut measure,
                self.effect_colors,
            );
        }
        let next = bottom.end.min(last);
        asked.area.bottom = asked.area.top + (used as i64 * TWIPS / dpi as i64) as i32;
        printing.band = (asked.context, band);
        self.printing = Some(printing);
        next
    }

    /// Draws the last thing that was measured.
    pub fn display_band(&mut self, area: &Rect) -> bool {
        let Some(mut printing) = self.printing.take() else {
            return false;
        };
        let (context, band) = printing.band.clone();
        let mut measure = Measure {
            document: &self.document,
            faces: &self.faces,
            fonts: &mut printing.fonts,
            password: self.password,
        };
        let dpi = measure.fonts.dpi;
        let asked = Asked {
            context,
            target: context,
            area: *area,
            page: *area,
            range: [0, -1],
        };
        draw(
            &asked,
            dpi,
            &printing.layout.lines[band],
            &mut measure,
            self.effect_colors,
        );
        self.printing = Some(printing);
        true
    }
}

fn draw(asked: &Asked, dpi: i32, lines: &[Line], measure: &mut Measure, colors: [u32; 16]) {
    const TRANSPARENT: i32 = 1;
    let Some(first) = lines.first() else { return };
    let pixels = |twips: i32| (twips as i64 * dpi as i64 / TWIPS) as i32;
    let origin = Point {
        x: pixels(asked.area.left),
        y: pixels(asked.area.top) - first.top,
    };
    let look = Look {
        text: 0,
        selection: None,
        colors,
    };
    // SAFETY: what is changed in the context is restored.
    unsafe {
        let saved = SaveDC(asked.context);
        SetBkMode(asked.context, TRANSPARENT);
        view::draw_lines(asked.context, measure, lines, origin, &look);
        RestoreDC(asked.context, saved);
    }
}
