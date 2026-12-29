//! What each element can say and have inside, and how each value is written. The rest is left out,
//! as in Windows.

use super::values::{self, Aspect, Length, Paint, PathData};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// The ones that are seen, and the ones that have others inside.
const DRAWN: [&str; 15] = [
    "svg",
    "g",
    "defs",
    "use",
    "path",
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "image",
    "linearGradient",
    "radialGradient",
    "clipPath",
];
/// What clips can have.
const FIGURES: [&str; 8] = [
    "use", "path", "rect", "circle", "ellipse", "line", "polyline", "polygon",
];

pub fn is_known(tag: &str) -> bool {
    DRAWN.contains(&tag) || matches!(tag, "title" | "desc" | "stop")
}

/// Can an element have that other one inside?
pub fn accepts(parent: &str, child: &str) -> bool {
    match (parent, child) {
        // Only they have texts.
        ("title" | "desc", _) => child.is_empty(),
        ("", _) | (_, "") => false,
        (_, "title" | "desc") => true,
        ("svg" | "g" | "defs", _) => DRAWN.contains(&child),
        ("linearGradient" | "radialGradient", _) => child == "stop",
        ("clipPath", _) => FIGURES.contains(&child),
        _ => false,
    }
}

/// What an attribute holds.
#[derive(Clone, Copy)]
pub enum Kind {
    Id,
    Link,
    /// The image itself, which is not another element.
    Data,
    Url,
    Number,
    Length,
    Color,
    Paint,
    Dashes,
    /// One of the words of `values::word`.
    Word(u32),
    Matrix,
    Aspect,
    View,
    Points,
    Path,
}

/// What an attribute of an element holds, if it can have it.
pub fn kind(tag: &str, name: &str) -> Option<Kind> {
    if name == "id" {
        return (!tag.is_empty()).then_some(Kind::Id);
    }
    if matches!(tag, "" | "title" | "desc") {
        return None;
    }
    let everywhere = match name {
        "color" | "stop-color" => Kind::Color,
        "fill" | "stroke" => Kind::Paint,
        "fill-opacity" | "stroke-opacity" | "stop-opacity" | "opacity" => Kind::Number,
        "stroke-miterlimit" => Kind::Number,
        "stroke-width" | "stroke-dashoffset" => Kind::Length,
        "stroke-dasharray" => Kind::Dashes,
        "fill-rule" | "clip-rule" => Kind::Word(2),
        "display" => Kind::Word(3),
        "overflow" => Kind::Word(4),
        "stroke-linecap" => Kind::Word(5),
        "stroke-linejoin" => Kind::Word(6),
        "visibility" => Kind::Word(7),
        "clip-path" => Kind::Url,
        _ => return only_there(tag, name),
    };
    Some(everywhere)
}

/// Those that only some elements have.
fn only_there(tag: &str, name: &str) -> Option<Kind> {
    let is_gradient = matches!(tag, "linearGradient" | "radialGradient");
    let is_area = matches!(tag, "svg" | "use" | "rect" | "image");
    let (is_there, kind) = match name {
        "x" | "y" | "width" | "height" => (is_area, Kind::Length),
        "rx" | "ry" => (matches!(tag, "rect" | "ellipse"), Kind::Length),
        "cx" | "cy" => (
            matches!(tag, "circle" | "ellipse" | "radialGradient"),
            Kind::Length,
        ),
        "r" => (matches!(tag, "circle" | "radialGradient"), Kind::Length),
        "fx" | "fy" => (tag == "radialGradient", Kind::Length),
        "x1" | "y1" | "x2" | "y2" => (matches!(tag, "line" | "linearGradient"), Kind::Length),
        "offset" => (tag == "stop", Kind::Length),
        "d" => (tag == "path", Kind::Path),
        "points" => (matches!(tag, "polyline" | "polygon"), Kind::Points),
        "xlink:href" if tag == "image" => (true, Kind::Data),
        "xlink:href" => (is_gradient || tag == "use", Kind::Link),
        "viewBox" => (tag == "svg", Kind::View),
        "preserveAspectRatio" => (matches!(tag, "svg" | "image"), Kind::Aspect),
        "transform" => (!is_gradient && !matches!(tag, "svg" | "stop"), Kind::Matrix),
        "gradientTransform" => (is_gradient, Kind::Matrix),
        "gradientUnits" => (is_gradient, Kind::Word(9)),
        "clipPathUnits" => (tag == "clipPath", Kind::Word(9)),
        "spreadMethod" => (is_gradient, Kind::Word(10)),
        _ => return None,
    };
    is_there.then_some(kind)
}

