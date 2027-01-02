//! Volumes that Linux has made, if `COW_IMAGES` says in which folder they are: each `NAME.img` has beside
//! it what Linux sees, in `NAME.txt`.

mod common;

use common::{Image, compare, expected, read_all};
use cow::Volume;
use std::{env, fs};

#[test]
fn as_linux_sees_them() {
    let Some(folder) = env::var_os("COW_IMAGES") else {
        return;
    };
    let mut wrong = Vec::new();
    for file in fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_none_or(|kind| kind != "img") {
            continue;
        }
        let text = fs::read_to_string(path.with_extension("txt")).unwrap();
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let result = std::panic::catch_unwind(|| {
            let mut volume = Volume::open(Image(fs::File::open(&path).unwrap())).unwrap();
            println!("{name}: {:?}", volume.about());
            compare(&read_all(&mut volume).unwrap(), &expected(&text));
        });
        println!("{name}: {}", if result.is_ok() { "good" } else { "WRONG" });
        if result.is_err() {
            wrong.push(name);
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}
