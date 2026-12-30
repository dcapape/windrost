//! Test of the Windows commands that are programs of their own, such as `findstr` or `robocopy`,
//! called from `cmd`. It writes in the registry, so it is only for mi-os: it must never be among
//! the ones that are compared with Windows.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::windows::process::CommandExt;
use std::process::{Command, ExitCode, Stdio};

/// The line, the code it ends with and what it shows, without spaces at the end of the lines. With
/// `…`, only that each part is there, in order.
const LINES: &[(&str, i32, &str)] = &[
    // Texts.
    (
        "findstr /n /i \"two three\" a.txt",
        0,
        "2:two words\n3:Three",
    ),
    ("findstr /r \"^f.*[0-9]$\" a.txt", 0, "four 42"),
    ("findstr /s /m /c:\"in\" *.txt", 0, "d\\sub\\in.txt"),
    ("findstr nothing a.txt", 1, ""),
    ("type a.txt | findstr /v o", 0, "Three"),
    ("find /c \"o\" a.txt", 0, "\n---------- A.TXT: 3"),
    ("type a.txt | find /i \"TWO\"", 0, "two words"),
    (
        "%SystemRoot%\\System32\\find.exe \"42\" < a.txt",
        0,
        "four 42",
    ),
    ("sort a.txt", 0, "four 42\none\nThree\ntwo words"),
    ("type a.txt | sort /r", 0, "two words\nThree\none\nfour 42"),
    (
        "fc a.txt b.txt",
        1,
        "Comparing files a.txt and b.txt\n*****…TWO words…*****",
    ),
    (
        "fc /b a.txt a.txt",
        0,
        "Comparing files a.txt and a.txt\nFC: no differences encountered",
    ),
    // Files.
    (
        "attrib +r a.txt & attrib a.txt & attrib -r a.txt",
        0,
        "A    R…a.txt",
    ),
    ("tree /a d", 0, "Folder PATH listing…\\---sub"),
    (
        "xcopy d x /s /i",
        0,
        "d\\out.log\nd\\sub\\in.txt\n2 File(s) copied",
    ),
    (
        "robocopy d r /mir /njh /njs /ndl",
        1,
        "…New File…out.log…New File…in.txt",
    ),
    ("robocopy d r /mir /njh /njs /ndl", 0, ""),
    (
        "forfiles /s /m *.txt /p d /c \"cmd /c echo @relpath @fsize\"",
        0,
        "\n\".\\sub\\in.txt\" 6",
    ),
    (
        "mklink l.txt a.txt & type l.txt",
        0,
        "symbolic link created for l.txt <<===>> a.txt\none…",
    ),
    (
        "mklink /j j d & dir /b j",
        0,
        "Junction created for j <<===>> d\nout.log\nsub",
    ),
    (
        "tar -cf t.tar d a.txt & tar -tf t.tar",
        0,
        "d/\nd/out.log\nd/sub/\nd/sub/in.txt\na.txt",
    ),
    (
        "tar -czf t.tgz d & md g & tar -xf t.tgz -C g & type g\\d\\sub\\in.txt",
        0,
        "inside",
    ),
    (
        "tar -a -cf t.zip d & md z & tar -xf t.zip -C z & type z\\d\\sub\\in.txt",
        0,
        "inside",
    ),
    (
        "tar -a -cf t.tar.xz d & tar -tf t.tar.xz",
        0,
        "d/…d/sub/in.txt",
    ),
    (
        "tar -a -cf t.tar.bz2 d & tar -tf t.tar.bz2",
        0,
        "d/…d/sub/in.txt",
    ),
    (
        "tar -a -cf t.tar.zst d & tar -tf t.tar.zst",
        0,
        "d/…d/sub/in.txt",
    ),
    (
        "certutil -hashfile d\\sub\\in.txt SHA256",
        0,
        "SHA256 hash of d\\sub\\in.txt:\n\
         106b086224a4d945eae25f7be3805a931a873270326dd868b0e41f71ee9fff72\n\
         CertUtil: -hashfile command completed successfully.",
    ),
    (
        "certutil -encode a.txt a.b64 >nul & certutil -decode a.b64 c.txt >nul & fc a.txt c.txt",
        0,
        "…no differences…",
    ),
    // The system.
    ("chcp", 0, "Active code page: 65001"),
    ("choice /c abc /m Which < key.txt", 2, "Which [A,B,C]?B"),
    ("choice /t 1 /d n < nul", 2, "[Y,N]?N"),
    (
        "systeminfo",
        0,
        "…Host Name:…OS Name:…mi-os…Total Physical Memory:…",
    ),
    (
        "help tree",
        0,
        "Graphically displays the directory structure of a path.\n…",
    ),
    (
        "dir /?",
        0,
        "Displays a list of files and subdirectories in a directory.\n…",
    ),
    (
        "if /?",
        0,
        "Performs conditional processing in batch programs.\n…",
    ),
    ("rundll32 kernel32.dll,GetTickCount", 0, ""),
    ("regsvr32 /s kernel32.dll", 4, ""),
    ("type a.txt | clip", 0, ""),
    // The registry.
    (
        "assoc .mios=miosfile & assoc .mios",
        0,
        ".mios=miosfile\n.mios=miosfile",
    ),
    (
        "ftype miosfile=\"%SystemRoot%\\a.exe\" \"%1\" & ftype miosfile",
        0,
        "miosfile=\"C:\\Windows\\a.exe\" \"%1\"\nmiosfile=\"C:\\Windows\\a.exe\" \"%1\"",
    ),
    (
        "ftype miosfile= & assoc .mios= & assoc .mios",
        1,
        "File association not found for extension .mios",
    ),
    (
        "setx MIOS_PLAIN \"some text\"",
        0,
        "\nSUCCESS: Specified value was saved.",
    ),
    (
        "setx MIOS_WHOLE computer /m",
        0,
        "\nSUCCESS: Specified value was saved.",
    ),
    (
        "reg add HKCU\\Environment /v MIOS_OTHER /t REG_EXPAND_SZ /d \"[%MIOS_PLAIN%]\" /f",
        0,
        "…",
    ),
    (
        "setx PATH C:\\Mine",
        0,
        "\nSUCCESS: Specified value was saved.",
    ),
    // This program has been opened by the kernel, as the desktop: what it opens gets them.
    (
        "echo %MIOS_PLAIN% %MIOS_WHOLE% %MIOS_OTHER%",
        0,
        "some text computer [some text]",
    ),
    (
        "path",
        0,
        "PATH=C:\\Windows\\System32;C:\\Windows;…;C:\\Mine",
    ),
    ("set MI_OS", 1, "…"),
    // The network.
    (
        "ping -n 1 127.0.0.1",
        0,
        "\nPinging 127.0.0.1 with 32 bytes of data:\nReply from 127.0.0.1: bytes=32…(0% loss)…",
    ),
    (
        "netstat -an",
        0,
        "\nActive Connections\n…Proto…TCP…LISTENING…",
    ),
    (
        "route print",
        0,
        "…Interface List…IPv4 Route Table…127.0.0.1…",
    ),
    ("curl -s http://127.0.0.1:41300/hello", 0, "GET /hello"),
    (
        "curl -s -o got.txt -w \"%{http_code}\" http://127.0.0.1:41300/x & type got.txt",
        0,
        "200GET /x",
    ),
];

