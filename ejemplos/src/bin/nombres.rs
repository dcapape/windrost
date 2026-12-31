//! Test of the Windows commands that are programs in windrost (`copy`, `del`, `tasklist`…). On Windows
//! the real `cmd` performs them: the result must be the same.

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::Duration;
use std::{env, fs, thread};

/// On Windows, those that are not a separate program.
const INSIDE_CMD: [&str; 14] = [
    "cls", "copy", "del", "dir", "erase", "md", "move", "rd", "ren", "rename", "type", "ver",
    "start", "echo",
];

fn call(line: &str, folder: &Path) -> Output {
    let (name, arguments) = line.split_once(' ').unwrap_or((line, ""));
    let is_windows = !Path::new(r"C:\Windows\System32\ordenes.exe").exists();
    let mut command = match is_windows && INSIDE_CMD.contains(&name) {
        true => {
            let mut command = Command::new("cmd");
            command.raw_arg("/d /c").raw_arg(line);
            command
        }
        false => {
            let mut command = Command::new(name);
            command.raw_arg(arguments);
            command
        }
    };
    let command = command.current_dir(folder).stdin(Stdio::null());
    command.output().expect(name)
}

/// Everything in a folder, with what each file says.
fn tree(folder: &Path, indent: usize) {
    let mut entries: Vec<_> = fs::read_dir(folder).unwrap().flatten().collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let name = entry.file_name().into_string().unwrap();
        let path = entry.path();
        if path.is_dir() {
            println!("{:indent$}{name}\\", "");
            tree(&path, indent + 2);
        } else {
            let text = fs::read(&path).unwrap();
            println!("{:indent$}{name}: {}", "", text.escape_ascii());
        }
    }
}

