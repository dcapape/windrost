//! Test of the Windows commands that are programs of their own, such as `findstr` or `robocopy`,
//! called from `cmd`. It writes in the registry, so it is only for mi-os: it must never be among
//! the ones that are compared with Windows.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, ExitCode, Output, Stdio};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::Duration;

/// `WINTRUST_FILE_INFO`.
#[repr(C)]
struct SignedFile {
    size: u32,
    path: *const u16,
    handle: usize,
    subject: usize,
}

/// `WINTRUST_DATA`.
#[repr(C)]
struct Trust {
    size: u32,
    policy: usize,
    subject: usize,
    window: u32,
    revocation: u32,
    kind: u32,
    file: *const SignedFile,
    action: u32,
    state: usize,
    url: usize,
    flags: u32,
    context: u32,
    settings: usize,
}

impl Default for Trust {
    fn default() -> Self {
        // SAFETY: with everything at zero it asks for nothing.
        unsafe { std::mem::zeroed() }
    }
}

#[link(name = "wintrust", kind = "raw-dylib")]
unsafe extern "system" {
    fn WinVerifyTrust(window: isize, action: *const [u8; 16], data: *mut Trust) -> u32;
}

/// `INPUT_RECORD`, of a key.
#[repr(C)]
struct KeyEvent {
    kind: u16,
    is_down: i32,
    count: u16,
    key: u16,
    scan: u16,
    unit: u16,
    state: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn WriteConsoleInputW(
        console: usize,
        keys: *const KeyEvent,
        count: u32,
        written: *mut u32,
    ) -> i32;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> usize;
    fn PostMessageW(window: usize, message: u32, word: usize, long: isize) -> i32;
}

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
    // Code pages. Each line leaves UTF-8 again: the console is the one of the test.
    ("chcp 99999", 1, "Invalid code page"),
    (
        "chcp 850 & chcp & chcp 932 & chcp 65001",
        0,
        "Active code page: 850\nActive code page: 850\nActive code page: 932\nActive code page: 65001",
    ),
    (
        "chcp 850 >nul & (echo año)>new.txt & chcp 65001 >nul & fc /b new.txt oem.txt",
        0,
        "Comparing files new.txt and oem.txt\nFC: no differences encountered",
    ),
    ("oem.bat", 0, "año"),
    ("gb.bat", 0, "a中ö💩"),
    (
        "certutil -f -encodehex gb.txt new.hex >nul & type new.hex",
        0,
        "0000\t61 d6 d0 81 30 8b 32 94  39 da 33 0d 0a…",
    ),
    (
        "chcp 51932 & chcp 65001",
        0,
        "Active code page: 51932\nActive code page: 65001",
    ),
    (
        "chcp 65000 & echo año, 1+1 & chcp 65001",
        0,
        "Active code page: 65000\na+APE-o, 1+-1\nActive code page: 65001",
    ),
    (
        "chcp 65000 >nul & (echo año💩+1)>new.txt & type new.txt & chcp 65001 >nul & certutil -f -encodehex new.txt new.hex >nul & type new.hex",
        0,
        "a+APE-o+2D3cqQAr-1\n0000\t61 2b 41 50 45 2d 6f 2b  32 44 33 63 71 51 41 72…",
    ),
    ("big5.bat", 0, "中\u{E000}"),
    (
        "chcp 850 >nul & (for /f %i in (oem.txt) do @set y=%i) & chcp 65001 >nul & call echo %y%",
        0,
        "año",
    ),
    (
        "chcp 850 >nul & findstr /n ñ oem.txt >new.txt & chcp 65001 >nul & certutil -f -encodehex new.txt new.hex >nul & type new.hex",
        0,
        "0000\t31 3a 61 a4 6f 0d 0a…",
    ),
    (
        "chcp 932 >nul & (echo あ)>new.txt & chcp 65001 >nul & certutil -f -encodehex new.txt new.hex >nul & type new.hex",
        0,
        "0000\t82 a0 0d 0a…",
    ),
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
    // Certificates and their stores.
    (
        "certutil raiz.der",
        0,
        "X509 Certificate:\nVersion: 3\n…Subject:\n    CN=mi-os raiz de prueba\n…Subject Type=CA…Root Certificate: Subject matches Issuer…Cert Hash(sha256): …completed successfully.",
    ),
    (
        "certutil -dump a.txt",
        1,
        "CertUtil: -dump command FAILED: 0x80092009…",
    ),
    (
        "certutil -verify bueno.der intermedio.der raiz.der",
        1,
        "…CERT_TRUST_IS_UNTRUSTED_ROOT…0x800b0109…",
    ),
    (
        "certutil -verify raiz.der",
        1,
        "…CERT_TRUST_IS_UNTRUSTED_ROOT…",
    ),
    (
        "certutil -verify bueno.der",
        1,
        "…CERT_TRUST_IS_PARTIAL_CHAIN…0x800b010a…",
    ),
    (
        "certutil -user -addstore Root raiz.der & rem no",
        0,
        "Root \"Trusted…0x800704c7 (WIN32: 1223 ERROR_CANCELLED)…The operation was canceled by the user.",
    ),
    (
        "certutil -user -addstore Root raiz.der",
        0,
        "Root \"Trusted Root Certification Authorities\"\n…\"mi-os raiz de prueba\" added to store.…",
    ),
    (
        "certutil -user -addstore Root raiz.der",
        0,
        "…\"mi-os raiz de prueba\" already in store.…",
    ),
    (
        "certutil -verify bueno.der intermedio.der",
        0,
        "…dwErrorStatus = 0x40\n…CertContext[0][2]:…Revocation check skipped…End Entity certificate…",
    ),
    ("certutil -verify raiz.der", 0, "…Cert is a CA certificate…"),
    (
        "certutil -addstore CA intermedio.der & certutil -verify bueno.der",
        0,
        "CA \"Intermediate…added to store.…dwErrorStatus = 0x40\n…",
    ),
    (
        "certutil -addstore Disallowed bueno.der >nul & certutil -verify bueno.der & certutil -delstore Disallowed bueno.example",
        0,
        "…CERT_TRUST_IS_EXPLICIT_DISTRUST…Deleting Certificate 0\n…0x800b0111…",
    ),
    (
        "certutil -store CA \"mi-os intermedio de prueba\" got.der & fc /b got.der intermedio.der",
        0,
        "CA…Issuer: CN=mi-os raiz de prueba…no differences…",
    ),
    (
        "certutil -delstore CA \"mi-os intermedio de prueba\" & certutil -store CA",
        0,
        "…Deleting Certificate 0\n…CA \"Intermediate Certification Authorities\"\nCertUtil: -store command completed successfully.",
    ),
    (
        "certutil -store Root \"ISRG Root X1\"",
        0,
        "…CN=ISRG Root X1, O=Internet Security Research Group, C=US…",
    ),
    (
        "certutil -verifystore Root \"ISRG Root X1\"",
        0,
        "…Certificate is valid…",
    ),
    (
        "certutil -delstore Root \"ISRG Root X1\"",
        1,
        "…Access is denied.",
    ),
    (
        "certutil -user -delstore Root \"mi-os raiz de prueba\" & rem no",
        0,
        "…Deleting Certificate 0\n…0x800704c7…",
    ),
    (
        "certutil -user -delstore Root \"mi-os raiz de prueba\" & certutil -user -store Root \"mi-os raiz de prueba\"",
        1,
        "…Deleting Certificate 0\n…0x80090011 (-2146893807 NTE_NOT_FOUND)…",
    ),
    // Private keys.
    (
        "certutil -p bad -dump antiguo.pfx",
        1,
        "CertUtil: -dump command FAILED: 0x80070056 (WIN32: 86 ERROR_INVALID_PASSWORD)…",
    ),
    (
        "certutil -p clave -dump antiguo.pfx",
        0,
        "…Certificate 0…Subject: CN=antiguo.example…Signature test passed…",
    ),
    (
        "certutil -dump antiguo.pfx & rem types clave",
        0,
        "…CN=antiguo.example…Signature test passed…",
    ),
    (
        "tar -acf s.zip --passphrase \"clave ñ\" --options zip:encryption=aes256 a.txt & tar -xOf s.zip & rem types clave ñ",
        0,
        "one\ntwo words\nThree\nfour 42",
    ),
    (
        "tar -xOf s.zip & rem types otra",
        0,
        "tar: …ncorrect passphrase…",
    ),
    (
        "certutil -user -p clave -importpfx antiguo.pfx",
        0,
        "My \"Personal\"\n…\"antiguo.example\" added to store.\nCertUtil: -importpfx command completed successfully.",
    ),
    (
        "certutil -user -store My antiguo.example",
        0,
        "…Key Container = {…Provider = Microsoft Software Key Storage Provider…Signature test passed…",
    ),
    ("certutil -user -key", 0, "…{…RSA…"),
    (
        "certutil -user -p otra -exportpfx antiguo.example out.pfx & certutil -p otra -dump out.pfx",
        0,
        "…-exportpfx command completed…CN=antiguo.example…Signature test passed…",
    ),
    (
        "certutil -user -p \"clave ñ\" -importpfx My moderno.pfx NoExport,NoRoot",
        0,
        "My \"Personal\"\n…\"claves.example\" added to store.\nCertUtil:…",
    ),
    (
        "certutil -user -p otra -exportpfx My claves.example no.pfx",
        1,
        "…Private key is NOT exportable\nSignature test passed\n…0x8009000b…",
    ),
    (
        "certutil -user -delstore My claves.example & certutil -user -delstore My antiguo.example & certutil -user -store My",
        0,
        "…Deleting Certificate…Deleting Certificate…My \"Personal\"\nCertUtil: -store command completed successfully.",
    ),
    ("certutil -store NoSuchStore", 1, "…0x80070002…"),
    (
        "certutil -enumstore",
        0,
        "LocalMachine\n  My \"Personal\"\n…",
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
    // Routes.
    (
        "route add 10.9.0.0 mask 255.255.0.0 10.0.2.2 metric 5",
        0,
        " OK!",
    ),
    (
        "route print 10.9.*",
        0,
        "…10.9.0.0      255.255.0.0         10.0.2.2       10.0.2.15     30…None…",
    ),
    (
        "route add 10.9.0.0/16 10.0.2.2",
        1,
        "The route addition failed: The object already exists.",
    ),
    (
        "route add 10.8.0.0/16 10.9.0.1",
        1,
        "The route addition failed: Either the interface index is wrong…",
    ),
    ("route -p add 10.8.0.0/16 10.0.2.3", 0, " OK!"),
    ("route change 10.8.0.0/16 10.0.2.2 metric 7", 0, " OK!"),
    (
        "route -4 print 10.8.0.0",
        0,
        "…10.0.2.2       10.0.2.15     32…Persistent Routes:…10.8.0.0      255.255.0.0         10.0.2.2       7",
    ),
    ("route -6 add 2001:db8::/32 fe80::2", 0, " OK!"),
    (
        "route -6 print 2001:*",
        0,
        "…2001:db8::/32            fe80::2…",
    ),
    ("route delete 2001:*", 0, " OK!"),
    (
        "route delete 10.9.0.0 & route delete 10.8.0.0 & route delete 10.8.0.0",
        1,
        " OK!\n OK!\nThe route deletion failed: Element not found.",
    ),
    // Without any way out, and with it again.
    (
        "route delete 0.0.0.0 & ping -n 1 -w 500 10.200.0.1 & route add 0.0.0.0 mask 0.0.0.0 10.0.2.2",
        0,
        " OK!…\n OK!",
    ),
    (
        "netstat -s -p icmp",
        0,
        "…Echo Replies              5           0\n  Echos                     0           5…",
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

fn run(line: &str, folder: &Path) -> Output {
    Command::new("cmd")
        .raw_arg(format!("/d /s /c \"{line}\""))
        .current_dir(folder)
        .stdin(Stdio::null())
        .output()
        .expect("no se pudo abrir cmd")
}

/// At the end of a line, what the user types when it asks for something.
const TYPES: &str = "rem types ";

/// Leaves it typed in the console, with its Enter.
fn type_text(text: &str) {
    const KEY: u16 = 1;
    let console = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("CONIN$")
        .expect("no hay consola");
    let units: Vec<u16> = text.encode_utf16().chain([13]).collect();
    let press = |is_down: bool, unit: u16| KeyEvent {
        kind: KEY,
        is_down: is_down as i32,
        count: 1,
        key: if unit == 13 { 13 } else { 0 },
        scan: 0,
        unit,
        state: 0,
    };
    let keys: Vec<KeyEvent> = units
        .iter()
        .flat_map(|&unit| [press(true, unit), press(false, unit)])
        .collect();
    let mut written = 0;
    // SAFETY: the size is that of the list, and the console stays open.
    let done = unsafe {
        let count = keys.len() as u32;
        WriteConsoleInputW(
            console.as_raw_handle() as usize,
            keys.as_ptr(),
            count,
            &mut written,
        )
    };
    assert!(done != 0, "no se pudo teclear");
}

/// At the end of a line, the user says no to what it asks. For `cmd` it is a comment.
const REFUSED: &str = "rem no";
static SAYS_YES: AtomicBool = AtomicBool::new(true);
static ASKED: AtomicU32 = AtomicU32::new(0);

/// Acts as the user when the roots are going to change.
fn answer() {
    const COMMAND: u32 = 0x111;
    const YES: usize = 6;
    const NO: usize = 7;
    let title: Vec<u16> = "Advertencia de seguridad\0".encode_utf16().collect();
    let mut last = 0;
    loop {
        // SAFETY: the title ends in a null.
        unsafe {
            let window = FindWindowW(ptr::null(), title.as_ptr());
            if window != 0 && window != last {
                ASKED.fetch_add(1, Relaxed);
                let choice = if SAYS_YES.load(Relaxed) { YES } else { NO };
                PostMessageW(window, COMMAND, choice, 0);
            }
            last = window;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// What Windows says of a signed program.
fn trust(path: &Path) -> u32 {
    /// `WINTRUST_ACTION_GENERIC_VERIFY_V2`.
    const GENERIC: [u8; 16] = [
        0x6B, 0xC5, 0xAA, 0x00, 0x44, 0xCD, 0xD0, 0x11, 0x8C, 0xC2, 0x00, 0xC0, 0x4F, 0xC2, 0x95,
        0xEE,
    ];
    const NO_WINDOW: u32 = 2;
    const OF_FILE: u32 = 1;
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let file = SignedFile {
        size: size_of::<SignedFile>() as u32,
        path: path.as_ptr(),
        handle: 0,
        subject: 0,
    };
    let mut data = Trust {
        size: size_of::<Trust>() as u32,
        window: NO_WINDOW,
        kind: OF_FILE,
        file: &file,
        ..Trust::default()
    };
    // SAFETY: the sizes are those of each thing, and the path ends in a null.
    unsafe { WinVerifyTrust(-1, &GENERIC, &mut data) }
}

/// Whoever trusts an authority trusts what it signs, until they stop doing it. How many are wrong.
fn signed_programs(folder: &Path) -> u32 {
    const UNTRUSTED_ROOT: u32 = 0x800B_0109;
    const DISTRUSTED: u32 = 0x800B_0111;
    const NAME: &str = "\"Pruebas, de mi-os\"";
    let mut wrong = 0;
    for (line, wanted) in [
        ("rem", UNTRUSTED_ROOT),
        ("certutil -user -addstore Root firmante.der", 0),
        (
            "certutil -user -addstore Disallowed firmante.der",
            DISTRUSTED,
        ),
        (&format!("certutil -user -delstore Disallowed {NAME}"), 0),
        (
            &format!("certutil -user -delstore Root {NAME}"),
            UNTRUSTED_ROOT,
        ),
        ("certutil -addstore Root firmante.der", 0),
        (&format!("certutil -delstore Root {NAME}"), UNTRUSTED_ROOT),
    ] {
        let output = run(line, folder);
        let given = trust(&folder.join("firmado.exe"));
        if given == wanted {
            println!("ok: signed program after {line}");
            continue;
        }
        wrong += 1;
        println!("WRONG: signed program after {line}\n  wanted {wanted:#x}, given {given:#x}");
        println!("  {}", String::from_utf8_lossy(&output.stdout));
    }
    wrong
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
    for (name, bytes) in [
        ("oem.txt", &b"a\xA4o\r\n"[..]),
        (
            "oem.bat",
            b"@chcp 850 >nul\r\n@set word=a\xA4o\r\n@chcp 65001 >nul\r\n@echo %word%\r\n",
        ),
        // Letters of one, two and four bytes.
        (
            "gb.bat",
            b"@chcp 54936 >nul\r\n@echo a\xD6\xD0\x81\x30\x8B\x32\x94\x39\xDA\x33>gb.txt\r\n\
              @for /f %%i in (gb.txt) do @set word=%%i\r\n@chcp 65001 >nul\r\n@echo %word%\r\n",
        ),
        // The second one is for the letters that each one draws.
        (
            "big5.bat",
            b"@chcp 950 >nul\r\n@set word=\xA4\xA4\xFA\x40\r\n@chcp 65001 >nul\r\n@echo %word%\r\n",
        ),
    ] {
        fs::write(folder.join(name), bytes).expect("no se pudo escribir");
    }
    for (name, bytes) in [
        (
            "raiz.der",
            &include_bytes!("../../certificados/raiz.der")[..],
        ),
        (
            "intermedio.der",
            include_bytes!("../../certificados/intermedio.der"),
        ),
        ("bueno.der", include_bytes!("../../certificados/bueno.der")),
        (
            "antiguo.pfx",
            include_bytes!("../../certificados/antiguo.pfx"),
        ),
        (
            "moderno.pfx",
            include_bytes!("../../certificados/moderno.pfx"),
        ),
        (
            "firmante.der",
            include_bytes!("../../certificados/firmante.der"),
        ),
        (
            "firmado.exe",
            include_bytes!("../../certificados/firmado.bin"),
        ),
    ] {
        fs::write(folder.join(name), bytes).expect("no se pudo escribir");
    }
    serve();
    std::thread::spawn(answer);
    let outside = match std::env::args().nth(1).as_deref() {
        Some("network") => OUTSIDE,
        _ => &[],
    };
    let mut wrong = 0;
    for (line, code, wanted) in LINES.iter().chain(outside) {
        SAYS_YES.store(!line.ends_with(REFUSED), Relaxed);
        if let Some((_, text)) = line.split_once(TYPES) {
            type_text(text);
        }
        let output = run(line, &folder);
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
    SAYS_YES.store(true, Relaxed);
    let asked = ASKED.load(Relaxed);
    if asked != 4 {
        wrong += 1;
        println!("WRONG: it asked {asked} times about the roots");
    }
    wrong += signed_programs(&folder);
    println!(
        "windows commands: {} lines, {wrong} wrong",
        LINES.len() + outside.len()
    );
    ExitCode::from((wrong > 0) as u8)
}
