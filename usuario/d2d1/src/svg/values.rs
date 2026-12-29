//! The values written in the attributes: numbers, lengths, colors, transformations and paths.

use crate::shape::{Figure, Segment, Shape, quadratic};
use crate::types::{Arc, Color, Matrix, Point, SAME, Size, multiplied};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt::Write;

/// Reads a text piece by piece.
pub struct Reader<'a>(pub &'a str);

impl<'a> Reader<'a> {
    pub fn skip(&mut self) {
        self.0 = self.0.trim_start();
    }

    /// Spaces, and one comma at most.
    pub fn separator(&mut self) {
        self.skip();
        if let Some(rest) = self.0.strip_prefix(',') {
            self.0 = rest.trim_start();
        }
    }

    /// What comes before the first character that is not wanted.
    pub fn take(&mut self, is_wanted: impl Fn(char) -> bool) -> &'a str {
        let end = self.0.find(|c| !is_wanted(c)).unwrap_or(self.0.len());
        let (taken, rest) = self.0.split_at(end);
        self.0 = rest;
        taken
    }

    pub fn number(&mut self) -> Option<f32> {
        self.skip();
        let bytes = self.0.as_bytes();
        let digits = |mut at: usize| {
            while bytes.get(at).is_some_and(u8::is_ascii_digit) {
                at += 1;
            }
            at
        };
        let start = matches!(bytes.first(), Some(b'+' | b'-')) as usize;
        let mut end = digits(start);
        if bytes.get(end) == Some(&b'.') {
            end = digits(end + 1);
        }
        if matches!(bytes.get(end), Some(b'e' | b'E')) {
            // «1em» is not an exponent.
            let from = end + 1 + matches!(bytes.get(end + 1), Some(b'+' | b'-')) as usize;
            let last = digits(from);
            if last > from {
                end = last;
            }
        }
        let value = self.0[..end].parse::<f32>().ok()?;
        self.0 = &self.0[end..];
        value.is_finite().then_some(value)
    }

    /// The next one of a list.
    fn next(&mut self) -> Option<f32> {
        let value = self.number()?;
        self.separator();
        Some(value)
    }

    /// In an arc, the two flags may come together with what follows.
    fn flag(&mut self) -> Option<f32> {
        self.skip();
        let value = match self.0.as_bytes().first()? {
            b'0' => 0.0,
            b'1' => 1.0,
            _ => return None,
        };
        self.0 = &self.0[1..];
        self.separator();
        Some(value)
    }
}

/// `None` if there is something else.
pub fn numbers(text: &str) -> Option<Vec<f32>> {
    let mut reader = Reader(text.trim());
    let mut all = Vec::new();
    while !reader.0.is_empty() {
        all.push(reader.next()?);
    }
    Some(all)
}

/// Several numbers, as they are written.
pub fn written(values: &[f32]) -> String {
    let mut text = String::new();
    for value in values {
        let space = if text.is_empty() { "" } else { " " };
        let _ = write!(text, "{space}{value}");
    }
    text
}

/// A number with six digits at most, like the `%g` of the old C runtime.
pub fn short(value: f32) -> String {
    let text = format!("{value:.5e}");
    let (digits, power) = text.split_once('e').unwrap_or((&text, "0"));
    let power: i32 = power.parse().unwrap_or(0);
    if (-4..6).contains(&power) {
        // Rounding may have given one digit more, but it is a zero.
        let text = format!("{value:.*}", (5 - power) as usize);
        return match text.contains('.') {
            true => text.trim_end_matches('0').trim_end_matches('.').into(),
            false => text,
        };
    }
    let digits = digits.trim_end_matches('0').trim_end_matches('.');
    let sign = if power < 0 { '-' } else { '+' };
    format!("{digits}e{sign}{:03}", power.abs())
}

/// `D2D1_SVG_LENGTH`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Length {
    pub value: f32,
    /// 0 if they are units, and 1 if it is a percentage.
    pub units: u32,
}

impl Length {
    pub const fn new(value: f32) -> Self {
        Self { value, units: 0 }
    }

