//! The guardian of the private keys and of the authorities that the user trusts: a program of a
//! higher level than the others, which only the kernel opens. `crypt32.dll` talks to it.

/// As the kernel opens it, the first time someone needs it.
pub const PROGRAM: &str = r"C:\Windows\System32\keeper.exe";
/// What pipes that only the system can create start with. Windows has the same rule with
/// `ProtectedPrefix`.
pub const PREFIX: &str = r"protectedprefix\mi-os\";
/// The one it listens on.
pub const PIPE: &str = r"protectedprefix\mi-os\keeper";
/// Where it keeps everything, in the system disk and in lowercase. Nobody else can even read it.
pub const FOLDER: &str = r"\windows\keeper";
/// Where it is, and the files that it is made of: if someone else could change them, it would do
/// what they wanted.
pub const SYSTEM: &str = r"\windows\system32";
pub const FILES: [&str; 9] = [
    "keeper.exe",
    "ntdll.dll",
    "kernel32.dll",
    "msvcrt.dll",
    "ws2_32.dll",
    "crypt32.dll",
    "user32.dll",
    "gdi32.dll",
    "comctl32.dll",
];
