//! How it looks.

use crate::Letters;
use crate::icons::{self, Icon};
use crate::keys::{Keys, Latch};
use crate::layout::{Area, Board, Face, Key, Modifier, What, is_caps};
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, Path, PathBuilder,
    Pixmap, Point, Shader, SpreadMode, Stroke, Transform,
};
use ttf_parser::{Face as Font, OutlineBuilder};

/// What there is to show.
pub struct View<'a> {
    pub board: &'a Board,
    pub keys: &'a Keys,
    pub letters: &'a dyn Letters,
    /// The one that is being pressed.
    pub pressed: Option<usize>,
    /// The one under the mouse.
    pub hot: Option<usize>,
    pub has_caps: bool,
    pub has_functions: bool,
    pub is_dark: bool,
    pub is_english: bool,
    /// As `RRGGBB`.
    pub accent: u32,
}

struct Palette {
    panel: [u32; 2],
    edge: u32,
    key: u32,
    other: u32,
    hot: u32,
    /// Under the key, as if it had some height.
    base: u32,
    text: u32,
    soft: u32,
}

const DARK: Palette = Palette {
    panel: [0x26_282D, 0x1C_1E22],
    edge: 0x3C_3F46,
    key: 0x3B_3E45,
    other: 0x2D_3036,
    hot: 0x4A_4E57,
    base: 0x13_1417,
    text: 0xF5_F6F8,
    soft: 0x9B_A1AD,
};

const LIGHT: Palette = Palette {
    panel: [0xF0_F2F6, 0xE2_E5EB],
    edge: 0xFF_FFFF,
    key: 0xFF_FFFF,
    other: 0xD3_D8E1,
    hot: 0xF3_F7FD,
    base: 0xB4_BAC6,
    text: 0x1A_1C21,
    soft: 0x6A_7180,
};

fn color(color: u32, alpha: f32) -> Color {
    let [_, red, green, blue] = color.to_be_bytes();
    let mut color = Color::from_rgba8(red, green, blue, 255);
    color.set_alpha(alpha.clamp(0.0, 1.0));
    color
}

/// From one to the other, in hundredths.
fn mix(one: u32, other: u32, part: u32) -> u32 {
    let (one, other) = (one.to_be_bytes(), other.to_be_bytes());
    let each = |at: usize| (u32::from(one[at]) * (100 - part) + u32::from(other[at]) * part) / 100;
    u32::from_be_bytes([0, each(1) as u8, each(2) as u8, each(3) as u8])
}

/// What is read well on it.
fn over(back: u32) -> u32 {
    let [_, red, green, blue] = back.to_be_bytes().map(u32::from);
    match red * 299 + green * 587 + blue * 114 > 150_000 {
        true => 0x10_1215,
        false => 0xFF_FFFF,
    }
}

fn round(area: Area, radius: f32) -> Option<Path> {
    /// How far the controls of a curve go so that it looks like a circle.
    const ROUND: f32 = 0.448;
    let radius = radius.min(area.width / 2.0).min(area.height / 2.0);
    let (left, top) = (area.x, area.y);
    let (right, bottom) = (left + area.width, top + area.height);
    let (r, c) = (radius, radius * ROUND);
    let mut path = PathBuilder::new();
    path.move_to(left + r, top);
    path.line_to(right - r, top);
    path.cubic_to(right - c, top, right, top + c, right, top + r);
    path.line_to(right, bottom - r);
    path.cubic_to(right, bottom - c, right - c, bottom, right - r, bottom);
    path.line_to(left + r, bottom);
    path.cubic_to(left + c, bottom, left, bottom - c, left, bottom - r);
    path.line_to(left, top + r);
    path.cubic_to(left, top + c, left + c, top, left + r, top);
    path.close();
    path.finish()
}

struct Outline<'a> {
    path: &'a mut PathBuilder,
    x: f32,
    y: f32,
    scale: f32,
}