    pub const fn percent(value: f32) -> Self {
        Self { value, units: 1 }
    }

    /// How much it is, when all of it is `whole`.
    pub fn of(self, whole: f32) -> f32 {
        match self.units {
            0 => self.value,
            _ => self.value / 100.0 * whole,
        }
    }

    pub fn read(reader: &mut Reader) -> Option<Self> {
        let value = reader.number()?;
        let unit = reader.take(|c| c == '%' || c.is_ascii_alphabetic());
        let each = match unit.to_ascii_lowercase().as_str() {
            "%" => return Some(Self::percent(value)),
            "" | "px" => 1.0,
            "pt" => 4.0 / 3.0,
            "pc" => 16.0,
            "in" => 96.0,
            "cm" => 96.0 / 2.54,
            "mm" => 96.0 / 25.4,
            _ => return None,
        };
        Some(Self::new(value * each))
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut reader = Reader(text.trim());
        let length = Self::read(&mut reader)?;
        reader.0.is_empty().then_some(length)
    }

    pub fn text(self) -> String {
        match self.units {
            0 => self.value.to_string(),
            _ => format!("{}%", self.value),
        }
    }
}

/// The dashes of a line, or `None` if they are badly written.
pub fn dashes(text: &str) -> Option<Vec<Length>> {
    let mut reader = Reader(text.trim());
    let mut all = Vec::new();
    if reader.0.eq_ignore_ascii_case("none") {
        return Some(all);
    }
    while !reader.0.is_empty() {
        all.push(Length::read(&mut reader).filter(|own| own.value >= 0.0)?);
        reader.separator();
    }
    Some(all)
}

/// `None` if one is missing a half.
pub fn points(text: &str) -> Option<Vec<Point>> {
    let all = numbers(text)?;
    let (pairs, rest) = all.as_chunks();
    let points = pairs.iter().map(|&[x, y]| Point { x, y }).collect();
    rest.is_empty().then_some(points)
}

/// `D2D1_SVG_PAINT_TYPE`.
pub mod paint {
    pub const NONE: u32 = 0;
    pub const COLOR: u32 = 1;
    pub const CURRENT: u32 = 2;
    /// Another element, and what to use if it does not exist.
    pub const URI: u32 = 3;
    pub const URI_NONE: u32 = 4;
    pub const URI_COLOR: u32 = 5;
    pub const URI_CURRENT: u32 = 6;
}

/// What something is painted with.
#[derive(Clone)]
pub struct Paint {
    pub kind: u32,
    pub color: Color,
    pub id: String,
}

impl Paint {
    pub const NONE: Self = Self {
        kind: paint::NONE,
        color: BLACK,
        id: String::new(),
    };

    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let plain = |kind: u32, color: Color| Self {
            kind,
            color,
            id: String::new(),
        };
        if text.eq_ignore_ascii_case("none") {
            return Some(Self::NONE);
        }
        if text.eq_ignore_ascii_case("currentColor") {
            return Some(plain(paint::CURRENT, BLACK));
        }
        let Some((id, rest)) = reference(text) else {
            return color(text).map(|color| plain(paint::COLOR, color));
        };
        let rest = rest.trim();
        let mut made = match rest {
            "" => Self::NONE,
            _ => Self::parse(rest).filter(|other| other.kind < paint::URI)?,
        };
        made.kind = match rest {
            "" => paint::URI,
            _ => made.kind + paint::URI_NONE,
        };
        made.id = id.into();
        Some(made)
    }

    pub fn text(&self) -> String {
        let rest = match self.kind {
            paint::NONE | paint::URI_NONE => "none".into(),
            paint::COLOR | paint::URI_COLOR => color_text(&self.color),
            paint::CURRENT | paint::URI_CURRENT => "currentColor".into(),
            _ => String::new(),
        };
        match self.kind {
            0..paint::URI => rest,
            paint::URI => format!("url(#{})", self.id),
            _ => format!("url(#{}) {rest}", self.id),
        }
    }
}

