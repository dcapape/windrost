//! What windrost does at startup with a disk from another version: `cargo xtask test old-disk`. It lays
//! out the folders as they were, restarts, and looks at where everything is. It is only for windrost.

use std::os::windows::fs::symlink_dir;
use std::path::Path;
use std::{fs, io};

const STEP: &str = r"C:\Temp\old-disk.txt";
const GESTOR: &str = r"C:\Program Files\Gestor";
const OLD_GESTOR: &str = r"C:\Apps";
const RUSTYARD: &str = r"C:\Users\usuario\AppData\Local\rustyard";
/// Some versions had it there, with a link from its place.
const SHARED_RUSTYARD: &str = r"C:\Program Files\Rustyard";
const START: &str =
    r"C:\Users\usuario\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Rustyard Apps";
const SHARED_START: &str = r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Rustyard Apps";
const SETTINGS: &str = r"C:\Users\usuario\AppData\Roaming\PlayForge\PlayForge.json";
const CONFIG: &str = r"C:\Windows\System32\config";
/// What earlier versions brought and this one does not.
const RETIRED: [&str; 5] = [
    r"C:\Windows\PlayForge\PlayForge.exe",
    r"C:\Windows\PlayForge\shaders\sharpen.glsl",
    r"C:\Windows\Unix\playforge.exe",
    r"C:\Windows\Unix\d3d11.dll",
    r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\PlayForge.lnk",
];

#[link(name = "user32")]
unsafe extern "system" {
    fn ExitWindowsEx(what: u32, reason: u32) -> i32;
}

fn exists(path: &str) -> bool {
    Path::new(path).exists()
}

fn is_link(path: &str) -> bool {
    fs::symlink_metadata(path).is_ok_and(|data| data.file_type().is_symlink())
}

fn put(path: &str, text: &str) -> io::Result<()> {
    fs::create_dir_all(Path::new(path).parent().unwrap())?;
    fs::write(path, text)
}

fn holds(path: &str, text: &str) -> bool {
    fs::read(path).is_ok_and(|data| data == text.as_bytes())
}

/// Says what is wrong, if anything.
fn check(name: &str, facts: &[(&str, bool)]) {
    let wrong: Vec<_> = facts.iter().filter(|fact| !fact.1).collect();
    match wrong.is_empty() {
        true => println!("{name}: ok"),
        false => println!("{name}: MAL {wrong:?}"),
    }
}

fn receipt() -> String {
    format!(r"{RUSTYARD}\receipts\playforge.toml")
}

fn new_disk() {
    let player = |root: &str| exists(&format!(r"{root}\apps\playforge\PlayForge.exe"));
    let facts = [
        ("player", player(RUSTYARD) && exists(&receipt())),
        (
            "through the link",
            is_link(SHARED_RUSTYARD) && player(SHARED_RUSTYARD),
        ),
        ("rustyard", exists(&format!(r"{RUSTYARD}\rustyard.exe"))),
        ("command", exists(&format!(r"{RUSTYARD}\bin\PlayForge.cmd"))),
        (
            "shortcuts",
            !exists(SHARED_START) && exists(&format!(r"{START}\PlayForge.lnk")),
        ),
        ("settings", exists(SETTINGS)),
        ("no old folder", !exists(OLD_GESTOR)),
    ];
    check("new disk", &facts);
}