impl Outline<'_> {
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        (self.x + x * self.scale, self.y - y * self.scale)
    }
}

impl OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        self.path.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        self.path.line_to(x, y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let ((x1, y1), (x, y)) = (self.at(x1, y1), self.at(x, y));
        self.path.quad_to(x1, y1, x, y);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (x1, y1) = self.at(x1, y1);
        let ((x2, y2), (x, y)) = (self.at(x2, y2), self.at(x, y));
        self.path.cubic_to(x1, y1, x2, y2, x, y);
    }

    fn close(&mut self) {
        self.path.close();
    }
}

/// The fonts, by preference: each letter is that of the first one that has it.
pub struct Fonts<'a>(pub Vec<Font<'a>>);

impl Fonts<'_> {
    /// A text with its middle there, and no wider than `most`.
    fn path(&self, text: &str, (x, y): (f32, f32), size: f32, most: f32) -> Option<Path> {
        let find = |letter: char| {
            let mut all = self.0.iter();
            all.find_map(|font| font.glyph_index(letter).map(|glyph| (font, glyph)))
        };
        let glyphs: Vec<_> = text.chars().filter_map(find).collect();
        let wide = |size: f32| -> f32 {
            let each = glyphs.iter().map(|(font, glyph)| {
                let wide = font.glyph_hor_advance(*glyph).unwrap_or(0);
                f32::from(wide) * size / f32::from(font.units_per_em())
            });
            each.sum()
        };
        let size = size * (most / wide(size).max(1.0)).min(1.0);
        let mut left = x - wide(size) / 2.0;
        // The height of the capitals, so that all of them stand on the same line.
        let (first, _) = glyphs.first()?;
        let high = first.capital_height().unwrap_or(first.ascender());
        let base = y + f32::from(high) * size / f32::from(first.units_per_em()) / 2.0;
        let mut path = PathBuilder::new();
        for (font, glyph) in &glyphs {
            let scale = size / f32::from(font.units_per_em());
            let mut outline = Outline {
                path: &mut path,
                x: left,
                y: base,
                scale,
            };
            font.outline_glyph(*glyph, &mut outline);
            left += f32::from(font.glyph_hor_advance(*glyph).unwrap_or(0)) * scale;
        }
        path.finish()
    }
}

struct Canvas<'a> {
    picture: Pixmap,
    fonts: &'a Fonts<'a>,
}

impl Canvas<'_> {
    fn fill_with(&mut self, path: Option<Path>, shader: Shader) {
        if let Some(path) = path {
            let paint = Paint {
                shader,
                anti_alias: true,
                ..Paint::default()
            };
            let whole = Transform::identity();
            self.picture
                .fill_path(&path, &paint, FillRule::Winding, whole, None);
        }
    }

    fn fill(&mut self, path: Option<Path>, paint: Color) {
        self.fill_with(path, Shader::SolidColor(paint));
    }

    fn line(&mut self, path: Option<Path>, paint: Color, width: f32) {
        if let Some(path) = path {
            let paint = Paint {
                shader: Shader::SolidColor(paint),
                anti_alias: true,
                ..Paint::default()
            };
            let stroke = Stroke {
                width,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            let whole = Transform::identity();
            self.picture
                .stroke_path(&path, &paint, &stroke, whole, None);
        }
    }

    fn text(&mut self, text: &str, at: (f32, f32), size: f32, most: f32, paint: u32, alpha: f32) {
        let path = self.fonts.path(text, at, size, most);
        self.fill(path, color(paint, alpha));
    }
}

fn middle(area: &Area) -> (f32, f32) {
    (area.x + area.width / 2.0, area.y + area.height / 2.0)
}

/// Whether what the key does is on, and whether it stays so.
fn is_on(view: &View, what: What) -> (bool, bool) {
    match what {
        What::Modifier(which) => match view.keys.latch(which) {
            Latch::Free => (false, false),
            Latch::Once => (true, false),
            Latch::Locked => (true, true),
        },
        What::Functions => (view.has_functions, false),
        what => (is_caps(what) && view.has_caps, false),
    }
}