/// The identifier of `url(#id)`, and what comes after.
pub fn reference(text: &str) -> Option<(&str, &str)> {
    let (inside, rest) = text.trim_start().strip_prefix("url(")?.split_once(')')?;
    Some((inside.trim().strip_prefix('#')?, rest))
}

pub const BLACK: Color = [0.0, 0.0, 0.0, 1.0];

pub fn color(text: &str) -> Option<Color> {
    let text = text.trim();
    if let Some(digits) = text.strip_prefix('#') {
        let value = u32::from_str_radix(digits, 16).ok()?;
        let [_, red, green, blue] = match digits.len() {
            3 => [8, 8, 4, 0].map(|place| (value >> place & 15) * 17),
            6 => value.to_be_bytes().map(u32::from),
            _ => return None,
        };
        return Some(from_bytes([red, green, blue]));
    }
    let lower = text.to_ascii_lowercase();
    if let Some(inside) = lower.strip_prefix("rgb(") {
        let mut parts = inside.strip_suffix(')')?.split(',').map(str::trim);
        let mut all = BLACK;
        // Either all of them are percentages, or none is.
        let is_percent = inside.contains('%');
        for part in &mut all[..3] {
            let own = parts.next()?;
            let own = match is_percent {
                true => own.strip_suffix('%')?.trim_end().parse::<f32>().ok()? / 100.0,
                false => own.parse::<i32>().ok()? as f32 / 255.0,
            };
            *part = own.clamp(0.0, 1.0);
        }
        return parts.next().is_none().then_some(all);
    }
    let mut names = NAMES.split_ascii_whitespace();
    while let (Some(name), Some(value)) = (names.next(), names.next()) {
        if name == lower {
            let value = u32::from_str_radix(value, 16).ok()?;
            let [_, red, green, blue] = value.to_be_bytes().map(u32::from);
            return Some(from_bytes([red, green, blue]));
        }
    }
    None
}

fn from_bytes(parts: [u32; 3]) -> Color {
    let [red, green, blue] = parts.map(|part| part as f32 / 255.0);
    [red, green, blue, 1.0]
}

