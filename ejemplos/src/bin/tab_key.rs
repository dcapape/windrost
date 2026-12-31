//! The Tab key in `cmd`. It writes in the console the keys that someone would press, and opens a
//! `cmd` that reads them; each line leaves in a file what it has ended up being.

use std::process::{Command, ExitCode};
use std::thread::sleep;
use std::time::Duration;
use std::{env, fs};

const FOLDER: &str = r"C:\Users\usuario\tab-key";
const TAB: u16 = 9;
/// Shift+Tab, Left and Up, which are not characters.
const BACK: char = '\u{E000}';
const LEFT: char = '\u{E001}';
const UP: char = '\u{E002}';

/// `INPUT_RECORD`, with a `KEY_EVENT_RECORD`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Key {
    kind: u16,
    space: u16,
    down: i32,
    repeat: u16,
    key: u16,
    scan: u16,
    character: u16,
    state: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> isize;
    fn GetNumberOfConsoleInputEvents(console: isize, count: *mut u32) -> i32;
    fn WriteConsoleInputW(console: isize, keys: *const Key, count: u32, written: *mut u32) -> i32;
}

fn press(text: &str) {
    const ENHANCED: u32 = 0x100;
    const SHIFT: u32 = 0x10;
    let keys = text.chars().map(|c| {
        let (key, character, state) = match c {
            '\t' => (TAB, TAB, 0),
            BACK => (TAB, TAB, SHIFT),
            LEFT => (0x25, 0, ENHANCED),
            UP => (0x26, 0, ENHANCED),
            '\r' => (13, 13, 0),
            c => (0, c as u16, 0),
        };
        Key {
            kind: 1,
            space: 0,
            down: 1,
            repeat: 1,
            key,
            scan: 0,
            character,
            state,
        }
    });
    let keys: Vec<Key> = keys.collect();
    // Not all of them fit at once: each lot goes when the one before has been read.
    for keys in keys.chunks(100) {
        let (mut written, mut waiting) = (0, 1);
        // SAFETY: the pointers are valid during the calls.
        unsafe {
            let input = GetStdHandle(-10_i32 as u32);
            while waiting != 0 {
                assert!(GetNumberOfConsoleInputEvents(input, &mut waiting) != 0);
                sleep(Duration::from_millis(5));
            }
            WriteConsoleInputW(input, keys.as_ptr(), keys.len() as u32, &mut written);
        }
        assert!(written as usize == keys.len());
    }
}

fn main() -> ExitCode {
    let _ = fs::remove_dir_all(FOLDER);
    for folder in [
        "",
        r"\alpha",
        r"\alpha\inside",
        r"\two words",
        r"\two words\deep",
    ] {
        fs::create_dir(format!("{FOLDER}{folder}")).unwrap();
    }
    for file in [
        "alpine.txt",
        "Alps.txt",
        "one & two.txt",
        r"two words\file.txt",
    ] {
        fs::write(format!(r"{FOLDER}\{file}"), "text").unwrap();
    }
    env::set_current_dir(FOLDER).unwrap();
    let long = "x".repeat(200);
    // What is typed after `echo `, and what it ends up being.
    let tests = [
        ("alpi\t", "alpine.txt"),
        ("al\t", "alpha"),
        ("al\t\t", "alpine.txt"),
        ("al\t\t\t\t", "alpha"),
        ("al\u{E000}", "Alps.txt"),
        ("al\t\t\u{E000}", "alpha"),
        ("on\t", "\"one & two.txt\""),
        ("two\t", "\"two words\""),
        ("two\t\\f\t", "\"two words\\file.txt\""),
        ("alpha\\\t", r"alpha\inside"),
        ("alpha/\t", "alpha/inside"),
        ("*ps\t", "*ps"),
        ("*ps.txt\t", "Alps.txt"),
        ("nothing\t", "nothing"),
        ("nothing\tal\t", "nothingal"),
        ("a al\t b", "a alpha b"),
        // What goes after the cursor is lost, as in Windows.
        ("al rest\u{E001}\u{E001}\u{E001}\u{E001}\u{E001}\t", "alpha"),
        (
            "C:\\Users\\usuario\\tab-key\\alph\t",
            r"C:\Users\usuario\tab-key\alpha",
        ),
    ];
    let mut keys = String::new();
    for (index, (typed, _)) in tests.iter().enumerate() {
        // The redirection goes first, because the Tab removes what goes after.
        keys += &format!(">{index}.out echo {typed}\r");
    }
    let count = tests.len();
    keys += &format!(">{count}.out echo {long} alpi\t\r");
    // Only folders, and the history has the whole line.
    keys += &format!("cd al\t\t\t\r>..\\{}.out cd\r", count + 1);
    keys += &format!("cd ..\r>{}.out echo alps\t\r", count + 2);
    keys += &format!("{UP}.again\r");
    keys += "exit\r";
    let mut cmd = Command::new("cmd").arg("/q").spawn().unwrap();
    press(&keys);
    let code = cmd.wait().unwrap();
    println!("cmd: {code}");
    let mut wrong = 0;
    let mut check = |name: &str, index: usize, expected: &str| {
        let found = fs::read_to_string(format!(r"{FOLDER}\{index}.out")).unwrap_or_default();
        let found = found.trim_end();
        if found == expected {
            println!("{name}: ok");
        } else {
            wrong += 1;
            println!("{name}: WRONG, {found:?} and not {expected:?}");
        }
    };
    for (index, (typed, expected)) in tests.iter().enumerate() {
        check(&format!("{typed:?}"), index, expected);
    }
    check(
        "a line of several rows",
        count,
        &format!("{long} alpine.txt"),
    );
    check("cd", count + 1, &format!(r"{FOLDER}\alpha"));
    check("from the history", count + 2, "Alps.txt.again");
    env::set_current_dir(r"C:\").unwrap();
    let _ = fs::remove_dir_all(FOLDER);
    println!("tab key: {wrong} wrong");
    ExitCode::from((wrong != 0) as u8)
}
