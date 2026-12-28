//! Las DLL de Windows que en mi-os no están, y cuál tiene sus funciones. Lo usan el cargador
//! y el gestor, que tiene que saber qué le falta a una app.

/// Solo valen para los programas que dicen en su archivo qué funciones van a usar.
pub const STAND_INS: [(&str, &str); 14] = [
    ("dbghelp.dll", "kernel32.dll"),
    ("lz32.dll", "kernel32.dll"),
    ("mfplat.dll", "winmm.dll"),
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