/// Attributes only have opaque colors: opacity goes in another one.
pub fn color_text(color: &Color) -> String {
    let [red, green, blue] = [0, 1, 2].map(|at| (color[at].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
    format!("#{red:02X}{green:02X}{blue:02X}")
}

/// The CSS names.
const NAMES: &str = "aliceblue f0f8ff antiquewhite faebd7 aqua 00ffff aquamarine 7fffd4 \
azure f0ffff beige f5f5dc bisque ffe4c4 black 000000 blanchedalmond ffebcd blue 0000ff \
blueviolet 8a2be2 brown a52a2a burlywood deb887 cadetblue 5f9ea0 chartreuse 7fff00 \
chocolate d2691e coral ff7f50 cornflowerblue 6495ed cornsilk fff8dc crimson dc143c \
cyan 00ffff darkblue 00008b darkcyan 008b8b darkgoldenrod b8860b darkgray a9a9a9 \
darkgreen 006400 darkgrey a9a9a9 darkkhaki bdb76b darkmagenta 8b008b darkolivegreen 556b2f \
darkorange ff8c00 darkorchid 9932cc darkred 8b0000 darksalmon e9967a darkseagreen 8fbc8f \
darkslateblue 483d8b darkslategray 2f4f4f darkslategrey 2f4f4f darkturquoise 00ced1 \
darkviolet 9400d3 deeppink ff1493 deepskyblue 00bfff dimgray 696969 dimgrey 696969 \
dodgerblue 1e90ff firebrick b22222 floralwhite fffaf0 forestgreen 228b22 fuchsia ff00ff \
gainsboro dcdcdc ghostwhite f8f8ff gold ffd700 goldenrod daa520 gray 808080 grey 808080 \
green 008000 greenyellow adff2f honeydew f0fff0 hotpink ff69b4 indianred cd5c5c \
indigo 4b0082 ivory fffff0 khaki f0e68c lavender e6e6fa lavenderblush fff0f5 \
lawngreen 7cfc00 lemonchiffon fffacd lightblue add8e6 lightcoral f08080 lightcyan e0ffff \
lightgoldenrodyellow fafad2 lightgray d3d3d3 lightgreen 90ee90 lightgrey d3d3d3 \
lightpink ffb6c1 lightsalmon ffa07a lightseagreen 20b2aa lightskyblue 87cefa \
lightslategray 778899 lightslategrey 778899 lightsteelblue b0c4de lightyellow ffffe0 \
lime 00ff00 limegreen 32cd32 linen faf0e6 magenta ff00ff maroon 800000 \
mediumaquamarine 66cdaa mediumblue 0000cd mediumorchid ba55d3 mediumpurple 9370db \
mediumseagreen 3cb371 mediumslateblue 7b68ee mediumspringgreen 00fa9a mediumturquoise 48d1cc \
mediumvioletred c71585 midnightblue 191970 mintcream f5fffa mistyrose ffe4e1 \
moccasin ffe4b5 navajowhite ffdead navy 000080 oldlace fdf5e6 olive 808000 \
olivedrab 6b8e23 orange ffa500 orangered ff4500 orchid da70d6 palegoldenrod eee8aa \
palegreen 98fb98 paleturquoise afeeee palevioletred db7093 papayawhip ffefd5 \
peachpuff ffdab9 peru cd853f pink ffc0cb plum dda0dd powderblue b0e0e6 purple 800080 \
red ff0000 rosybrown bc8f8f royalblue 4169e1 saddlebrown 8b4513 salmon fa8072 \
sandybrown f4a460 seagreen 2e8b57 seashell fff5ee sienna a0522d silver c0c0c0 \
skyblue 87ceeb slateblue 6a5acd slategray 708090 slategrey 708090 snow fffafa \
springgreen 00ff7f steelblue 4682b4 tan d2b48c teal 008080 thistle d8bfd8 tomato ff6347 \
turquoise 40e0d0 violet ee82ee wheat f5deb3 white ffffff whitesmoke f5f5f5 yellow ffff00 \
yellowgreen 9acd32";

/// A list of transformations: the last one written is the first one done.
pub fn matrix(text: &str) -> Option<Matrix> {
    let mut whole = SAME;
    let mut reader = Reader(text);
    loop {
        reader.separator();
        let name = reader.take(|c| c.is_ascii_alphabetic());
        if name.is_empty() {
            return reader.0.is_empty().then_some(whole);
        }
        reader.skip();
        let (inside, rest) = reader.0.strip_prefix('(')?.split_once(')')?;
        reader.0 = rest;
        let given = numbers(inside)?;
        let turned = |angle: f32| {
            // The quarter turns, exact.
            let (sin, cos) = match libm::fmodf(libm::fmodf(angle, 360.0) + 360.0, 360.0) {
                0.0 => (0.0, 1.0),
                90.0 => (1.0, 0.0),
                180.0 => (0.0, -1.0),
                270.0 => (-1.0, 0.0),
                angle => libm::sincosf(angle.to_radians()),
            };
            [cos, sin, -sin, cos, 0.0, 0.0]
        };
        let own = match (name, given.as_slice()) {
            ("matrix", &[a, b, c, d, x, y]) => [a, b, c, d, x, y],
            ("translate", &[x]) => [1.0, 0.0, 0.0, 1.0, x, 0.0],
            ("translate", &[x, y]) => [1.0, 0.0, 0.0, 1.0, x, y],
            ("scale", &[both]) => [both, 0.0, 0.0, both, 0.0, 0.0],
            ("scale", &[x, y]) => [x, 0.0, 0.0, y, 0.0, 0.0],
            ("rotate", &[angle]) => turned(angle),
            ("rotate", &[angle, x, y]) => {
                let back = [1.0, 0.0, 0.0, 1.0, -x, -y];
                let [a, b, c, d, dx, dy] = multiplied(&back, &turned(angle));
                [a, b, c, d, dx + x, dy + y]
            }
            ("skewX", &[angle]) => [1.0, 0.0, libm::tanf(angle.to_radians()), 1.0, 0.0, 0.0],
            ("skewY", &[angle]) => [1.0, libm::tanf(angle.to_radians()), 0.0, 1.0, 0.0, 0.0],
            _ => return None,
        };
        whole = multiplied(&own, &whole);
    }
}

/// `D2D1_SVG_PRESERVE_ASPECT_RATIO`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Aspect {
    pub defers: u32,
    /// 0 if it is stretched; then left, center and right, first at the top, then in the middle and
    /// then at the bottom.
    pub align: u32,
    /// Whether it covers everything, even if a part is left out.
    pub covers: u32,
}

impl Aspect {
    pub const USUAL: Self = Self {
        defers: 0,
        align: 5,
        covers: 0,
    };

    const NAMES: [&str; 10] = [
        "none", "xMinYMin", "xMidYMin", "xMaxYMin", "xMinYMid", "xMidYMid", "xMaxYMid", "xMinYMax",
        "xMidYMax", "xMaxYMax",
    ];

    pub fn parse(text: &str) -> Option<Self> {
        let mut words = text.split_ascii_whitespace().peekable();
        let defers = words.next_if(|word| *word == "defer").is_some() as u32;
        let align = words.next()?;
        let align = Self::NAMES.iter().position(|name| *name == align)? as u32;
        let covers = match words.next() {
            None | Some("meet") => 0,
            Some("slice") => 1,
            Some(_) => return None,
        };
        Some(Self {
            defers,
            align,
            covers,
        })
    }

    pub fn text(&self) -> Option<String> {
        let defers = if self.defers != 0 { "defer " } else { "" };
        let align = Self::NAMES.get(self.align as usize)?;
        let covers = if self.covers != 0 { "slice" } else { "meet" };
        Some(format!("{defers}{align} {covers}"))
    }

    /// Puts a view inside an area that starts at zero.
    pub fn place(&self, [x, y, width, height]: [f32; 4], room: Size) -> Matrix {
        let (mut wide, mut high) = (room.width / width, room.height / height);
        let Some(align) = self.align.checked_sub(1) else {
            return [wide, 0.0, 0.0, high, -x * wide, -y * high];
        };
        let both = match self.covers {
            0 => wide.min(high),
            _ => wide.max(high),
        };
        (wide, high) = (both, both);
        let at = |which: u32, left: f32| left * which as f32 / 2.0;
        [
            wide,
            0.0,
            0.0,
            high,
            at(align % 3, room.width - width * wide) - x * wide,
            at(align / 3, room.height - height * high) - y * high,
        ]
    }
}

/// The letter of each `D2D1_SVG_PATH_COMMAND`, and how many numbers it carries.
const LETTERS: [u8; 19] = *b"ZMmLlCcQqAaHhVvSsTt";
const SIZES: [usize; 19] = [0, 2, 2, 2, 2, 6, 6, 4, 4, 7, 7, 1, 1, 1, 1, 4, 4, 2, 2];

#[derive(Clone, Default)]
pub struct PathData {
    pub commands: Vec<u32>,
    pub numbers: Vec<f32>,
}

impl PathData {
    /// If something is badly written, what comes before it counts.
    pub fn parse(text: &str) -> Self {
        let mut made = Self::default();
        let mut reader = Reader(text);
        let mut command = None;
        loop {
            reader.separator();
            let Some(&letter) = reader.0.as_bytes().first() else {
                return made;
            };
            if letter.is_ascii_alphabetic() {
                let wanted = if letter == b'z' { b'Z' } else { letter };
                command = LETTERS.iter().position(|own| *own == wanted);
                reader.0 = &reader.0[1..];
            } else {
                // Numbers without a letter repeat the last one, but after moving they are lines.
                command = match command {
                    Some(0) | None => return made,
                    Some(at @ (1 | 2)) => Some(at + 2),
                    other => other,
                };
            }
            let Some(at) = command else {
                return made;
            };
            if made.commands.is_empty() && !matches!(at, 1 | 2) {
                return made;
            }
            let before = made.numbers.len();
            for part in 0..SIZES[at] {
                let is_flag = matches!(at, 9 | 10) && matches!(part, 3 | 4);
                let read = if is_flag {
                    reader.flag()
                } else {
                    reader.next()
                };
                let Some(value) = read else {
                    made.numbers.truncate(before);
                    return made;
                };
                made.numbers.push(value);
            }
            made.commands.push(at as u32);
        }
    }

    pub fn text(&self, write: impl Fn(f32) -> String) -> String {
        let mut text = String::new();
        self.each(|command, numbers| {
            text.push(LETTERS[command] as char);
            // An arc starts with its two radii and ends with a point.
            let is_arc = matches!(command, 9 | 10);
            for (at, &value) in numbers.iter().enumerate() {
                let is_pair = if is_arc {
                    matches!(at, 1 | 6)
                } else {
                    at % 2 == 1
                };
                if at != 0 {
                    text.push(if is_pair { ',' } else { ' ' });
                }
                text += &write(value);
            }
        });
        text
    }

    fn each(&self, mut action: impl FnMut(usize, &[f32])) {
        let mut rest = self.numbers.as_slice();
        for &command in &self.commands {
            let command = command as usize;
            let Some((own, left)) = SIZES
                .get(command)
                .and_then(|&size| rest.split_at_checked(size))
            else {
                return;
            };
            rest = left;
            action(command, own);
        }
    }

    pub fn shape(&self, winding: bool) -> Shape {
        let mut shape = Shape {
            figures: Vec::new(),
            winding,
        };
        // Where the pen is, where the figure started and the last control point, with the kind of
        // curve it belongs to.
        let (mut at, mut start) = (Point::default(), Point::default());
        let mut last = (0, at);
        self.each(|command, given| {
            let is_relative = command != 0 && command % 2 == 0;
            let base = if is_relative { at } else { Point::default() };
            let point = |index: usize| Point {
                x: given[index] + base.x,
                y: given[index + 1] + base.y,
            };
            // Always as if it were absolute.
            let kind = if is_relative { command - 1 } else { command };
            if kind == 1 {
                (at, start) = (point(0), point(0));
                last = (0, at);
                let mut figure = Figure::new(at);
                figure.closed = false;
                shape.figures.push(figure);
                return;
            }
            let is_done = shape.figures.last().is_none_or(|figure| figure.closed);
            if kind == 0 {
                if let Some(figure) = shape.figures.last_mut() {
                    figure.closed = true;
                }
                at = start;
                last = (0, at);
                return;
            }
            if is_done {
                // After closing, it goes on from where it started.
                let mut figure = Figure::new(at);
                figure.closed = false;
                shape.figures.push(figure);
            }
            let Some(figure) = shape.figures.last_mut() else {
                return;
            };
            let mirrored = |wanted: usize| match last.0 == wanted {
                true => Point {
                    x: 2.0 * at.x - last.1.x,
                    y: 2.0 * at.y - last.1.y,
                },
                false => at,
            };
            let mut line = |to: Point| {
                figure.segments.push((Segment::Line(to), 0));
                (to, (0, to))
            };
            (at, last) = match kind {
                3 => line(point(0)),
                11 => line(Point {
                    x: given[0] + base.x,
                    y: at.y,
                }),
                13 => line(Point {
                    x: at.x,
                    y: given[0] + base.y,
                }),
                9 => {
                    let arc = Arc {
                        to: point(5),
                        size: Size {
                            width: given[0],
                            height: given[1],
                        },
                        rotation: given[2],
                        is_clockwise: given[4] as u32,
                        is_large: given[3] as u32,
                    };
                    figure.arc(&arc, 0);
                    (arc.to, (0, arc.to))
                }
                7 | 17 => {
                    let (middle, to) = match kind {
                        7 => (point(0), point(2)),
                        _ => (mirrored(7), point(0)),
                    };
                    let curve = Segment::Curve(quadratic(at, middle, to));
                    figure.segments.push((curve, 0));
                    (to, (7, middle))
                }
                _ => {
                    let ends = match kind {
                        5 => [point(0), point(2), point(4)],
                        _ => [mirrored(5), point(0), point(2)],
                    };
                    figure.segments.push((Segment::Curve(ends), 0));
                    (ends[2], (5, ends[1]))
                }
            };
        });
        shape
    }
}

/// What is written in the attribute for each number of an enumeration.
fn words(kind: u32) -> Option<&'static [&'static str]> {
    Some(match kind {
        2 => &["evenodd", "nonzero"],
        3 => &["inline", "none"],
        4 => &["visible", "hidden"],
        5 => &["butt", "square", "round"],
        // Direct2D's joins, where the first one is for its own.
        6 => &["", "bevel", "round", "miter"],
        7 => &["visible", "hidden"],
        9 => &["userSpaceOnUse", "objectBoundingBox"],
        10 => &["pad", "repeat", "reflect"],
        _ => return None,
    })
}

