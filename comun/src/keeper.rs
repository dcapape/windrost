//! The programs of a higher level than all the others, which only the kernel opens, the first time that
//! someone needs them: the guardian of the private keys and of the authorities that the user trusts,
//! which `crypt32.dll` talks to; the one that asks whether a program can have more rights, and the
//! one that writes in the registry for those that cannot do it on their own, both for
//! `kernel32.dll`. The last one opens services and scheduled tasks.

/// What pipes that only the system can create start with. Windows has the same rule with
/// `ProtectedPrefix`.
pub const PREFIX: &str = r"protectedprefix\mi-os\";
/// The one that the guardian listens on.
pub const PIPE: &str = r"protectedprefix\mi-os\keeper";
/// The one for asking for more rights.
pub const CONSENT: &str = r"protectedprefix\mi-os\consent";
/// The one for writing in the part of the registry that belongs to the user.
pub const REGISTRY: &str = r"protectedprefix\mi-os\registry";
/// The one for the services and the scheduled tasks.
pub const MANAGER: &str = r"protectedprefix\mi-os\services";
/// Its place in the list.
pub const MANAGER_INDEX: usize = 3;

/// Each pipe, and the program that listens on it.
pub const SERVICES: [(&str, &str); 4] = [
    (PIPE, r"C:\Windows\System32\keeper.exe"),
    (CONSENT, r"C:\Windows\System32\consent.exe"),
    (REGISTRY, r"C:\Windows\System32\regserver.exe"),
    (MANAGER, r"C:\Windows\System32\services.exe"),
];

/// Whoever has it is the only one that writes in the registry. Only those of a high level, or they
/// would wait for a program that never lets go of it.
pub const REGISTRY_MUTEX: &str = "mi-os.registro";

/// What the libraries of the system share among all the programs: the global atoms, with their turn,
/// the turn of the cookies and the counters of the shell. The first one that needs them creates
/// them, and it may be one of a higher level than the next.
pub const ATOMS: &str = "MiosGlobalAtoms";
pub const ATOMS_MUTEX: &str = "MiosGlobalAtomsTurn";
pub const COOKIES_MUTEX: &str = "MiosSavedCookies";
pub const COUNTERS: &str = "SHGlobalCounters";
pub const SHARED: [&str; 4] = [ATOMS, ATOMS_MUTEX, COOKIES_MUTEX, COUNTERS];

/// Where the guardian keeps everything, in the system disk and in lowercase. Nobody else can even
/// read it.
pub const FOLDER: &str = r"\windows\keeper";
/// Where they are, and the files that they are made of: if someone else could change them, they
/// would do what that one wanted.
pub const SYSTEM: &str = r"\windows\system32";
pub const FILES: [&str; 13] = [
    "keeper.exe",
    "consent.exe",
    "regserver.exe",
    "services.exe",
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