fn paint_letter(canvas: &mut Canvas, view: &View, scan: u8, area: &Area, text: u32, soft: u32) {
    let has = |which| view.keys.has(which);
    let (is_capital, is_third) = (has(Modifier::Shift), has(Modifier::Third));
    let give = |capital, third| view.letters.give(scan, capital, third, view.has_caps);
    let now = give(is_capital, is_third);
    let (x, y) = middle(area);
    let unit = view.board.unit;
    if now.is_empty() {
        // With AltGr, most of them give nothing.
        let usual = give(false, false);
        canvas.text(&usual, (x, y), 0.34 * unit, area.width * 0.8, soft, 0.45);
        return;
    }
    let (plain, capital, third) = (give(false, false), give(true, false), give(false, true));
    let is_alphabet = plain.to_uppercase() == capital.to_uppercase();
    // What it would give with Shift goes above, except for letters, which everyone knows.
    let other = if is_capital { &plain } else { &capital };
    let has_other = !is_alphabet && !is_third && !other.is_empty() && *other != now;
    let has_third = !third.is_empty() && !is_third;
    let (side, small) = (0.27 * area.width, 0.2 * unit);
    let down = if has_other { 0.13 * area.height } else { 0.0 };
    let left = if has_third { -0.06 * area.width } else { 0.0 };
    canvas.text(
        &now,
        (x + left, y + down),
        0.36 * unit,
        area.width * 0.8,
        text,
        1.0,
    );
    let above = y - 0.25 * area.height;
    if has_other {
        canvas.text(other, (x - side, above), small, side * 1.6, soft, 1.0);
    }
    if has_third {
        let below = y + 0.25 * area.height;
        canvas.text(&third, (x + side, below), small, side * 1.6, soft, 1.0);
    }
}

fn paint_key(canvas: &mut Canvas, view: &View, number: usize, key: &Key, palette: &Palette) {
    let unit = view.board.unit;
    let is_button = matches!(key.what, What::Functions | What::Size | What::Close);
    let is_pressed = view.pressed == Some(number);
    let is_hot = view.hot == Some(number);
    let (is_lit, is_locked) = is_on(view, key.what);
    let space = matches!(key.what, What::Fixed(_, Face::Nothing));
    let is_enter = matches!(key.what, What::Fixed(_, Face::Icon(Icon::Enter)));
    let usual = match key.what {
        What::Letter(_) => palette.key,
        _ if space => palette.key,
        _ => palette.other,
    };
    let back = match () {
        () if is_pressed => mix(view.accent, palette.text, 12),
        () if is_lit || is_enter => match is_hot {
            true => mix(view.accent, 0xFF_FFFF, 12),
            false => view.accent,
        },
        () if is_hot => palette.hot,
        () => usual,
    };
    let is_plain = back == usual || back == palette.hot;
    let (text, soft) = match is_plain {
        true => (palette.text, palette.soft),
        false => (over(back), mix(over(back), back, 30)),
    };
    let mut area = key.area;
    let radius = 0.13 * unit;
    if is_pressed && !is_button {
        // It goes down.
        area.y += 0.02 * unit;
    } else if !is_button {
        let base = Area {
            y: area.y + 0.03 * unit,
            ..area
        };
        canvas.fill(round(base, radius), color(palette.base, 0.75));
    }
    // Those on top are only seen when there is something to say.
    if !is_button || !is_plain || is_hot {
        canvas.fill(round(area, radius), color(back, 1.0));
    }
    let at = middle(&area);
    let name = |name: &str, canvas: &mut Canvas| {
        canvas.text(name, at, 0.24 * unit, area.width * 0.84, text, 1.0);
    };
    let icon = |icon: Icon, size: f32, canvas: &mut Canvas| {
        let path = icons::path(icon, at, size * unit);
        if icon == Icon::Windows || is_lit && icons::can_fill(icon) {
            canvas.fill(path.clone(), color(text, 1.0));
        }
        if icon != Icon::Windows {
            canvas.line(path, color(text, 1.0), 0.032 * unit);
        }
    };
    match key.what {
        What::Letter(scan) => paint_letter(canvas, view, scan, &area, text, soft),
        What::Fixed(_, Face::Icon(what)) => icon(what, 0.42, canvas),
        What::Fixed(_, Face::Text(spanish, english)) => {
            name(if view.is_english { english } else { spanish }, canvas);
        }
        What::Fixed(_, Face::Nothing) => {}
        What::Modifier(Modifier::Shift) => icon(Icon::Shift, 0.42, canvas),
        What::Modifier(Modifier::Windows) => icon(Icon::Windows, 0.34, canvas),
        What::Modifier(Modifier::Control) => name("Ctrl", canvas),
        What::Modifier(Modifier::Alt) => name("Alt", canvas),
        What::Modifier(Modifier::Third) => name("AltGr", canvas),
        What::Functions => name("Fn", canvas),
        What::Language => name(&view.letters.language(), canvas),
        What::Size => icon(Icon::Size, 0.32, canvas),
        What::Close => icon(Icon::Close, 0.32, canvas),
    }
    if is_locked {
        let mark = Area {
            x: area.x + area.width * 0.35,
            y: area.y + area.height - 0.1 * unit,
            width: area.width * 0.3,
            height: 0.045 * unit,
        };
        canvas.fill(round(mark, unit), color(text, 0.9));
    }
}