pub fn word(kind: u32, text: &str) -> Option<u32> {
    let text = text.trim();
    let is_one = |word: &str| word.eq_ignore_ascii_case(text);
    let mut all = words(kind)?.iter();
    if let Some(found) = all.position(|word| !word.is_empty() && is_one(word)) {
        return Some(found as u32);
    }
    const SEEN: [&str; 14] = [
        "block",
        "list-item",
        "run-in",
        "compact",
        "marker",
        "table",
        "inline-table",
        "table-row-group",
        "table-header-group",
        "table-footer-group",
        "table-row",
        "table-column-group",
        "table-column",
        "table-cell",
    ];
    match kind {
        3 if SEEN.iter().any(|word| is_one(word)) || is_one("table-caption") => Some(0),
        4 if is_one("auto") => Some(0),
        4 if is_one("scroll") => Some(1),
        7 if is_one("collapse") => Some(1),
        _ => None,
    }
}

/// The simple values of `D2D1_SVG_ATTRIBUTE_POD_TYPE`: how many bytes each one takes up.
pub fn pod_size(kind: u32) -> Option<usize> {
    Some(match kind {
        0 | 2..=7 | 9 | 10 => 4,
        1 | 12 => 16,
        8 => 24,
        11 => 12,
        13 => 8,
        _ => return None,
    })
}