impl Kind {
    /// A value as it is kept, or `None` if it is badly written. When it is going to be shown, its
    /// numbers have fewer digits.
    pub fn tidy(self, text: &str, is_shown: bool) -> Option<String> {
        if matches!(self, Self::Id) {
            return Some(text.into());
        }
        let text = text.trim();
        if text == super::INHERITED {
            return Some(text.into());
        }
        let write = |value: f32| match is_shown {
            true => values::short(value),
            false => format!("{value}"),
        };
        let written = |all: &[f32]| {
            let all: Vec<String> = all.iter().copied().map(write).collect();
            all.join(" ")
        };
        let length = |length: Length| {
            let sign = if length.units == 1 { "%" } else { "" };
            format!("{}{sign}", write(length.value))
        };
        Some(match self {
            Self::Id | Self::Link => text.into(),
            Self::Data => text.starts_with("data:").then(|| text.into())?,
            Self::Url if text.eq_ignore_ascii_case("none") => "url(#)".into(),
            Self::Url => {
                let (id, rest) = values::reference(text)?;
                rest.trim().is_empty().then(|| format!("url(#{id})"))?
            }
            Self::Number => write(Length::parse(text).filter(|own| own.units == 0)?.value),
            Self::Length => length(Length::parse(text)?),
            Self::Color if text.eq_ignore_ascii_case("currentColor") => "currentColor".into(),
            Self::Color => values::color_text(&values::color(text)?),
            Self::Paint => Paint::parse(text)?.text(),
            Self::Dashes => {
                let all = values::dashes(text)?;
                let all: Vec<String> = all.into_iter().map(length).collect();
                all.join(" ")
            }
            Self::Word(kind) => {
                let word = values::word(kind, text)?;
                values::from_pod(kind, &[word])?
            }
            Self::Matrix => format!("matrix({})", written(&values::matrix(text)?)),
            Self::Aspect => Aspect::parse(text)?.text()?,
            Self::View => {
                let all = values::numbers(text)?;
                (all.len() == 4).then(|| written(&all))?
            }
            Self::Points => {
                let all = values::points(text)?;
                let all = all
                    .iter()
                    .map(|at| format!("{},{}", write(at.x), write(at.y)));
                all.collect::<Vec<_>>().join(" ")
            }
            Self::Path => PathData::parse(text).text(write),
        })
    }

    /// Can it be asked for as `D2D1_SVG_ATTRIBUTE_POD_TYPE`?
    pub fn is_pod(self, wanted: u32) -> bool {
        match self {
            Self::Number => wanted == 0,
            Self::Length => matches!(wanted, 0 | 13),
            Self::Color | Self::Paint => wanted == 1,
            Self::Word(own) => wanted == own,
            Self::Matrix => wanted == 8,
            Self::Aspect => wanted == 11,
            Self::View => wanted == 12,
            _ => false,
        }
    }

    /// The identifier inside a value, if that is what it is.
    pub fn id(self, text: &str) -> Option<&str> {
        match self {
            Self::Id => Some(text),
            Self::Link => text.strip_prefix('#'),
            Self::Url => values::reference(text).map(|(id, _)| id),
            _ => None,
        }
    }

    /// And the other way round.
    pub fn with_id(self, id: &str) -> Option<String> {
        Some(match self {
            Self::Id => id.into(),
            Self::Link => format!("#{id}"),
            Self::Url => format!("url(#{id})"),
            _ => return None,
        })
    }
}
