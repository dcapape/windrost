//! The Windows DLLs that mi-os does not have, and which one has their functions. Used by the loader
//! and by `gestor`, the package manager, which has to know what an app is missing.

/// Only valid for programs that state in their file which functions they are going to use.
pub const STAND_INS: [(&str, &str); 17] = [
    ("dbghelp.dll", "kernel32.dll"),
    ("dxva2.dll", "winmm.dll"),
    ("lz32.dll", "kernel32.dll"),
    ("mf.dll", "winmm.dll"),
    ("mfplat.dll", "winmm.dll"),
    ("mfreadwrite.dll", "winmm.dll"),
    ("mscms.dll", "gdi32.dll"),
    ("mswsock.dll", "ws2_32.dll"),
    ("opengl32.dll", "gdi32.dll"),
    ("sensapi.dll", "iphlpapi.dll"),
    ("uiautomationcore.dll", "user32.dll"),
    ("urlmon.dll", "shell32.dll"),
    ("wininet.dll", "shell32.dll"),
    ("winspool.drv", "gdi32.dll"),
    ("wintrust.dll", "crypt32.dll"),
    ("wlanapi.dll", "iphlpapi.dll"),
    ("wtsapi32.dll", "kernel32.dll"),
];
