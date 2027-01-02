//! The drawings of the keys, as lines on a square of 24.

use tiny_skia::{Path, PathBuilder};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Back,
    Tab,
    Caps,
    Enter,
    Shift,
    Windows,
    Up,
    Down,
    Left,
    Right,
    Size,
    Close,
}

/// `M` and `L` have a point; `C`, three; `Z` closes.
fn lines(icon: Icon) -> &'static str {
    match icon {
        Icon::Back => {
            "M 9 5.5 L 19 5.5 C 20.4 5.5 21.5 6.6 21.5 8 L 21.5 16 C 21.5 17.4 20.4 18.5 19 18.5 \
             L 9 18.5 L 2.5 12 Z M 11.5 9.3 L 16.9 14.7 M 16.9 9.3 L 11.5 14.7"
        }
        Icon::Tab => "M 3 12 L 17 12 M 12 7 L 17 12 L 12 17 M 20.5 6 L 20.5 18",
        Icon::Caps => "M 12 3.5 L 4 12 L 8 12 L 8 16 L 16 16 L 16 12 L 20 12 Z M 8 20 L 16 20",
        Icon::Enter => {
            "M 20 5.5 L 20 11 C 20 12.7 18.7 14 17 14 L 4.5 14 M 9 9.5 L 4.5 14 L 9 18.5"
        }
        Icon::Shift => "M 12 4 L 4 12.5 L 8 12.5 L 8 19.5 L 16 19.5 L 16 12.5 L 20 12.5 Z",
        Icon::Windows => {
            "M 4 4 L 11 4 L 11 11 L 4 11 Z M 13 4 L 20 4 L 20 11 L 13 11 Z \
             M 4 13 L 11 13 L 11 20 L 4 20 Z M 13 13 L 20 13 L 20 20 L 13 20 Z"
        }
        Icon::Up => "M 6 14.5 L 12 8.5 L 18 14.5",
        Icon::Down => "M 6 9.5 L 12 15.5 L 18 9.5",
        Icon::Left => "M 14.5 6 L 8.5 12 L 14.5 18",
        Icon::Right => "M 9.5 6 L 15.5 12 L 9.5 18",
        Icon::Size => {
            "M 14 4.5 L 19.5 4.5 L 19.5 10 M 19.5 4.5 L 13 11 M 10 19.5 L 4.5 19.5 L 4.5 14 M 4.5 19.5 L 11 13"
        }
        Icon::Close => "M 6 6 L 18 18 M 18 6 L 6 18",
    }
}

/// Whether it is filled when what it does is on.
pub fn can_fill(icon: Icon) -> bool {
    matches!(icon, Icon::Shift | Icon::Caps)
}

/// The drawing, with its middle there and that size.
pub fn path(icon: Icon, (x, y): (f32, f32), size: f32) -> Option<Path> {
    let scale = size / 24.0;
    let mut numbers = lines(icon).split_whitespace();
    let mut path = PathBuilder::new();
    while let Some(order) = numbers.next() {
        let mut point = || {
            let mut next = || numbers.next()?.parse::<f32>().ok();
            Some((x + (next()? - 12.0) * scale, y + (next()? - 12.0) * scale))
        };
        match order {
            "M" => point().map(|(x, y)| path.move_to(x, y))?,
            "L" => point().map(|(x, y)| path.line_to(x, y))?,
            "C" => {
                let (a, b, c) = (point()?, point()?, point()?);
                path.cubic_to(a.0, a.1, b.0, b.1, c.0, c.1);
            }
            "Z" => path.close(),
            _ => return None,
        }
    }
    path.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_of_them_are_well_written() {
        use Icon::*;
        for icon in [
            Back, Tab, Caps, Enter, Shift, Windows, Up, Down, Left, Right, Size, Close,
        ] {
            let path = path(icon, (12.0, 12.0), 24.0).expect("a drawing");
            let area = path.bounds();
            assert!(area.left() >= 1.0 && area.right() <= 23.0, "{icon:?}");
            assert!(area.top() >= 1.0 && area.bottom() <= 23.0, "{icon:?}");
        }
    }
}