/// An attribute as one of those values, in parts of four bytes.
pub fn to_pod(kind: u32, text: &str) -> Option<Vec<u32>> {
    let floats = |all: &[f32]| all.iter().map(|value| value.to_bits()).collect::<Vec<_>>();
    Some(match kind {
        0 => {
            let length = Length::parse(text)?;
            floats(&[length.of(1.0)])
        }
        1 => floats(&color(text)?),
        8 => floats(&matrix(text)?),
        11 => {
            let aspect = Aspect::parse(text)?;
            alloc::vec![aspect.defers, aspect.align, aspect.covers]
        }
        12 => {
            let all = numbers(text)?;
            (all.len() == 4).then(|| floats(&all))?
        }
        13 => {
            let length = Length::parse(text)?;
            alloc::vec![length.value.to_bits(), length.units]
        }
        _ => alloc::vec![word(kind, text)?],
    })
}

/// And the other way round.
pub fn from_pod(kind: u32, parts: &[u32]) -> Option<String> {
    let floats: Vec<f32> = parts.iter().map(|&part| f32::from_bits(part)).collect();
    let is_fine = |all: &[f32]| all.iter().all(|value| value.is_finite());
    Some(match kind {
        0 | 12 if is_fine(&floats) => written(&floats),
        1 if is_fine(&floats) => color_text(&floats.try_into().ok()?),
        8 if is_fine(&floats) => format!("matrix({})", written(&floats)),
        11 => Aspect {
            defers: parts[0],
            align: parts[1],
            covers: parts[2],
        }
        .text()?,
        13 if is_fine(&floats[..1]) && parts[1] < 2 => Length {
            value: floats[0],
            units: parts[1],
        }
        .text(),
        0 | 1 | 8 | 12 | 13 => return None,
        _ => words(kind)?
            .get(parts[0] as usize)
            .filter(|word| !word.is_empty())
            .map(|word| (*word).into())?,
    })
}
