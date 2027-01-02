//! Reading a stick with Btrfs in `D:` and another one with ZFS in `E:`, which Linux has made. Whoever runs
//! the test plugs them in. What there has to be is what Linux saw in them.

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::ptr::null_mut;
use std::thread::sleep;
use std::time::{Duration, Instant};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetVolumeInformationW(
        root: *const u16,
        name: *mut u16,
        size: u32,
        serial: *mut u32,
        longest: *mut u32,
        flags: *mut u32,
        system: *mut u16,
        system_size: u32,
    ) -> i32;
}

const WRITE_PROTECTED: i32 = 19;

fn about(root: &str) -> Option<(String, String)> {
    let path: Vec<u16> = root.encode_utf16().chain([0]).collect();
    let (mut name, mut system) = ([0_u16; 64], [0_u16; 64]);
    let none = null_mut::<c_void>();
    // SAFETY: both have those sizes, and the rest may be missing.
    let worked = unsafe {
        GetVolumeInformationW(
            path.as_ptr(),
            name.as_mut_ptr(),
            64,
            none.cast(),
            none.cast(),
            none.cast(),
            system.as_mut_ptr(),
            64,
        )
    };
    let text = |units: &[u16]| {
        let length = units.iter().position(|&unit| unit == 0);
        String::from_utf16_lossy(&units[..length.unwrap_or(units.len())])
    };
    (worked != 0).then(|| (text(&name), text(&system)))
}

/// As Windows has a name of Linux.
fn translated(path: &str) -> String {
    let changed = path.chars().map(|c| match c {
        '/' => '\\',
        ':' | '?' | '*' | '"' | '<' | '>' | '|' => char::from_u32(0xF000 + c as u32).unwrap(),
        c => c,
    });
    changed.collect()
}

fn digest(path: &Path) -> String {
    let data = match fs::read(path) {
        Ok(data) => data,
        Err(error) => return format!("{error:?}"),
    };
    let sum: String = Sha256::digest(&data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("{} {sum}", data.len())
}

fn walk(folder: &Path, root: &Path, found: &mut BTreeMap<String, (char, u64)>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let (path, about) = (entry.path(), entry.metadata().unwrap());
        let kind = match about.file_type() {
            kind if kind.is_symlink() => 'L',
            kind if kind.is_dir() => 'D',
            _ => 'F',
        };
        let name = path.strip_prefix(root).unwrap().to_str().unwrap().into();
        found.insert(name, (kind, about.last_write_time()));
        if kind == 'D' {
            walk(&path, root, found);
        }
    }
}

fn compare(root: &str, expected: &str) -> usize {
    const TO_1970: u64 = 116_444_736_000_000_000;
    let root = Path::new(root);
    let mut found = BTreeMap::new();
    walk(root, root, &mut found);
    let mut wrong = 0;
    for line in expected.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        let (kind, name) = (parts[0].chars().next().unwrap(), translated(parts[1]));
        let time = parts[3].parse::<u64>().unwrap() / 100 + TO_1970;
        let is_same = found.remove(&name) == Some((kind, time));
        if !is_same || kind == 'F' && digest(&root.join(&name)) != parts[2] {
            wrong += 1;
            println!("no es igual: {name}");
        }
    }
    wrong += found.len();
    found.keys().for_each(|name| println!("sobra: {name}"));
    wrong
}

fn code<T>(result: std::io::Result<T>) -> Option<i32> {
    result.err()?.raw_os_error()
}

fn main() {
    let all = [
        ("D:\\", include_str!("../../../cow/tests/images/btrfs.txt")),
        ("E:\\", include_str!("../../../cow/tests/images/zfs.txt")),
    ];
    let start = Instant::now();
    while all.iter().any(|(root, _)| about(root).is_none())
        && start.elapsed() < Duration::from_secs(40)
    {
        sleep(Duration::from_millis(50));
    }
    for (root, expected) in all {
        println!("{root} es {:?}", about(root));
        println!("{root} distintos: {}", compare(root, expected));
        let at = |name: &str| format!("{root}{name}");
        let text = |name: &str| fs::read_to_string(at(name)).ok();
        println!("{root} por un enlace: {:?}", text("link"));
        println!("{root} por otro desde la raíz: {:?}", text("absolute"));
        let through = fs::read(at(r"folder link\€uro.txt"));
        println!(
            "{root} por una carpeta: {:?}",
            through.map(|data| data.len()).ok()
        );
        println!(
            "{root} mayúsculas: {:?}, {:?}",
            text("Case.txt"),
            text("case.txt")
        );
        println!("{root} sin ellas: {:?}", text("HELLO.TXT"));
        let middle = File::open(at("sparse.bin")).and_then(|mut file| {
            let mut data = [0; 8];
            file.seek(SeekFrom::Start(599_999))?;
            file.read_exact(&mut data)?;
            Ok(data)
        });
        println!("{root} en medio: {:?}", middle.ok() == Some(*b"\0middle\0"));
        let changes = [
            code(File::create(at("new.txt"))),
            code(OpenOptions::new().write(true).open(at("hello.txt"))),
            code(fs::remove_file(at("hello.txt"))),
            code(fs::rename(at("hello.txt"), at("other.txt"))),
            code(fs::create_dir(at("new"))),
        ];
        let is_protected = changes.iter().all(|&code| code == Some(WRITE_PROTECTED));
        println!("{root} no se cambia: {is_protected}");
        if !is_protected {
            println!("{changes:?}");
        }
    }
}
