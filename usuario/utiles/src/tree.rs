//! `tree`: a drawing of the folders.

use crate::attributes;
use ordenes::line::{Line, Output};
use ordenes::words::{children, full};
use ordenes::{Result, failure};
use std::fs::DirEntry;
use std::os::windows::fs::MetadataExt;
use std::path::Path;

struct Drawing {
    files: bool,
    /// The one for each folder, the one for the last, the one that goes on and the one that does
    /// not.
    marks: [&'static str; 4],
    output: Output,
}

impl Drawing {
    fn folder(&mut self, path: &Path, before: &str) -> bool {
        let is_visible = |entry: &DirEntry| {
            let hidden = attributes::HIDDEN | attributes::SYSTEM;
            entry
                .metadata()
                .is_ok_and(|data| data.file_attributes() & hidden == 0)
        };
        let all = children(&path.to_string_lossy()).unwrap_or_default();
        let is_folder = |entry: &DirEntry| entry.file_type().is_ok_and(|kind| kind.is_dir());
        let all = all.into_iter().filter(is_visible);
        let (folders, files): (Vec<_>, Vec<_>) = all.partition(is_folder);
        let [middle, last, down, nothing] = self.marks;
        if self.files {
            let start = if folders.is_empty() { nothing } else { down };
            for file in &files {
                let name = file.file_name();
                self.output
                    .line(&format!("{before}{start}{}", name.to_string_lossy()));
            }
            if !files.is_empty() {
                self.output.line(format!("{before}{start}").trim_end());
            }
        }
        for (index, folder) in folders.iter().enumerate() {
            let is_last = index + 1 == folders.len();
            let (mark, next) = if is_last {
                (last, nothing)
            } else {
                (middle, down)
            };
            let name = folder.file_name();
            self.output
                .line(&format!("{before}{mark}{}", name.to_string_lossy()));
            self.folder(&folder.path(), &format!("{before}{next}"));
        }
        !folders.is_empty()
    }
}

pub fn run(arguments: &[String]) -> Result<u8> {
    let bad = |argument: &str| failure(1, format!("Invalid switch - {argument}"));
    let line = Line::parse(arguments, &["f", "a"], false, bad)?;
    let path = match &line.rest[..] {
        [] => ".",
        [path] => path,
        [_, other, ..] => return Err(failure(1, format!("Too many parameters - {other}"))),
    };
    let place = full(&path.replace('/', "\\"));
    let mut output = Output::new();
    match ordenes::folders::volume(&place) {
        Some((name, number)) if !name.is_empty() => {
            output.line(&format!("Folder PATH listing for volume {name}"));
            output.line(&format!("Volume serial number is {number}"));
        }
        Some((_, number)) => {
            output.line("Folder PATH listing");
            output.line(&format!("Volume serial number is {number}"));
        }
        None => {}
    }
    let shown = match path {
        "." => format!("{}.", place.get(..2).unwrap_or_default()),
        _ => place.to_uppercase(),
    };
    output.line(&shown);
    if !Path::new(&place).is_dir() {
        output.line(&format!(
            "Invalid path - {}",
            place.get(2..).unwrap_or(&place)
        ));
        output.line("No subfolders exist");
        output.line("");
        return Ok(1);
    }
    let marks = match line.has("a") {
        true => ["+---", "\\---", "|   ", "    "],
        false => ["├───", "└───", "│   ", "    "],
    };
    let files = line.has("f");
    let mut drawing = Drawing {
        files,
        marks,
        output,
    };
    if !drawing.folder(Path::new(&place), "") {
        drawing.output.line("No subfolders exist");
        drawing.output.line("");
    }
    Ok(0)
}
