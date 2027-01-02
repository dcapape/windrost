//! The programs of a higher level than all the others, which only the kernel opens, the first time that
//! someone needs them: the guardian of the private keys and of the authorities that the user trusts,
//! which `crypt32.dll` talks to; the one that asks whether a program can have more rights, and the
//! one that writes in the registry for those that cannot do it on their own, both for
//! `kernel32.dll`. The fourth one opens services and scheduled tasks, and the last one keeps the
//! accounts and checks their passwords.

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
/// The one for the accounts of this computer.
pub const ACCOUNTS: &str = r"protectedprefix\mi-os\accounts";
/// The place of that of the services in the list.
pub const MANAGER_INDEX: usize = 3;
/// And that of the accounts.
pub const ACCOUNTS_INDEX: usize = 4;

/// The one where `services.exe` asks the DNS servers for the confined programs. It is the only one
/// that they reach.
pub const NAMES: &str = r"protectedprefix\mi-os\names";

/// Each pipe, and the program that listens on it.
pub const SERVICES: [(&str, &str); 5] = [
    (PIPE, r"C:\Windows\System32\keeper.exe"),
    (CONSENT, r"C:\Windows\System32\consent.exe"),
    (REGISTRY, r"C:\Windows\System32\regserver.exe"),
    (MANAGER, r"C:\Windows\System32\services.exe"),
    (ACCOUNTS, r"C:\Windows\System32\lsass.exe"),
];

/// Whoever has it is the only one that writes in the registry. Only those of a high level, or they
/// would wait for a program that never lets go of it.
pub const REGISTRY_MUTEX: &str = "mi-os.registro";
/// What the events that tell of the changes in what all the users share start with. Whoever waits
/// first creates each one, and it is for all of them.
pub const REGISTRY_EVENTS: &str = "mi-os.registro.0.";

/// What `winlogon.exe` ends with if the desktop does not work and anyone can do everything anyway: the
/// kernel then goes on without it.
pub const WITHOUT_DESKTOP: u32 = 0xD0;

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
pub const FILES: [&str; 20] = [
    "config\\digests.txt",
    "keeper.exe",
    "consent.exe",
    "regserver.exe",
    "services.exe",
    "touchscreen.exe",
    "lsass.exe",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "ntdll.dll",
    "kernel32.dll",
    "kernelbase.dll",
    "msvcrt.dll",
    "ws2_32.dll",
    "crypt32.dll",
    "wintrust.dll",
    "user32.dll",
    "gdi32.dll",
    "comctl32.dll",
];

/// The driver of the touch screens. It is the only service that does what it does in the name of whoever is
/// at the computer.
pub const TOUCH_SCREENS: &str = r"C:\Windows\System32\touchscreen.exe";

/// The digests of the files that windrost brings, which `sfc` compares them with. One line each, with
/// the SHA-256 and the path.
pub const DIGESTS: &str = r"C:\Windows\System32\config\digests.txt";

/// Whether it is one of `FILES`.
pub fn is_kept(path: &str) -> bool {
    const START: usize = r"C:\Windows\System32\".len();
    let is_in = path.get(..START);
    is_in.is_some_and(|start| start.eq_ignore_ascii_case(r"C:\Windows\System32\"))
        && FILES
            .iter()
            .any(|file| file.eq_ignore_ascii_case(&path[START..]))
}

/// Whether a file that windrost brings belongs to whoever installs it, so that not even an
/// administrator changes it without taking it first. The others are of the user, or are updated by
/// a program.
pub fn is_protected(path: &str) -> bool {
    let is_in = |folder: &str| {
        let start = path.get(..folder.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(folder))
    };
    (is_in(r"C:\Windows\") || is_in(r"C:\Program Files\")) && !is_in(r"C:\Program Files\Gestor\")
}