fn main() {
    if env::args().nth(1).as_deref() == Some("wait") {
        thread::sleep(Duration::from_secs(60));
        return;
    }
    // With its number, in case it is run at the same time from two copies of the project.
    let root = env::temp_dir().join(format!("nombres-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    for (name, text) in [("uno.txt", "1"), ("dos.txt", "22"), ("tres.log", "333")] {
        fs::write(root.join(name), text).unwrap();
    }

    println!("-- Archivos");
    let run = |line: &str| {
        let code = call(line, &root).status.code();
        println!("{line}: {code:?}");
    };
    let changing = |lines: &[&str]| {
        lines.iter().for_each(|line| run(line));
        tree(&root, 2);
    };
    changing(&[r"md a\b\c", "md a", r#"md "con espacio""#]);
    changing(&[
        "copy uno.txt a",
        r"copy *.txt a\b",
        r"copy /y dos.txt a\uno.txt",
        r"copy tres.log a\cuatro.log /b",
        r"copy uno.txt+dos.txt juntos.dat /b",
        r#"copy uno.txt "con espacio\otro nombre.txt""#,
        r"copy *.txt a\*.bak",
        "copy nada.txt a",
        "copy uno.txt uno.txt",
    ]);
    changing(&[
        r"move a\cuatro.log a\b\c",
        r"move /y a\*.bak a\b\c",
        r"move a\b\c c",
        "move nada.txt a",
    ]);
    changing(&[
        r"ren c\cuatro.log cinco.log",
        r"ren c\*.bak *.old",
        r"ren a\b\uno.txt ?tro.*",
        r"rename a\b\dos.txt x*",
        "ren nada.txt algo.txt",
        r"ren uno.txt dos.txt",
        r"ren uno.txt a\uno.txt",
    ]);
    changing(&[
        "del nada.txt",
        r"del c\*.old",
        r"erase /q a\b",
        "del /s /q cinco.log",
        "rd a",
        "rd nada",
        "rd c",
        "rd /s /q a",
    ]);

    println!("-- Listas");
    fs::create_dir_all(root.join("sub").join("otra")).unwrap();
    fs::write(root.join("sub").join("Zeta.txt"), "z").unwrap();
    fs::write(
        root.join("sub").join("otra").join("alfa.txt"),
        "a".repeat(1234),
    )
    .unwrap();
    let place = root.display().to_string().to_lowercase();
    for line in [
        "dir /b",
        "dir /b *.txt",
        "dir /b sub",
        "dir /b /ad",
        "dir /b /a-d /o-n",
        "dir /b /o:-s /a:-d",
        "dir /b /s zeta.*",
        "dir /b/s zeta.*",
        "dir /b nada",
        "dir nada.txt",
        "type uno.txt",
        "type nada.txt",
        "cls",
        "where /q nombres-que-no-esta",
        "where kernel32.dll",
    ] {
        let output = call(line, &root);
        println!("{line}: {:?}", output.status.code());
        let text = String::from_utf8_lossy(&output.stdout).to_lowercase();
        // The name of the disk depends on the machine.
        for found in text.lines().filter(|line| !line.contains("volumen")) {
            println!("  {:?}", found.replace(&place, "<carpeta>"));
        }
    }
    // Of the full format, the columns: the date and the texts depend on the machine.
    let output = call("dir sub", &root);
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        if line.ends_with(" Zeta.txt") {
            println!("columnas: {:?}", line.get(17..));
        }
    }

    println!("-- Procesos");
    let own = env::current_exe().unwrap();
    let start = || Command::new(&own).arg("wait").spawn().unwrap();
    let list = |filter: &str| {
        let output = call(&format!("tasklist /nh /fo csv {filter}"), &root);
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        let names = text.lines().filter_map(|line| line.split("\",\"").next());
        let names: Vec<_> = names.filter(|name| name.starts_with('"')).collect();
        println!("  {:?} {names:?}", output.status.code());
    };
    for by_name in [false, true] {
        let mut child = start();
        let id = child.id();
        list(&format!("/fi \"pid eq {id}\""));
        list(&format!(
            "/fi \"imagename eq nombres.exe\" /fi \"pid eq {id}\""
        ));
        list(&format!(
            "/fi \"imagename eq otro.exe\" /fi \"pid eq {id}\""
        ));
        let order = match by_name {
            false => format!("taskkill /f /pid {id}"),
            // The filter is there so as not to close this very test.
            true => format!("taskkill /f /im nombres.exe /fi \"pid eq {id}\""),
        };
        let code = call(&order, &root).status.code();
        println!(
            "cerrarlo: {code:?}, termina con {:?}",
            child.wait().unwrap().code()
        );
    }

    println!("-- Módulos");
    let mut child = start();
    let id = child.id();
    // Until it has loaded them all.
    thread::sleep(Duration::from_millis(500));
    let modules = |arguments: &str| {
        let line = format!("tasklist /m {arguments} /fi \"pid eq {id}\"");
        let output = call(&line, &root);
        let text = String::from_utf8_lossy(&output.stdout).to_lowercase();
        (
            output.status.code(),
            text.replace(&id.to_string(), "<pid>").trim().to_owned(),
        )
    };
    println!("una: {:?}", modules("kernel32.dll /nh /fo csv"));
    println!("comodín: {:?}", modules("ntd* /nh /fo csv"));
    // Of the table, the names: its columns depend on the length of the PID.
    let (code, table) = modules("ntdll.dll /nh");
    let words: Vec<_> = table.split_whitespace().collect();
    println!("tabla: {code:?} {words:?}");
    let (code, all) = modules("/nh /fo csv");
    println!(
        "todas: {code:?} {}",
        all.starts_with("\"nombres.exe\",\"<pid>\",\"ntdll.dll,kernel32.dll,")
    );
    for name in ["no-esta.dll", "kernel32", "nombres.exe"] {
        let (code, text) = modules(&format!("{name} /nh /fo csv"));
        println!("{name}: {code:?} {}", text.contains("<pid>"));
    }
    child.kill().unwrap();
    child.wait().unwrap();

    let code = |line| call(line, &root).status.code();
    println!(
        "no existe: {:?}",
        code("taskkill /f /im nombres-que-no-esta.exe")
    );
    println!(
        "mal escrito: {:?} {:?}",
        code("taskkill /zz"),
        code("tasklist /zz")
    );
    fs::remove_dir_all(&root).unwrap();
}
