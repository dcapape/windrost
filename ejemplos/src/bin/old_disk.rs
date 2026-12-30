//! What mi-os does at startup with a disk from another version: `cargo xtask test old-disk`. It lays
//! out the folders as they were, restarts, and looks at where everything is. It is only for mi-os.

use std::path::Path;
use std::{fs, io};

const STEP: &str = r"C:\Temp\old-disk.txt";
const GESTOR: &str = r"C:\Program Files\Gestor";
const OLD_GESTOR: &str = r"C:\Apps";
const RUSTYARD: &str = r"C:\Program Files\Rustyard";
const OWN_RUSTYARD: &str = r"C:\Users\usuario\AppData\Local\rustyard";
const OLD_RUSTYARD: &str = r"C:\Windows\Rustyard";
const START: &str = r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs";
const OWN_START: &str =
    r"C:\Users\usuario\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Rustyard Apps";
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
            is_link(OWN_RUSTYARD) && player(OWN_RUSTYARD),
        ),
        ("rustyard", exists(&format!(r"{RUSTYARD}\rustyard.exe"))),
        ("command", exists(&format!(r"{RUSTYARD}\bin\PlayForge.cmd"))),
        (
            "shortcuts",
            is_link(OWN_START) && exists(&format!(r"{START}\Rustyard Apps\PlayForge.lnk")),
        ),
        ("settings", exists(SETTINGS)),
        ("no old folder", !exists(OLD_GESTOR)),
    ];
    check("new disk", &facts);
}

/// As the versions before this one left it, with some changes made by the user.
fn lay_out() -> io::Result<()> {
    fs::create_dir_all(OLD_RUSTYARD)?;
    for name in ["rustyard.exe", "ORIGEN.txt", "LICENSE.txt"] {
        fs::rename(
            format!(r"{RUSTYARD}\{name}"),
            format!(r"{OLD_RUSTYARD}\{name}"),
        )?;
    }
    // It has updated itself.
    fs::write(format!(r"{OLD_RUSTYARD}\rustyard.exe"), "newer")?;
    fs::remove_dir(OWN_RUSTYARD)?;
    fs::rename(RUSTYARD, OWN_RUSTYARD)?;
    fs::remove_dir(OWN_START)?;
    fs::rename(format!(r"{START}\Rustyard Apps"), OWN_START)?;
    // Rustyard had a newer version of the player.
    let own = format!(r"{OWN_RUSTYARD}\receipts\playforge.toml");
    let text = fs::read_to_string(&own)?;
    let line = text.lines().find(|l| l.starts_with("version")).unwrap();
    fs::write(&own, text.replace(line, r#"version = "v99.0.0""#))?;
    fs::write(
        format!(r"{OWN_RUSTYARD}\apps\playforge\PlayForge.exe"),
        "newer",
    )?;
    put(
        &format!(r"{OWN_RUSTYARD}\apps\playforge\PlayForge.portable"),
        "",
    )?;
    fs::write(SETTINGS, "mine")?;
    // What `gestor` had installed.
    put(&format!(r"{OLD_GESTOR}\tool\tool.exe"), "tool")?;
    put(&format!(r"{OLD_GESTOR}\bin\tool.exe"), "launcher")?;
    for path in RETIRED {
        put(path, "old")?;
    }
    // Not from mi-os, although it is in its folder.
    put(r"C:\Windows\Pinget\mine.txt", "mine")?;
    put(r"C:\Windows\Pinget\pinget.exe", "old")?;
    // Those versions did not write down anything.
    fs::remove_file(format!(r"{CONFIG}\files.txt"))?;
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
            is_link(OWN_RUSTYARD) && exists(&format!(r"{OWN_RUSTYARD}\bin\PlayForge.cmd")),
        ),
        (
            "shortcuts",
            is_link(OWN_START) && exists(&format!(r"{START}\Rustyard Apps\PlayForge.lnk")),
        ),
    ];
    check("moved", &facts);
    let mut facts = RETIRED.map(|path| (path, !exists(path))).to_vec();
    facts.extend([
        ("empty folder", !exists(r"C:\Windows\PlayForge")),
        ("old rustyard", !exists(OLD_RUSTYARD)),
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
        ("this program", exists(r"C:\Pruebas\old_disk.exe")),
    ];
    check("kept", &facts);
}

fn main() -> io::Result<()> {
    const POWER_OFF: u32 = 8;
    const REBOOT: u32 = 2;
    // On Windows it would restart it.
    if !exists(r"C:\Windows\Unix") {
        println!("solo es para mi-os");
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