/// The whole of it, with its shadow around and nothing else.
pub fn paint(view: &View, fonts: &Fonts) -> Option<Pixmap> {
    let board = view.board;
    let (unit, panel) = (board.unit, board.panel);
    let palette = if view.is_dark { &DARK } else { &LIGHT };
    let mut canvas = Canvas {
        picture: Pixmap::new(board.width, board.height)?,
        fonts,
    };
    let radius = 0.26 * unit;
    // Many, each one a little smaller, look like a soft one.
    const LAYERS: usize = 10;
    for layer in 0..LAYERS {
        let out = 0.28 * unit * (1.0 - layer as f32 / LAYERS as f32);
        let shadow = Area {
            x: panel.x - out,
            y: panel.y - out * 0.7,
            width: panel.width + 2.0 * out,
            height: panel.height + 1.7 * out,
        };
        let strength = 0.012 + 0.004 * layer as f32;
        canvas.fill(round(shadow, radius + out), color(0, strength));
    }
    let gradient = LinearGradient::new(
        Point::from_xy(0.0, panel.y),
        Point::from_xy(0.0, panel.y + panel.height),
        vec![
            GradientStop::new(0.0, color(palette.panel[0], 0.98)),
            GradientStop::new(1.0, color(palette.panel[1], 0.98)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    );
    canvas.fill_with(round(panel, radius), gradient?);
    let border = Area {
        x: panel.x + 0.5,
        y: panel.y + 0.5,
        width: panel.width - 1.0,
        height: panel.height - 1.0,
    };
    canvas.line(round(border, radius), color(palette.edge, 0.8), 1.0);
    let (x, y) = middle(&board.handle);
    let grip = Area {
        x: panel.x + panel.width / 2.0 - 0.45 * unit,
        y: y - 0.03 * unit,
        width: 0.9 * unit,
        height: 0.07 * unit,
    };
    debug_assert!(x > 0.0);
    canvas.fill(round(grip, unit), color(palette.soft, 0.6));
    for (number, key) in board.keys.iter().enumerate() {
        paint_key(&mut canvas, view, number, key, palette);
    }
    Some(canvas.picture)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    /// Part of the Spanish layout.
    struct Spanish;

    const ROWS: [(u8, &str, &str, &str); 4] = [
        (0x02, "1234567890'¡", "!\"·$%&/()=?¿", "|@#~€¬      "),
        (0x10, "qwertyuiop`+", "QWERTYUIOP^*", "  €       []"),
        (0x1E, "asdfghjklñ´º", "ASDFGHJKLÑ¨ª", "          {\\"),
        (0x2C, "zxcvbnm,.-", "ZXCVBNM;:_", "          "),
    ];

    impl Letters for Spanish {
        fn give(&self, scan: u8, is_capital: bool, is_third: bool, has_caps: bool) -> String {
            let find = |row: &(u8, &str, &str, &str)| {
                let at = usize::from(scan.checked_sub(row.0)?);
                let plain = row.1.chars().nth(at)?;
                let is_capital = is_capital != (has_caps && plain.is_alphabetic());
                let text = match (is_third, is_capital) {
                    (true, _) => row.3,
                    (_, true) => row.2,
                    _ => row.1,
                };
                text.chars().nth(at).filter(|letter| *letter != ' ')
            };
            let other = match (scan, is_capital, is_third) {
                (0x2B, false, false) => Some('ç'),
                (0x2B, true, false) => Some('Ç'),
                (0x2B, _, true) => Some('}'),
                (0x56, false, false) => Some('<'),
                (0x56, true, false) => Some('>'),
                _ => None,
            };
            let found = other.or_else(|| ROWS.iter().find_map(find));
            found.map(String::from).unwrap_or_default()
        }

        fn language(&self) -> String {
            "ES".into()
        }
    }

    /// With `OSK_PICTURES`, the folder where they are kept to look at them.
    #[test]
    fn every_look() {
        let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../third_party");
        let Ok(data) = fs::read(folder.join("selawik/selawk.ttf")) else {
            // The components have not been downloaded.
            return;
        };
        let fonts = Fonts(vec![Font::parse(&data, 0).unwrap()]);
        let pictures = std::env::var_os("OSK_PICTURES").map(PathBuf::from);
        let all = [
            ("dark", 1100.0, true, false, None),
            ("light", 1100.0, false, false, Some(Modifier::Shift)),
            ("third", 760.0, true, false, Some(Modifier::Third)),
            ("functions", 760.0, false, true, Some(Modifier::Control)),
        ];
        for (name, width, is_dark, has_functions, with) in all {
            let board = Board::new(width, 2000.0, has_functions);
            let mut keys = Keys::default();
            if let Some(with) = with {
                keys.press(What::Modifier(with), 0);
                keys.press(What::Modifier(with), 100);
            }
            let find = |what| board.keys.iter().position(|key| key.what == what);
            let view = View {
                board: &board,
                keys: &keys,
                letters: &Spanish,
                pressed: find(What::Letter(0x22)),
                hot: find(What::Size),
                has_caps: false,
                has_functions,
                is_dark,
                is_english: !is_dark,
                accent: 0x00_78D4,
            };
            let picture = paint(&view, &fonts).unwrap();
            let at = |x: f32, y: f32| picture.pixel(x as u32, y as u32).unwrap();
            assert_eq!(at(0.0, 0.0).alpha(), 0, "the corner is not of the window");
            let key = board.keys[view.pressed.unwrap()].area;
            let blue = at(key.x + key.width / 2.0, key.y + 6.0).demultiply();
            assert!(blue.blue() > blue.red(), "what is pressed is seen");
            if let Some(folder) = &pictures {
                // As PAM, which needs no library.
                let (width, height) = (picture.width(), picture.height());
                let head = format!(
                    "P7\nWIDTH {width}\nHEIGHT {height}\nDEPTH 4\nMAXVAL 255\n\
                     TUPLTYPE RGB_ALPHA\nENDHDR\n"
                );
                let data = [head.as_bytes(), picture.data()].concat();
                fs::write(folder.join(format!("osk-{name}.pam")), data).unwrap();
            }
        }
    }
}