/// As earlier versions left it, with some changes made by the user.
fn lay_out() -> io::Result<()> {
    // It has updated itself.
    fs::write(format!(r"{RUSTYARD}\rustyard.exe"), "newer")?;
    fs::remove_dir(SHARED_RUSTYARD)?;
    fs::rename(RUSTYARD, SHARED_RUSTYARD)?;
    symlink_dir(SHARED_RUSTYARD, RUSTYARD)?;
    fs::rename(START, SHARED_START)?;
    symlink_dir(SHARED_START, START)?;
    // Rustyard had a newer version of the player.
    let own = format!(r"{RUSTYARD}\receipts\playforge.toml");
    let text = fs::read_to_string(&own)?;
    let line = text.lines().find(|l| l.starts_with("version")).unwrap();
    fs::write(&own, text.replace(line, r#"version = "v99.0.0""#))?;
    fs::write(format!(r"{RUSTYARD}\apps\playforge\PlayForge.exe"), "newer")?;
    put(
        &format!(r"{RUSTYARD}\apps\playforge\PlayForge.portable"),
        "",
    )?;
    fs::write(SETTINGS, "mine")?;
    // What `gestor` had installed.
    put(&format!(r"{OLD_GESTOR}\tool\tool.exe"), "tool")?;
    put(&format!(r"{OLD_GESTOR}\bin\tool.exe"), "launcher")?;
    for path in RETIRED {
        put(path, "old")?;
    }
    // Not from windrost, although it is in its folder.
    put(r"C:\Windows\Pinget\mine.txt", "mine")?;
    put(r"C:\Windows\Pinget\pinget.exe", "old")?;
    // Those versions did not write down anything, except for the last one.
    let list = [
        format!(r"{SHARED_RUSTYARD}\rustyard.exe"),
        format!(r"{SHARED_RUSTYARD}\LICENSE.txt"),
        format!(r"{SHARED_RUSTYARD}\retired.txt"),
        r"C:\Windows\Pinget\pinget.exe".into(),
    ];
    let list = [&list[..], &RETIRED.map(String::from)].concat();
    put(&format!(r"{RUSTYARD}\retired.txt"), "old")?;
    fs::write(format!(r"{CONFIG}\files.txt"), list.join("\n"))?;
    fs::remove_file(format!(r"{CONFIG}\given-playforge.txt"))
}

fn moved() {
    let facts = [
        (
            "gestor",
            holds(&format!(r"{GESTOR}\tool\tool.exe"), "tool")
                && holds(&format!(r"{GESTOR}\bin\tool.exe"), "launcher"),
        ),
        (
            "its old path",
            is_link(OLD_GESTOR) && holds(&format!(r"{OLD_GESTOR}\tool\tool.exe"), "tool"),
        ),
        (
            "rustyard, which had updated itself",
            holds(&format!(r"{RUSTYARD}\rustyard.exe"), "newer"),
        ),
        (
            "what rustyard had installed",
            is_link(SHARED_RUSTYARD)
                && !is_link(RUSTYARD)
                && exists(&format!(r"{SHARED_RUSTYARD}\bin\PlayForge.cmd")),
        ),
        (
            "shortcuts",
            is_link(SHARED_START)
                && !is_link(START)
                && exists(&format!(r"{SHARED_START}\PlayForge.lnk")),
        ),
    ];
    check("moved", &facts);
    let mut facts = RETIRED.map(|path| (path, !exists(path))).to_vec();
    facts.extend([
        ("empty folder", !exists(r"C:\Windows\PlayForge")),
        (
            "what it no longer has",
            !exists(&format!(r"{RUSTYARD}\retired.txt")),
        ),
        ("pinget", !exists(r"C:\Windows\Pinget\pinget.exe")),
    ]);
    check("deleted", &facts);
    let player = format!(r"{RUSTYARD}\apps\playforge");
    let facts = [
        (
            "newer player",
            holds(&format!(r"{player}\PlayForge.exe"), "newer")
                && fs::read_to_string(receipt()).is_ok_and(|text| text.contains("v99.0.0")),
        ),
        (
            "settings",
            holds(SETTINGS, "mine") && !exists(&format!(r"{player}\PlayForge.portable")),
        ),
        (
            "someone else's file",
            holds(r"C:\Windows\Pinget\mine.txt", "mine"),
        ),
        ("license", exists(&format!(r"{RUSTYARD}\LICENSE.txt"))),
        ("this program", exists(r"C:\Pruebas\old_disk.exe")),
    ];
    check("kept", &facts);
}

fn main() -> io::Result<()> {
    const POWER_OFF: u32 = 8;
    const REBOOT: u32 = 2;
    // On Windows it would restart it.
    if !exists(r"C:\Windows\Unix") {
        println!("solo es para windrost");
        return Ok(());
    }
    let step = fs::read_to_string(STEP).unwrap_or_default();
    match step.as_str() {
        "" => {
            new_disk();
            lay_out()?;
            fs::write(STEP, "1")?;
        }
        "1" => {
            moved();
            // The user removes the player.
            fs::remove_dir_all(format!(r"{RUSTYARD}\apps\playforge"))?;
            fs::remove_file(receipt())?;
            fs::write(STEP, "2")?;
        }
        _ => {
            let player = exists(&format!(r"{RUSTYARD}\apps\playforge")) || exists(&receipt());
            check("not put back", &[("player", !player)]);
            // SAFETY: the function is always available.
            unsafe { ExitWindowsEx(POWER_OFF, 0) };
            return Ok(());
        }
    }
    // SAFETY: the function is always available.
    unsafe { ExitWindowsEx(REBOOT, 0) };
    Ok(())
}
