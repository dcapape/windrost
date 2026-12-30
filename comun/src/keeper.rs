//! The programs of a higher level than all the others, which only the kernel opens, the first time that
//! someone needs them: the guardian of the private keys and of the authorities that the user trusts,
//! which `crypt32.dll` talks to; the one that asks whether a program can have more rights, and the
//! one that writes in the registry for those that cannot do it on their own, both for
//! `kernel32.dll`.

/// What pipes that only the system can create start with. Windows has the same rule with
/// `ProtectedPrefix`.
pub const PREFIX: &str = r"protectedprefix\mi-os\";
/// The one that the guardian listens on.
pub const PIPE: &str = r"protectedprefix\mi-os\keeper";
/// The one for asking for more rights.
pub const CONSENT: &str = r"protectedprefix\mi-os\consent";
/// The one for writing in the part of the registry that belongs to the user.
pub const REGISTRY: &str = r"protectedprefix\mi-os\registry";

/// Each pipe, and the program that listens on it.
pub const SERVICES: [(&str, &str); 3] = [
    (PIPE, r"C:\Windows\System32\keeper.exe"),
    (CONSENT, r"C:\Windows\System32\consent.exe"),
    (REGISTRY, r"C:\Windows\System32\regserver.exe"),
];

/// Whoever has it is the only one that writes in the registry. Only those of a high level, or they
/// would wait for a program that never lets go of it.
pub const REGISTRY_MUTEX: &str = "mi-os.registro";

/// Where the guardian keeps everything, in the system disk and in lowercase. Nobody else can even
/// read it.
pub const FOLDER: &str = r"\windows\keeper";
/// Where they are, and the files that they are made of: if someone else could change them, they
/// would do what that one wanted.
pub const SYSTEM: &str = r"\windows\system32";
pub const FILES: [&str; 12] = [
    "keeper.exe",
    "consent.exe",
    "regserver.exe",
    "ntdll.dll",
    "kernel32.dll",
    "msvcrt.dll",
    "ws2_32.dll",
    "crypt32.dll",
    "wintrust.dll",
    "user32.dll",
    "gdi32.dll",
    "comctl32.dll",
];