/// Only if there is a network.
const OUTSIDE: &[(&str, i32, &str)] = &[
    ("ping -n 2 10.0.2.2", 0, "…Reply from 10.0.2.2…(0% loss)…"),
    ("arp -a", 0, "…Interface: 10.0.2.15…10.0.2.2…dynamic"),
    (
        "tracert -d -h 2 10.0.2.2",
        0,
        "\nTracing route to 10.0.2.2…\n\nTrace complete.",
    ),
];

fn is_expected(text: &str, wanted: &str) -> bool {
    let parts: Vec<&str> = wanted.split('…').collect();
    let mut rest = text;
    let last = parts.len() - 1;
    for (index, part) in parts.iter().enumerate() {
        let Some(at) = rest.find(part) else {
            return false;
        };
        if index == 0 && at != 0 {
            return false;
        }
        rest = &rest[at + part.len()..];
        if index == last && !part.is_empty() && !rest.is_empty() {
            return rest.ends_with(part);
        }
    }
    !wanted.is_empty() && (last > 0 || rest.is_empty()) || text.is_empty()
}

/// Answers to each request with its first two words.
fn serve() {
    let listener = TcpListener::bind("127.0.0.1:41300").expect("no se pudo escuchar");
    std::thread::spawn(move || {
        for connection in listener.incoming() {
            let Ok(mut connection) = connection else {
                continue;
            };
            let mut request = [0; 2048];
            let length = connection.read(&mut request).unwrap_or(0);
            let request = String::from_utf8_lossy(&request[..length]).into_owned();
            let words: Vec<&str> = request.split(' ').take(2).collect();
            let text = words.join(" ");
            let length = text.len();
            let _ = write!(
                connection,
                "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{text}"
            );
        }
    });
}

fn main() -> ExitCode {
    let folder = std::env::temp_dir().join("windows-commands");
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(folder.join(r"d\sub")).expect("no se pudo crear la carpeta");
    for (name, text) in [
        ("a.txt", "one\r\ntwo words\r\nThree\r\nfour 42\r\n"),
        ("b.txt", "one\r\nTWO words\r\nThree\r\nfour 42\r\n"),
        ("key.txt", "b"),
        (r"d\out.log", "outside"),
        (r"d\sub\in.txt", "inside"),
    ] {
        fs::write(folder.join(name), text).expect("no se pudo escribir");
    }
    serve();
    let outside = match std::env::args().nth(1).as_deref() {
        Some("network") => OUTSIDE,
        _ => &[],
    };
    let mut wrong = 0;
    for (line, code, wanted) in LINES.iter().chain(outside) {
        let output = Command::new("cmd")
            .raw_arg(format!("/d /s /c \"{line}\""))
            .current_dir(&folder)
            .stdin(Stdio::null())
            .output()
            .expect("no se pudo abrir cmd");
        let text = [output.stdout, output.stderr].concat();
        let text = String::from_utf8_lossy(&text).replace('\r', "");
        let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
        let text = lines.join("\n");
        let text = text.trim_end_matches('\n');
        let wanted = wanted.trim_end_matches('\n');
        if output.status.code() == Some(*code) && is_expected(text, wanted) {
            println!("ok: {line}");
            continue;
        }
        wrong += 1;
        println!("WRONG: {line}\n  wanted {code}: {wanted:?}");
        println!("  given {:?}: {text:?}", output.status.code());
    }
    println!(
        "windows commands: {} lines, {wrong} wrong",
        LINES.len() + outside.len()
    );
    ExitCode::from((wrong > 0) as u8)
}
