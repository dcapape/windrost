//! The files that can be seen, and the others of their folder.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Picture,
    Video,
}

/// Those that GDI+ opens. `shell32.dll` opens with this program the ones of both lists.
pub const PICTURES: [&str; 12] = [
    "jpg", "jpeg", "jpe", "jfif", "png", "apng", "gif", "bmp", "dib", "tif", "tiff", "ico",
];
/// Those that Media Foundation opens.
pub const VIDEOS: [&str; 7] = ["mp4", "m4v", "mov", "3gp", "mkv", "webm", "avi"];

pub fn kind(path: &Path) -> Option<Kind> {
    let extension = path.extension()?.to_str()?;
    let is_in = |list: &[&str]| list.iter().any(|one| one.eq_ignore_ascii_case(extension));
    if is_in(&PICTURES) {
        Some(Kind::Picture)
    } else {
        is_in(&VIDEOS).then_some(Kind::Video)
    }
}

/// Takes the number that a text starts with, without the zeros on its left.
fn number<'a>(text: &mut &'a str) -> &'a str {
    let end = text.find(|c: char| !c.is_ascii_digit());
    let (digits, rest) = text.split_at(end.unwrap_or(text.len()));
    *text = rest;
    digits.trim_start_matches('0')
}

/// As people order them: without looking at capitals, and the 2 before the 10.
pub fn compare(one: &str, other: &str) -> Ordering {
    let (lower_one, lower_other) = (one.to_lowercase(), other.to_lowercase());
    let (mut a, mut b) = (&lower_one[..], &lower_other[..]);
    loop {
        let (Some(first), Some(second)) = (a.chars().next(), b.chars().next()) else {
            // If they only differ in capitals or in zeros, they still need an order.
            return a.len().cmp(&b.len()).then_with(|| one.cmp(other));
        };
        let order = if first.is_ascii_digit() && second.is_ascii_digit() {
            let (x, y) = (number(&mut a), number(&mut b));
            x.len().cmp(&y.len()).then_with(|| x.cmp(y))
        } else {
            (a, b) = (&a[first.len_utf8()..], &b[second.len_utf8()..]);
            first.cmp(&second)
        };
        if order != Ordering::Equal {
            return order;
        }
    }
}

/// Those of the folder of a file, in order, and which one it is. It is always there, even if its name
/// does not say that it can be seen.
pub fn neighbors(path: &Path) -> (Vec<PathBuf>, usize) {
    let name = |path: &Path| {
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    let own = name(path).to_lowercase();
    let is_own = |other: &Path| name(other).to_lowercase() == own;
    let entries = path
        .parent()
        .and_then(|folder| std::fs::read_dir(folder).ok());
    let mut files: Vec<PathBuf> = entries
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|other| !is_own(other) && kind(other).is_some() && !other.is_dir())
        .collect();
    files.push(path.to_owned());
    files.sort_by_cached_key(|file| Name(name(file)));
    let at = files.iter().position(|file| file == path);
    (files, at.unwrap_or(0))
}

#[derive(PartialEq, Eq)]
struct Name(String);

impl Ord for Name {
    fn cmp(&self, other: &Self) -> Ordering {
        compare(&self.0, &other.0)
    }
}

impl PartialOrd for Name {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_order_of_people() {
        let mut names = [
            "b.png",
            "img10.png",
            "IMG2.png",
            "img1.png",
            "A.png",
            "img02.png",
        ];
        names.sort_by(|a, b| compare(a, b));
        let wanted = [
            "A.png",
            "b.png",
            "img1.png",
            "IMG2.png",
            "img02.png",
            "img10.png",
        ];
        assert_eq!(names, wanted);
        assert_eq!(compare("ñu.png", "ñu.png"), Ordering::Equal);
        assert_eq!(compare("7", "7.png"), Ordering::Less);
    }

    #[test]
    fn what_can_be_seen() {
        assert_eq!(kind(Path::new("a/FOTO.JPG")), Some(Kind::Picture));
        assert_eq!(kind(Path::new("a/one.two.webm")), Some(Kind::Video));
        assert_eq!(kind(Path::new("a/notes.txt")), None);
        assert_eq!(kind(Path::new("png")), None);
    }

    #[test]
    fn the_neighbors() {
        let folder = std::env::temp_dir().join(format!("viewer-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("folder.png")).unwrap();
        for name in ["10.png", "9.gif", "notes.txt", "strange.data", "11.mp4"] {
            std::fs::write(folder.join(name), "").unwrap();
        }
        let names = |path: &str| {
            let (files, at) = neighbors(&folder.join(path));
            let name = |file: &PathBuf| file.file_name().unwrap().to_str().unwrap().to_owned();
            (files.iter().map(name).collect::<Vec<_>>().join(" "), at)
        };
        assert_eq!(names("10.png"), ("9.gif 10.png 11.mp4".into(), 1));
        // It was opened on purpose.
        assert_eq!(
            names("strange.data"),
            ("9.gif 10.png 11.mp4 strange.data".into(), 3)
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
