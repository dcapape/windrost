//! The Windows DLLs that windrost does not have, and which one has their functions. Used by the loader
//! and by `gestor`, the package manager, which has to know what an app is missing.

/// Only valid for programs that state in their file which functions they are going to use.
pub const STAND_INS: [(&str, &str); 44] = [
    ("avicap32.dll", "winmm.dll"),
    ("avifil32.dll", "winmm.dll"),
    ("cldapi.dll", "kernel32.dll"),
    ("cryptnet.dll", "crypt32.dll"),
    ("d3dcompiler_43.dll", "d3dcompiler_47.dll"),
    ("d3dcompiler_46.dll", "d3dcompiler_47.dll"),
    ("dbgeng.dll", "kernel32.dll"),
    ("dbghelp.dll", "kernel32.dll"),
    ("dcomp.dll", "dwmapi.dll"),
    ("dinput8.dll", "winmm.dll"),
    ("dxva2.dll", "winmm.dll"),
    ("esent.dll", "kernel32.dll"),
    ("fwpuclnt.dll", "kernel32.dll"),
    ("httpapi.dll", "kernel32.dll"),
    // A program that looks for it by itself, such as those of .NET, wants all of it, and knows how to do without.
    ("icu.dll", "icuconv.dll"),
    ("icuuc.dll", "icuconv.dll"),
    ("ktmw32.dll", "kernel32.dll"),
    ("lz32.dll", "kernel32.dll"),
    ("msacm32.dll", "winmm.dll"),
    ("mscms.dll", "gdi32.dll"),
    ("msdmo.dll", "kernel32.dll"),
    ("msvfw32.dll", "winmm.dll"),
    ("mswsock.dll", "ws2_32.dll"),
    ("nci.dll", "kernel32.dll"),
    ("ndfapi.dll", "kernel32.dll"),
    ("ninput.dll", "kernel32.dll"),
    ("oledlg.dll", "combase.dll"),
    ("opengl32.dll", "gdi32.dll"),
    ("rstrtmgr.dll", "kernel32.dll"),
    ("sas.dll", "kernel32.dll"),
    ("sensapi.dll", "iphlpapi.dll"),
    ("tbs.dll", "kernel32.dll"),
    ("traffic.dll", "iphlpapi.dll"),
    ("uiautomationcore.dll", "user32.dll"),
    ("urlmon.dll", "shell32.dll"),
    ("virtdisk.dll", "kernel32.dll"),
    ("wer.dll", "kernel32.dll"),
    ("winbio.dll", "kernel32.dll"),
    ("windowscodecs.dll", "oleaut32.dll"),
    ("wininet.dll", "shell32.dll"),
    ("winspool.drv", "gdi32.dll"),
    ("wintrust.dll", "crypt32.dll"),
    ("wtsapi32.dll", "kernel32.dll"),
    ("xmllite.dll", "kernel32.dll"),
];

/// The DLLs that are there but lack some function, and which one has it. It is valid for everyone.
pub const ELSEWHERE: [(&str, &str); 2] = [
    // The one of DXVK does not have those of the apps of the store.
    ("d3d11.dll", "dwmapi.dll"),
    // It only has those that `kernel32.dll` must not have.
    ("kernelbase.dll", "kernel32.dll"),
];
