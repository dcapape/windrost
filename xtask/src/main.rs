//! Project tasks: `cargo xtask <build|run|test>`.

extern crate alloc;

mod adapter;
mod apps;
mod benchmark;
#[cfg_attr(not(windows), path = "no_clipboard.rs")]
mod clipboard;
mod components;
mod digest;
mod disk;
mod drivers;
mod folder;
mod foreign;
// The same conversion the manager does.
mod air;
#[path = "../../usuario/gestor/src/icons.rs"]
mod icons;
mod images;
mod iso;
#[cfg(windows)]
mod keyboards;
#[cfg(windows)]
mod languages;
#[path = "../../usuario/gestor/src/link.rs"]
mod link;
#[cfg(windows)]
mod nations;
mod radio;
mod regional;
mod shared;
#[path = "../../usuario/gestor/src/shortcut.rs"]
#[allow(dead_code)]
mod shortcut;
mod signing;
mod sound;
mod stick;
mod survey;
mod vbox;
#[cfg(windows)]
mod zones;

use components::Graphics;
use comun::keeper;
use images::Image;
use link::START_MENU;
use radio::Radio;
#[cfg(windows)]
use std::collections::HashSet;
use std::error::Error;
use std::fs;
use std::io::{BufRead, BufReader};
use std::net::UdpSocket;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use vbox::{Firmware, Part, Storage, Vm};

type Result<T = ()> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

const WINDOWS: &str = "x86_64-pc-windows-gnu";
/// The DLLs and the programs that only use them.
const PACKAGES: [&str; 74] = [
    // Those of `WIFI_DRIVERS`.
    "atheros_wifi",
    "broadcom_wifi",
    "intel_wifi",
    "marvell_wifi",
    "mediatek_wifi",
    "mediatekold_wifi",
    "mt7601_wifi",
    "qualcomm_wifi",
    "qualcommax_wifi",
    "ralink_wifi",
    "realtek_wifi",
    "realtekax_wifi",
    "wifi_test_driver",
    "edu_driver",
    "amd_microphone",
    "microphone_driver",
    "sd_host",
    "usb_camera",
    "message_driver",
    "kmdf",
    "kmdf_driver",
    "ndis",
    "ndis_driver",
    "usbd",
    "usb_driver",
    "usb_framework_driver",
    "test_driver",
    "ntdll",
    "kernel32",
    "kernelbase",
    "msvcrt",
    "msvcp140",
    "gdi32",
    "msimg32",
    "user32",
    "codepages",
    "comctl32",
    "msftedit",
    "ws2_32",
    "wsock32",
    "wldap32",
    "combase",
    "rpcrt4",
    "oleaut32",
    "oleacc",
    "usp10",
    "icuconv",
    "odbc32",
    "iphlpapi",
    "crypt32",
    "secur32",
    "shell32",
    "comdlg32",
    "version",
    "imm32",
    "input",
    "dwmapi",
    "uxtheme",
    "dwrite",
    "d2d1",
    "d3dcompiler",
    "gdiplus",
    "winmm",
    "dsound",
    "xaudio2",
    "mmdevapi",
    "d3d12",
    "dxgi",
    "vulkan-1",
    "programas",
    "gestor",
    "shutdown",
    "tzutil",
    "consola",
];
/// Those of the wifi cards, of `wifi/drivers`. They are all in the disk, and only that of the card that
/// there is gets loaded.
const WIFI_DRIVERS: [&str; 12] = [
    "atheros_wifi",
    "broadcom_wifi",
    "intel_wifi",
    "marvell_wifi",
    "mediatek_wifi",
    "mediatekold_wifi",
    "mt7601_wifi",
    "qualcomm_wifi",
    "qualcommax_wifi",
    "ralink_wifi",
    "realtek_wifi",
    "realtekax_wifi",
];
/// Where `kernel32` looks for the drivers that come with the system.
const BUILT_IN_DRIVERS: &str = r"C:\Windows\System32\DriverStore\InBox";

/// Ordinary Rust programs, linked as on any Windows. Some need
/// `dlltool`, because of the DLLs whose import library Rust does not ship.
const EXAMPLES: &str = "ejemplos";
/// Also ordinary, and needs the same.
const SCP: &str = "scp";
/// Also ordinary: the Windows commands, such as `dir` or `tasklist`, and `cmd.exe`.
const ORDERS: &str = "ordenes";
/// The one that knows the passwords of the wifi networks.
const WIFI_SERVICE: &str = "wlansvc";
/// The one that shares files with other computers.
const SHARING: &str = "lanman";
/// The rest of the Windows commands: those of files, text and system (`utiles.exe`), those of the
/// network (`redes.exe`), `rundll32.exe`, `regsvr32.exe` and the guardian of the keys
/// (`keeper.exe`) and the one that writes in the registry for the programs (`regserver.exe`).
const TOOLS: &str = "utiles";
/// The one that asks the user whether a program can have more rights.
const CONTROL: &str = "uac";
/// The one that opens the services and the scheduled tasks.
const SERVICES: &str = "services";
/// `curl.exe`, `tar.exe`, the `find.exe` of DOS and the Unix commands that are ours (`awk`, `gzip`
/// or `less`).
const OTHER_TOOLS: [&str; 4] = ["curl", "tar-mios", "ntfind", "unix"];
/// And the registry editor, which on Windows is not in `System32`.
const EDITOR: &str = "regedit";
/// The permissions of a file, which its properties open.
const PERMISSIONS: &str = "permissions";
/// The rules of the firewall.
const FIREWALL: &str = "firewall";
/// The fonts, one by one.
const FONT_VIEWER: &str = "fontview";
/// The keyboard on the screen.
const SCREEN_KEYBOARD: &str = "osk";
/// The driver of the touch screens, which is outside the kernel. It also needs `dlltool`.
const TOUCH_SCREENS: &str = "touchscreen";
/// The windows of the services, the tasks, the events and the Device Manager, which `services.msc`,
/// `taskschd.msc`, `eventvwr.msc`, `devmgmt.msc` and `lusrmgr.msc` open.
const CONSOLE: &str = "mmc";
/// What keeps the apps up to date: its service and its window.
const UPDATE: &str = "windrost-update";
/// The folders window, which is with it.
const EXPLORER: &str = "explorer";
/// What pictures are opened with.
const VIEWER: &str = "viewer";
/// What `.wav` files are opened with.
const PLAYER: &str = "player";
/// What the cameras see.
const CAMERA: &str = "camera";
/// One to find out whether the sound is heard.
const SAMPLE: &str = r"C:\Users\usuario\Music\Prueba de sonido.wav";
/// And the one that installs the `.msi` packages, which also needs `dlltool`.
const INSTALLER: &str = "msiexec";
/// What it is made of, which the packages and other programs also use. With its version, as there is a
/// library from others with the same name.
const INSTALLER_LIBRARY: &str = concat!("msi@", env!("CARGO_PKG_VERSION"));
/// What `secur32.dll` loads to sign in with NTLM and Kerberos: a DLL, but with the standard library.
const SIGN_IN: &str = "sspi_rs";
/// The objects of the scheduled tasks, for the programs. With the standard library.
const TASK_OBJECTS: &str = "taskschd";
/// And those that they had before Windows Vista.
const OLD_TASK_OBJECTS: &str = "mstask";
/// Which files are of the system.
const PROTECTED: &str = "sfc";
/// The services of the remote procedure calls, which `svchost.exe` runs.
const REMOTE_CALLS: &str = "rpcss";
/// The page with the permissions of what each program keeps.
const PERMISSIONS_PAGE: &str = "aclui";
/// The event log, for the programs. With the standard library.
const EVENT_LOG: &str = "wevtapi";
/// What the events of the traces have inside. With the standard library.
const TRACE_SCHEMAS: &str = "tdh";
/// Opening `.cab` files, like `msiexec`.
const CABINETS: &str = "cabinet";
/// The service that is a DLL, for the tests.
const DLL_SERVICE: &str = "dll_service";
/// The program that adds a page to the properties, for the tests.
const PAGE_HANDLER: &str = "page_handler";
/// Media Foundation, and what decodes for it. Also with the standard library.
const VIDEO: [&str; 2] = ["mfplat", "mfcodecs"];
const WINDOWS_FOLDER: &str = r"C:\Windows";
const SYSTEM: &str = r"C:\Windows\System32";
/// The test programs, and the one given to `run`.
const TESTS: &str = r"C:\Pruebas";
/// The drivers that are downloaded when there is a device for them.
const OWN_DRIVERS: [&str; 3] = ["amd_microphone", "sd_host", "usb_camera"];
const D3D12: &str = "d3d12.dll";
const PROGRAM_FILES: &str = r"C:\Program Files";
/// The folder of Rustyard, with what it installs. It belongs to the user, like the one of its
/// shortcuts.
const RUSTYARD: &str = r"C:\Users\usuario\AppData\Local\rustyard";
const RUSTYARD_MENU: &str =
    r"C:\Users\usuario\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Rustyard Apps";
const MANAGER: &str = r"C:\Windows\System32\gestor.exe";
/// Name and destination folder.
const PROGRAMS: [(&str, &str); 246] = [
    ("consola.exe", SYSTEM),
    ("ntdll.dll", SYSTEM),
    ("kernel32.dll", SYSTEM),
    ("kernelbase.dll", SYSTEM),
    ("msvcrt.dll", SYSTEM),
    ("msvcp140.dll", SYSTEM),
    ("ws2_32.dll", SYSTEM),
    ("gdi32.dll", SYSTEM),
    ("msimg32.dll", SYSTEM),
    ("user32.dll", SYSTEM),
    ("codepages.dll", SYSTEM),
    ("comctl32.dll", SYSTEM),
    ("comdlg32.dll", SYSTEM),
    ("msftedit.dll", SYSTEM),
    ("combase.dll", SYSTEM),
    ("oleaut32.dll", SYSTEM),
    ("cabinet.dll", SYSTEM),
    ("icuconv.dll", SYSTEM),
    ("odbc32.dll", SYSTEM),
    ("iphlpapi.dll", SYSTEM),
    ("crypt32.dll", SYSTEM),
    ("secur32.dll", SYSTEM),
    ("sspi_rs.dll", SYSTEM),
    ("mfplat.dll", SYSTEM),
    ("taskschd.dll", SYSTEM),
    ("mstask.dll", SYSTEM),
    ("sfc.dll", SYSTEM),
    ("rpcss.dll", SYSTEM),
    ("aclui.dll", SYSTEM),
    ("wevtapi.dll", SYSTEM),
    ("tdh.dll", SYSTEM),
    ("mfcodecs.dll", SYSTEM),
    ("shell32.dll", SYSTEM),
    ("version.dll", SYSTEM),
    ("imm32.dll", SYSTEM),
    ("input.dll", SYSTEM),
    ("dwmapi.dll", SYSTEM),
    ("uxtheme.dll", SYSTEM),
    ("dwrite.dll", SYSTEM),
    ("d2d1.dll", SYSTEM),
    ("d3dcompiler_47.dll", SYSTEM),
    ("gdiplus.dll", SYSTEM),
    ("winmm.dll", SYSTEM),
    ("wsock32.dll", SYSTEM),
    ("wldap32.dll", SYSTEM),
    ("rpcrt4.dll", SYSTEM),
    ("oleacc.dll", SYSTEM),
    ("usp10.dll", SYSTEM),
    ("dsound.dll", SYSTEM),
    ("xaudio2_9.dll", SYSTEM),
    ("mmdevapi.dll", SYSTEM),
    (D3D12, SYSTEM),
    ("minimo.exe", TESTS),
    ("compartida.exe", TESTS),
    ("hola-nt.exe", TESTS),
    ("hola.exe", TESTS),
    ("pruebas.exe", TESTS),
    ("nativas.exe", TESTS),
    ("excepciones.exe", TESTS),
    ("com.exe", TESTS),
    ("hilos.exe", TESTS),
    ("biblioteca.exe", TESTS),
    ("rust.exe", TESTS),
    ("red.exe", TESTS),
    ("gestor.exe", SYSTEM),
    ("lanzador.exe", SYSTEM),
    ("scp.exe", SYSTEM),
    ("shutdown.exe", SYSTEM),
    ("ordenes.exe", SYSTEM),
    ("cmd.exe", SYSTEM),
    ("reg.exe", SYSTEM),
    ("w32tm.exe", SYSTEM),
    ("smss.exe", SYSTEM),
    ("csrss.exe", SYSTEM),
    ("wininit.exe", SYSTEM),
    ("netsh.exe", SYSTEM),
    ("wlansvc.exe", SYSTEM),
    ("lanman.exe", SYSTEM),
    ("lsass.exe", SYSTEM),
    ("winlogon.exe", SYSTEM),
    ("ipconfig.exe", SYSTEM),
    ("regedit.exe", WINDOWS_FOLDER),
    ("firewall.exe", SYSTEM),
    ("permissions.exe", SYSTEM),
    ("fontview.exe", SYSTEM),
    ("osk.exe", SYSTEM),
    ("touchscreen.exe", SYSTEM),
    ("mmc.exe", SYSTEM),
    ("drvinst.exe", SYSTEM),
    ("windrost-update.exe", SYSTEM),
    ("explorer.exe", WINDOWS_FOLDER),
    ("player.exe", SYSTEM),
    ("viewer.exe", SYSTEM),
    ("camera.exe", SYSTEM),
    ("msi.dll", SYSTEM),
    ("msiexec.exe", SYSTEM),
    ("procesos.exe", TESTS),
    ("esfuerzo.exe", TESTS),
    ("paginacion.exe", TESTS),
    ("monitor.exe", TESTS),
    ("teclado.exe", TESTS),
    ("touch.exe", TESTS),
    ("dibujo.exe", TESTS),
    ("ventanas.exe", TESTS),
    ("huge_window.exe", TESTS),
    ("letras.exe", TESTS),
    ("directwrite.exe", TESTS),
    ("direct2d.exe", TESTS),
    ("gdiplus.exe", TESTS),
    ("moderno.exe", TESTS),
    ("operaciones.exe", TESTS),
    ("controles.exe", TESTS),
    ("comunes.exe", TESTS),
    ("piezas.exe", TESTS),
    ("enriquecido.exe", TESTS),
    ("cuadros.exe", TESTS),
    ("puertos.exe", TESTS),
    ("sockets.exe", TESTS),
    ("libuv.exe", TESTS),
    ("certificados.exe", TESTS),
    ("sign_in.exe", TESTS),
    ("explorador.exe", TESTS),
    ("ajustes.exe", TESTS),
    ("settings_display.exe", TESTS),
    ("settings_network.exe", TESTS),
    ("settings_keyboard.exe", TESTS),
    ("settings_mouse.exe", TESTS),
    ("settings_manager.exe", TESTS),
    ("settings_memory.exe", TESTS),
    ("settings_language.exe", TESTS),
    ("settings_taskbar.exe", TESTS),
    ("screen_capture.exe", TESTS),
    ("settings_personalization.exe", TESTS),
    ("clock_after_pause.exe", TESTS),
    ("virtualbox.exe", TESTS),
    ("shared_folders.exe", TESTS),
    ("survey.exe", survey::PLACE),
    ("usb_eject.exe", TESTS),
    ("device_notices.exe", TESTS),
    ("file_cache.exe", TESTS),
    ("usb_format.exe", TESTS),
    ("usb_unix.exe", TESTS),
    ("drag_between.exe", TESTS),
    ("settings_sound.exe", TESTS),
    ("settings_tree.exe", TESTS),
    ("direct3d.exe", TESTS),
    ("direct3d12.exe", TESTS),
    ("sound.exe", TESTS),
    ("video.exe", TESTS),
    ("vulkan.exe", TESTS),
    ("opengl.exe", TESTS),
    ("apagado.exe", TESTS),
    ("extras.exe", TESTS),
    ("registro.exe", TESTS),
    ("cortafuegos.exe", TESTS),
    ("fuentes.exe", TESTS),
    ("image_viewer.exe", TESTS),
    ("paquetes.exe", TESTS),
    ("msi_library.exe", TESTS),
    ("msi_action.dll", TESTS),
    ("permisos.exe", TESTS),
    ("nombres.exe", TESTS),
    ("interprete.exe", TESTS),
    ("lotes.exe", TESTS),
    ("sueltas.exe", TESTS),
    ("completas.exe", TESTS),
    ("tipos.exe", TESTS),
    ("msvcp.exe", TESTS),
    ("avx.exe", TESTS),
    ("trabajos.exe", TESTS),
    ("confinado.exe", TESTS),
    ("revocacion.exe", TESTS),
    ("vigilancia.exe", TESTS),
    ("tzutil.exe", SYSTEM),
    ("zona.exe", TESTS),
    ("old_disk.exe", TESTS),
    ("folder_dates.exe", TESTS),
    ("hora.exe", TESTS),
    ("languages.exe", TESTS),
    ("notification-area.exe", TESTS),
    ("tuberias.exe", TESTS),
    ("tuberias_asincronas.exe", TESTS),
    ("tuberias_tokio.exe", TESTS),
    ("system_dlls.exe", TESTS),
    ("signed_messages.exe", TESTS),
    ("saved_keys.exe", TESTS),
    ("account_control.exe", TESTS),
    ("file_permissions.exe", TESTS),
    ("file_deletion.exe", TESTS),
    ("file_moving.exe", TESTS),
    ("audit.exe", TESTS),
    ("object_permissions.exe", TESTS),
    ("tab_key.exe", TESTS),
    ("dll_service.dll", TESTS),
    ("page_handler.dll", TESTS),
    ("property_pages.exe", TESTS),
    ("test_driver.dll", TESTS),
    ("edu_driver.dll", TESTS),
    ("microphone_driver.dll", TESTS),
    ("microphone_test.exe", TESTS),
    ("camera_test.exe", TESTS),
    ("packages.exe", TESTS),
    ("sd_card.exe", TESTS),
    ("edu.exe", TESTS),
    ("message_driver.dll", TESTS),
    ("kmdf_driver.dll", TESTS),
    ("framework.exe", TESTS),
    ("ndis_driver.dll", TESTS),
    ("miniport.exe", TESTS),
    ("usb_driver.dll", TESTS),
    ("usb_framework_driver.dll", TESTS),
    ("usb_drivers.exe", TESTS),
    ("drivers.exe", TESTS),
    ("wifi_test_driver.dll", TESTS),
    ("wifi_drivers.exe", TESTS),
    ("event_log.exe", TESTS),
    ("event_schemas.exe", TESTS),
    ("scheduled_tasks.exe", TESTS),
    ("session.exe", TESTS),
    ("composition.exe", TESTS),
    ("local_accounts.exe", TESTS),
    ("session_processes.exe", TESTS),
    ("old_tasks.exe", TESTS),
    ("service_control.exe", TESTS),
    ("remote_calls.exe", TESTS),
    ("devices.exe", TESTS),
    ("direct.exe", TESTS),
    ("network_settings.exe", TESTS),
    ("bluetooth.exe", TESTS),
    ("wifi.exe", TESTS),
    ("settings_bluetooth.exe", TESTS),
    ("settings_wifi.exe", TESTS),
    ("utiles.exe", SYSTEM),
    ("redes.exe", SYSTEM),
    ("rundll32.exe", SYSTEM),
    ("regsvr32.exe", SYSTEM),
    ("keeper.exe", SYSTEM),
    ("regserver.exe", SYSTEM),
    ("services.exe", SYSTEM),
    ("svchost.exe", SYSTEM),
    ("consent.exe", SYSTEM),
    ("UserAccountControlSettings.exe", SYSTEM),
    ("curl.exe", SYSTEM),
    ("tar.exe", SYSTEM),
    ("windows_commands.exe", TESTS),
    ("network_folders.exe", TESTS),
];
/// Other names of `shutdown.exe`, which looks at which name it was called by.
const POWER: &str = "shutdown.exe";
const POWER_NAMES: [&str; 3] = ["halt.exe", "poweroff.exe", "reboot.exe"];
/// windrost's `vulkan-1.dll`. Rust does not allow a hyphen in a library name.
const VULKAN_LIBRARY: (&str, &str) = ("vulkan_1.dll", "vulkan-1.dll");
/// The commands of `ordenes.exe`. They are called as on Windows, except `autoria`, `clear` and
/// `limpiar`.
/// `mkdir` and `rmdir`, which coreutils provides, are missing; inside `cmd` they are the Windows
/// ones.
const ORDER_NAMES: [&str; 23] = [
    "autoria", "clear", "cls", "copy", "del", "dir", "erase", "limpiar", "md", "move", "notepad",
    "rd", "ren", "rename", "runas", "sudo", "taskkill", "tasklist", "taskmgr", "type", "ver",
    "where", "winget",
];

/// The commands of `utiles.exe` and those of `redes.exe`.
const TOOL_NAMES: [&str; 26] = [
    "attrib",
    "auditpol",
    "certutil",
    "chcp",
    "choice",
    "clip",
    "eventcreate",
    "fc",
    "findstr",
    "forfiles",
    "format",
    "help",
    "icacls",
    "net",
    "pnputil",
    "robocopy",
    "sc",
    "schtasks",
    "secedit",
    "setx",
    "sfc",
    "systeminfo",
    "takeown",
    "tree",
    "wevtutil",
    "xcopy",
];
const NETWORK_NAMES: [&str; 6] = ["arp", "netstat", "nslookup", "ping", "route", "tracert"];
/// Those of `utiles.exe` that mean something else on Unix, which coreutils provides. They are where
/// only `cmd` looks (see `usuario/ordenes/src/cmd/launch.rs`), and so is `ntfind.exe`, which there
/// is called `find.exe`.
const ONLY_CMD: &str = r"C:\Windows\System32\cmd-only";
const ONLY_CMD_NAMES: [&str; 2] = ["sort", "timeout"];

/// The coreutils commands and the third-party programs. It is one of the last folders in the `PATH`:
/// if the manager installs another version, its own takes precedence.
const UNIX: &str = r"C:\Windows\Unix";
/// The test that carries them: the others do not need them, and they are 17 MB for each disk.
const WITH_COREUTILS: &str = "coreutils";
/// With the font pack.
const FONTS: &str = "fonts";
const FONT_FAMILIES: &str = r#"familias: 33 ["Abril Fatface", "Alegreya Sans", "Arial", "Arimo", "Atkinson Hyperlegible", "Bebas Neue", "Caladea", "Calibri", "Cambria", "Carlito", "Comic Neue", "Courier New", "Courier Prime", "Cousine", "Crimson Text", "Gelasio", "Gentium Plus", "Georgia", "IBM Plex Mono", "IM FELL English", "Lobster", "Noto Sans Symbols", "Noto Sans Symbols 2", "Patrick Hand", "Press Start 2P", "Segoe Fluent Icons", "Segoe MDL2 Assets", "Segoe UI", "Selawik", "Times New Roman", "Tinos", "UnifrakturMaguntia", "VT323"]"#;
/// The one that has `bash`, `git` and our own Unix commands.
const WITH_BASH: &str = "bash";
/// The DLLs that draw in 3D, with a folder for the licence of each one. It is also in the `PATH`.
const GRAPHICS: &str = r"C:\Windows\Graphics";

/// What the kernel opens at startup if it is installed and nothing else is asked for.
const SHELL: &str = r"C:\Program Files\Gestor\brush\brush.exe";
/// Where `gestor` installs.
const GESTOR: &str = r"C:\Program Files\Gestor";
/// Test in which an own program takes brush's place.
const STARTUP: &str = "startup";
/// The folders of a disk from another version are moved, and what is no longer brought is deleted.
const OLD_DISK: &str = "old-disk";
/// Test in which it starts with the desktop.
const DESKTOP: &str = "desktop";
/// The one with the settings window, which is not in the others either.
const SETTINGS: &str = "settings";
/// The time is set by hand and by asking for it.
const TIME_SYNC: &str = "time-sync";
/// The time is set when it starts, which is only done with nothing else to run.
const TIME_STARTUP: &str = "time-startup";
/// The network pages of the settings.
const SETTINGS_NETWORK: &str = "settings-network";
/// The tree of the settings, with the mouse.
const SETTINGS_TREE: &str = "settings-tree";
/// The settings as an app of `gestor`, and without it.
const SETTINGS_MANAGER: &str = "settings-manager";
const SETTINGS_BLUETOOTH: &str = "settings-bluetooth";
/// And that of wifi, with the made-up card.
const SETTINGS_WIFI: &str = "settings-wifi";
const SETTINGS_SOUND: &str = "settings-sound";
const SETTINGS_DISPLAY: &str = "settings-display";
const SETTINGS_KEYBOARD: &str = "settings-keyboard";
const SETTINGS_MOUSE: &str = "settings-mouse";
const SETTINGS_MEMORY: &str = "settings-memory";
const SETTINGS_LANGUAGE: &str = "settings-language";
const TASKBAR_KEYBOARD: &str = "taskbar-keyboard";
/// The icon of Bluetooth in the taskbar.
const TASKBAR_BLUETOOTH: &str = "taskbar-bluetooth";
const SETTINGS_TASKBAR: &str = "settings-taskbar";
const SETTINGS_PERSONALIZATION: &str = "settings-personalization";
const VOLUME_SLIDER: &str = "volume-slider";
const SCREEN_CAPTURE: &str = "screen-capture";
const SCREEN_CAPTURE_LARGE: &str = "screen-capture-large";
/// And so is using the address that has been chosen for the card.
const NETWORK_STARTUP: &str = "network-startup";
/// Where it finds who says it, which is typed.
const TIME_STARTUP_PORT: u16 = 41_231;
/// Opened from the Start menu.
const DESKTOP_SETTINGS: &str = "desktop-settings";
/// Who comes in, with the desktop of each one.
const SIGN_IN_SCREEN: &str = "sign-in-screen";
/// What stays and what goes when one leaves and another one comes in.
const SIGN_OUT: &str = "sign-out";
const SIGN_IN_RESTART: &str = "sign-in-restart";
/// What `smss.exe`, `csrss.exe`, `wininit.exe` and `lsass.exe` do, also when restarting.
const SESSION_PROCESSES: &str = "session-processes";
/// Ctrl+Alt+Del and what its screen offers.
const ATTENTION: &str = "attention";
const ACCOUNTS_UPGRADE: &str = "accounts-upgrade";
const TASKBAR: &str = "taskbar";
/// The icons of other programs in the taskbar, and the Recycle Bin of the desktop.
const TRAY: &str = "notification-area";
const DESKTOP_BIN: &str = "desktop-bin";
const DESKTOP_DRAG: &str = "desktop-drag";
/// Kernel line indicating that the programs have finished.
const PROGRAMS_DONE: &str = "[ok] programas completados";
/// Tests in which the power is cut while writing: on the disk, where furthermore
/// many more cuts are simulated, and in the registry.
const POWER_CUTS: [&str; 2] = ["power-cuts", "power-cuts-registry"];
/// How many times.
const CUTS: u64 = 5;
/// Instead of a command line: runs `COMPARED`.
const COMPARE: &str = "compare";
/// The other one that connects with this Windows. Its program only runs in windrost.
const WATCHING: &str = "watching";
/// What is compared with Windows, of the functions that complete several DLLs. Kept apart from
/// `COMPARED` so it can be tried on its own.
const COMPLETED: &str = "completed";
const COMPLETED_LINE: &str = "completas.exe compare <server>";
/// The registry test. It only runs in windrost, and is compared with `REGISTRY_OUTPUT`.
const REGISTRY: &str = "registry";
/// What Windows used to answer. It is no longer asked: testing the real registry can
/// break it, and one of those tests coincided with a blue screen.
const REGISTRY_OUTPUT: &str = include_str!("registro.txt");
/// The C++ library: `msvcp140.dll` and the exceptions with compact tables. Compared with what Windows
/// answered to `msvcp.exe`.
const CPP_LIBRARY: &str = "cpp-library";
const CPP_LIBRARY_OUTPUT: &str = include_str!("msvcp.txt");
/// The `oleaut32.dll` one. Compared with what Windows answered to `tipos.exe all`, with the
/// numbers in US English.
const TYPES: &str = "types";
const TYPES_OUTPUT: &str = include_str!("tipos.txt");
/// The jobs (`CreateJobObject`), compared with what Windows answered.
const JOBS: &str = "jobs";
const JOBS_OUTPUT: &str = include_str!("trabajos.txt");
/// What the programs with fewer rights can and cannot do.
const CONFINED: &str = "confined";
const CONFINED_OUTPUT: &str = include_str!("confinado.txt");
/// Certificates that have been withdrawn and signed programs.
const REVOKED: &str = "revoked";
const REVOKED_OUTPUT: &str = include_str!("revocacion.txt");
/// `ITextDocument`, compared with what Windows answered.
const MODEL: &str = "model";
const MODEL_OUTPUT: &str = include_str!("modelo.txt");
/// What the second version of the text interfaces adds.
const MODEL_2_OUTPUT: &str = include_str!("modelo2.txt");
/// The windowless control, also compared with Windows.
const SERVICES_OUTPUT: &str = include_str!("servicios.txt");
/// Direct2D, compared with what Windows answered: first the counts and then the colours.
const DIRECT2D: &str = "direct2d";
const DIRECT2D_OUTPUT: &str = include_str!("direct2d.txt");
const DIRECT2D_CONTEXTS: &str = include_str!("direct2d-contextos.txt");
const DIRECT2D_EFFECTS: &str = include_str!("direct2d-dibujos.txt");
const DIRECT2D_SVG: &str = include_str!("direct2d-svg.txt");

/// That of `direct2d.exe newer`: ink, gradient meshes, compressed images, metafiles and colors.
const DIRECT2D_NEWER: &str = include_str!("direct2d-nuevo.txt");
const GDIPLUS: &str = "gdiplus";
/// That of `gdiplus.exe more`, with the fonts of windrost.
const GDIPLUS_MORE: &str = include_str!("gdiplus.txt");
/// How many of its 27,000 words may be different: pixels on the edge of a curve or of an image.
const GDIPLUS_EDGES: usize = 120;
/// Direct2D on top of what Direct3D draws.
const SURFACE_OUTPUT: &str = include_str!("direct3d-superficie.txt");
/// DirectWrite, with the same fonts in both places: texts in boxes, and the rest.
const DIRECTWRITE: &str = "directwrite";
/// The rest of DirectWrite, which does not fit in a single boot.
const LETTERS: &str = "typography";
const DIRECTWRITE_LAID: &str = include_str!("directwrite-colocar.txt");
const DIRECTWRITE_ANALYZED: &str = include_str!("directwrite-analizar.txt");
const DIRECTWRITE_COLORS: &str = include_str!("directwrite-colores.txt");
const DIRECTWRITE_WOFF2: &str = include_str!("directwrite-woff2.txt");
const DIRECTWRITE_REMOTE: &str = include_str!("directwrite-remotas.txt");
const DIRECTWRITE_SETS: &str = include_str!("directwrite-conjuntos.txt");
const DIRECTWRITE_VERTICAL: &str = include_str!("directwrite-vertical.txt");
/// Programs that must give the same result on Windows and on windrost. None here may
/// use the registry.
const COMPARED: [&str; 40] = [
    "hola-nt.exe",
    "hola.exe",
    "pruebas.exe uno  \"dos tres\"",
    "pruebas.exe files",
    "pruebas.exe api",
    "pruebas.exe access",
    "pruebas.exe division",
    "pruebas.exe stack",
    "pruebas.exe breakpoint",
    "pruebas.exe instruction",
    "excepciones.exe",
    "com.exe",
    "hilos.exe",
    "biblioteca.exe uno \"dos \\\"tres\" c\\d \\\\ \"\"",
    "rust.exe uno \"dos tres\"",
    "procesos.exe",
    "monitor.exe",
    "dibujo.exe",
    "ventanas.exe compare",
    "controles.exe compare",
    "comunes.exe compare",
    "enriquecido.exe compare",
    "cuadros.exe compare",
    "letras.exe measure",
    "puertos.exe",
    "libuv.exe",
    "sockets.exe <server>",
    "certificados.exe",
    "extras.exe compare",
    "explorador.exe",
    "permisos.exe",
    "nombres.exe",
    "interprete.exe",
    "lotes.exe",
    "sueltas.exe compare",
    "languages.exe compare",
    "zona.exe",
    "tuberias.exe",
    "tuberias_asincronas.exe",
    "tuberias_tokio.exe",
];
/// With this, Windows uses the common controls version 6, which are the ones windrost has.
/// Without a manifest it uses the old ones.
const MODERN_CONTROLS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls"
        version="6.0.0.0" processorArchitecture="amd64"
        publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
</assembly>
"#;
/// In a command line, the address of a `LocalServer`, which is not the same from windrost
/// as from here.
const SERVER: &str = "<server>";
/// The same for the one that says what time it is.
const TIME_SERVER: &str = "<hora>";
/// With which VirtualBox reaches this Windows.
const HOST_FROM_VM: &str = "10.0.2.2";

/// The only tests with the DLLs that draw in 3D: the largest occupy 58 MB each.
const DIRECT3D: &str = "direct3d";
/// Direct3D 12 has its own, translated to Vulkan by others.
const DIRECT3D12: &str = "direct3d12";
/// What it gives in memory, with every kind of shader.
const DIRECT3D12_OUTPUT: &str = include_str!("direct3d12.txt");
/// Signing in with NTLM, Negotiate and Kerberos, with both sides in the same program.
/// With a made-up radio.
const BLUETOOTH: &str = "bluetooth";
/// With a made-up wifi card, and access points around it.
const WIFI: &str = "wifi";
/// The devices that are plugged in by USB, and the kinds of transfers.
const USB_INPUT: &str = "usb-input";
/// A touch screen and the keyboard on the screen, with fingers that VirtualBox simulates.
const TOUCH: &str = "touch-screen";
const USB_KERNEL: &str = "usb-kernel";
const USB_STICK: &str = "usb-stick";
const USB_EJECT: &str = "usb-eject";
const DEVICE_NOTICES: &str = "device-notices";
/// What is used the most, brought after restarting.
const FILE_CACHE_RESTART: &str = "file-cache-restart";
const USB_FORMAT: &str = "usb-format";
/// Those with the volumes of other systems, which are only read.
const USB_UNIX: &str = "usb-unix";
const SIGN_IN_TEST: &str = "sign-in";
const SIGN_IN_OUTPUT: &str = include_str!("sign-in.txt");
/// What the machine's sound card plays is saved, and `sound` looks at it.
const SOUND: &str = "sound";
const TWO_SOUND_CARDS: &str = "two-sound-cards";
/// The same with an AC'97 card.
const OLD_SOUND: &str = "ac97-sound";
/// And `video`.
const VIDEO_TEST: &str = "video";
/// The video in textures of Direct3D 11.
const VIDEO_TEXTURES: &str = "video-textures";
/// The same, with what games use.
const GAME_SOUND: &str = "game-sound";
/// The one that comes with windrost, opened with a double click.
const SOUND_FILE: &str = "sound-file";
/// A video, in the media player that comes with windrost.
const PLAYFORGE: &str = "playforge";
/// And the sound that comes with windrost, opened with it with a double click.
const PLAYFORGE_FILE: &str = "playforge-file";
/// That video, one of those of `video.exe`.
const CLIP: &str = r"C:\Pruebas\h264.mp4";
const VULKAN: &str = "vulkan";
const OPENGL: &str = "opengl";

/// Those tests, what has to be heard in each one, and how much it can be off.
const HEARD: [(&str, &[sound::Tone], sound::Limits); 8] = [
    (SOUND, sound::TONES, sound::EXACT),
    (TWO_SOUND_CARDS, sound::GAME_TONES, sound::EXACT),
    (OLD_SOUND, sound::TONES, sound::EXACT),
    (VIDEO_TEST, sound::VIDEO_TONES, sound::COMPRESSED),
    (GAME_SOUND, sound::GAME_TONES, sound::EXACT),
    (SOUND_FILE, sound::SAMPLE_TONES, sound::EXACT),
    (PLAYFORGE, sound::VIDEO_TONES, sound::COMPRESSED),
    (PLAYFORGE_FILE, sound::SAMPLE_TONES, sound::EXACT),
];

/// The option of the kernel that keeps `C:` in memory. It goes before what to run.
const IN_MEMORY: &str = "memory";
/// And only to put windrost on a disk.
const INSTALL: &str = "install";
/// The one that shows what it finds in the computer, and keeps it in the image itself.
const SHOW_REPORT: &str = "report";
/// Starts from a stick with the image for real computers.
const REPORT: &str = "report";
/// The same, but the stick is taken out, put back, and the computer turned off with the keyboard.
const REPORT_UNPLUGGED: &str = "report-unplugged";
/// With a disk that windrost would format and a stick, neither of which it may touch then.
const MEMORY_UNTOUCHED: &str = "memory-untouched";

/// Disks that are not of windrost, in each kind of controller. The name of the first one starts those of
/// all.
const FOREIGN_DISKS: [&str; 3] = ["foreign-disks", "foreign-disks-sata", "foreign-disks-nvme"];

/// The tests in machines like those made by hand, with other devices.
const PARTS: [(&str, &[Part]); 20] = [
    (REPORT_UNPLUGGED, &[Part::Disk(Storage::Nvme)]),
    (REPORT, &[Part::Disk(Storage::Nvme)]),
    (MEMORY_UNTOUCHED, &[Part::Disk(Storage::Nvme)]),
    (FOREIGN_DISKS[1], &[Part::Disk(Storage::Sata)]),
    (FOREIGN_DISKS[2], &[Part::Disk(Storage::Nvme)]),
    ("sata-disk", &[Part::Disk(Storage::Sata)]),
    ("efi-sata-disk", &[Part::Disk(Storage::Sata)]),
    ("nvme-disk", &[Part::Disk(Storage::Nvme)]),
    ("virtio-disk", &[Part::Disk(Storage::Virtio)]),
    ("virtio-network", &[Part::Network("virtio")]),
    ("pcnet-network", &[Part::Network("Am79C973")]),
    ("pcnet-old-network", &[Part::Network("Am79C970A")]),
    ("vmsvga-window", &[Part::Graphics("vmsvga")]),
    ("vboxsvga-window", &[Part::Graphics("vboxsvga")]),
    ("efi-vmsvga-window", &[Part::Graphics("vmsvga")]),
    (SCREEN_CAPTURE_LARGE, &[Part::Graphics("vmsvga")]),
    (OLD_SOUND, &[Part::Sound("ac97")]),
    (
        SAVED_STATE[1],
        &[
            Part::Disk(Storage::Sata),
            Part::Network("virtio"),
            Part::Graphics("vmsvga"),
            Part::Sound("ac97"),
        ],
    ),
    (
        SAVED_STATE[2],
        &[
            Part::Disk(Storage::Nvme),
            Part::Network("Am79C973"),
            Part::Graphics("vboxsvga"),
        ],
    ),
    (SAVED_STATE[3], &[Part::Disk(Storage::Virtio)]),
];

/// The state of the machine is saved and it comes back later: as `xtask` makes it, and with other
/// devices.
const SAVED_STATE: [&str; 4] = [
    "saved-state",
    "saved-state-sata",
    "saved-state-nvme",
    "saved-state-virtio",
];
const SAVED_KEYS: &[(&str, &str)] = &[
    ("poner el puntero", "<poner 300,200>"),
    ("guardar el estado", "<guardar 10000>"),
    ("poner el puntero al volver", "<poner 500,300>"),
    ("pulsar al volver", "<pulsar 500,300>"),
    ("agrandar al volver", "<ventana 1200,850>"),
    ("poner en la grande", "<poner 1100,800>"),
];
const SAVED_EXPECTED: &[&str] = &[
    "suena: bien",
    "red: bien",
    "poner el puntero: bien",
    "reloj: bien",
    "sigue sonando: bien",
    "red al volver: bien",
    "poner el puntero al volver: bien",
    "pulsado al volver: bien",
    "agrandar al volver: bien",
    "poner en la grande: bien",
    "disco: bien",
    PROGRAMS_DONE,
];

/// Where the test `name` leaves what is heard.
fn sound_folder(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}-heard"))
}

/// Many threads and processes at once, with several processors and with one.
const STRESS: [&str; 2] = ["bios-stress", "efi-stress"];

/// Tests in which windrost restarts and then shuts itself down.
const SHUTDOWN: [&str; 23] = [
    OLD_DISK,
    "bios-shutdown",
    "efi-shutdown",
    "bios-registry",
    "zone",
    TIME_SYNC,
    SETTINGS_SOUND,
    SETTINGS_DISPLAY,
    SETTINGS_KEYBOARD,
    SETTINGS_MOUSE,
    SETTINGS_MEMORY,
    SETTINGS_LANGUAGE,
    POWER_BUTTON,
    BLUETOOTH,
    SERVICES_RESTART,
    TASKS_RESTART,
    PERMISSIONS_RESTART,
    AUDIT_RESTART,
    DRIVERS_RESTART,
    FILE_CACHE_RESTART,
    SIGN_IN_RESTART,
    ACCOUNTS_UPGRADE,
    SESSION_PROCESSES,
];
const DRIVERS_RESTART: &str = "drivers-restart";
/// With a PCI device that nobody uses, which the made-up card takes.
const WIFI_DRIVERS_TEST: &str = "wifi-drivers";
const PERMISSIONS_RESTART: &str = "permissions-restart";
const AUDIT_RESTART: &str = "audit-restart";
const TASKS_RESTART: &str = "tasks-restart";
const SERVICES_RESTART: &str = "services-restart";
const POWER_BUTTON: &str = "power-button";
/// The machine shares a clipboard that is only for the test.
const SHARED_CLIPBOARD: &str = "shared-clipboard";
/// The machine has folders of this Windows, made for the test.
const SHARED_FOLDERS: &str = "shared-folders";
/// What is done from the window of VirtualBox, with each of its graphics cards.
const WINDOW_KEYS: &[(&str, &str)] = &[
    ("poner el puntero", "<poner 300,200>"),
    ("pulsar un sitio", "<pulsar 500,400>"),
    ("pulsar otra vez", "<pulsar 500,400>"),
    ("mover el ratón", "<ir 100,120>"),
    ("poner en la esquina", "<poner 1023,767>"),
    ("agrandar la ventana", "<ventana 1200,850>"),
    ("poner en la grande", "<poner 1100,800><foto window-large>"),
    ("una medida rara", "<ventana 1003,701>"),
    ("demasiado grande", "<ventana 8000,8000>"),
    ("agrandar durante el juego", "<ventana 1104,768>"),
    ("poner en la girada", "<poner 300,200><foto window-turned>"),
];
const WINDOW_EXPECTED: &[&str] = &[
    "al empezar: [1024, 768]",
    "poner el puntero: bien",
    "pulsar un sitio: bien",
    "pulsado: true",
    "sin moverlo: true, [50, 60]",
    "mover el ratón: bien",
    "poner en la esquina: bien",
    "agrandar la ventana: bien",
    "poner en la grande: bien",
    "una medida rara: bien",
    "no cabe: [1000, 701]",
    "un juego: 0, [800, 600]",
    "no se nota: [800, 600]",
    "al acabar: 0, [1104, 768]",
    "girada: 0, [768, 1024]",
    "poner en la girada: bien",
    "derecha: [1104, 768]",
    PROGRAMS_DONE,
];
const SHUTDOWN_EXPECTED: &[&str] = &[
    "hay un temporal: true",
    "pedido: true",
    "aviso: 6",
    "Reiniciando.",
    "sigue entero: true",
    "queda el temporal: false",
    "explica el uso: true",
    "tercera vez",
    "se apagará en 1 segundos",
    "Apagando.",
];

/// Name of the virtual machine. Each git worktree uses
/// its own, so as not to shut down another's.
fn vm_name() -> String {
    let folder = root().file_name().and_then(|name| name.to_str());
    match folder {
        Some(folder) if root().join(".git").is_file() => format!("mi-os-{folder}"),
        _ => "mi-os".into(),
    }
}

const DISK_MEGABYTES: u32 = 4096;
/// Each test's, which is created and deleted.
const TEST_DISK_MEGABYTES: u32 = 1024;
/// One of the tests', with a different size. The programs of the `quick` build, some 210 MB, have to fit.
const SMALL_DISK_MEGABYTES: u32 = 384;
/// The user's machine. A YouTube video takes the browser past 1 GB, and there is no page file.
const RUN_MEMORY_MEGABYTES: u32 = 2048;
/// With 512 even arke works, a file explorer that draws with Direct3D, but at
/// startup the whole image has to fit.
const MEMORY_MEGABYTES: u32 = 1024;
/// In the tests, so several machines fit at once. The whole image has to fit, with room to spare.
const TEST_MEMORY_MEGABYTES: u32 = 768;
/// The ones that draw with the Mesa DLLs, which are twice: in the ISO and in the program.
const DRAWING_MEMORY_MEGABYTES: u32 = 1024;
/// The UEFI ones: the firmware keeps a part, and Limine needs room for the whole image.
const EFI_MEMORY_MEGABYTES: u32 = 1024;
/// Test machines on at the same time.
const PARALLEL_VMS: usize = 6;
const BOOT_TIMEOUT: Duration = Duration::from_secs(30);
/// The network tests depend on the Internet and on third-party servers.
const NETWORK_TIMEOUT: Duration = Duration::from_secs(90);
const USAGE: &str = "\
Usage: cargo xtask <command>

  build         builds the kernel and generates target/windrost.iso
  build --livecd
                generates target/windrost-livecd.iso, which keeps «C:» in memory and
                does not touch any disk, except to record in its own stick what
                it finds: for a real computer
  build --tests generates target/windrost-test-*.iso, which run the tests of the kernel in a
                machine that is not of VirtualBox, such as those of GitHub
  run [--efi] [program.exe [arguments]]
                starts the «mi-os» virtual machine, with that program if given.
                Otherwise it opens brush, as soon as it has been installed with the manager
  gestor <command> [apps]
                starts «mi-os» and runs the application manager in it
  components [command]
                inventory of third-party stuff: list it, see what's new and update it
  apps [name]   tries, inside windrost, the apps the manager installs
  try <folder> <command> [keys]…
                runs a program from this Windows in a temporary machine, with
                a screenshot after each batch of keys
  adapter <vendor:product>
                tries a real USB adapter of this computer, such as 0489:e0d8, in a
                temporary machine. Meanwhile, Windows does not have it
  test [name]   runs the tests in temporary virtual machines
  survey <folder> [name]...
                installs and opens, in temporary machines, the apps prepared by
                survey/prepare.py in that folder
  drivers-key   makes the key that signs the drivers of windrost, and keeps it in the secrets of
                their repository. It is only done once. With a folder, it makes one for tests, there
  build-drivers <folder>
                builds the drivers that windrost downloads when there is a device for them, and
                leaves each one in a folder in there
  drivers <folder> <https://address>
                prepares in target/drivers a catalogue of drivers, to publish it at that
                address: each one in a folder, with its license
  regional <image.iso>
                outside Windows, takes the time zones, countries, keyboards and languages
                from an image of windrost that was built there
  disk <file.vhd>
                makes a disk for a machine made by hand: windrost does not format any other
  measure [times] measures how fast windrost runs in a temporary machine

After «run», «apps», «test» or «measure», «--cpu <number>» changes the machine's
processors. Otherwise there are 4, except in the UEFI tests, which have one.

With names, «test» and «apps» use programs built quickly. After them, «--final»
builds them as they go in the ISO, which is also what is used without names";

/// The ones requested with `--cpu`.
static PROCESSORS: OnceLock<u32> = OnceLock::new();

/// Processors of a test machine. The UEFI ones have one, and so every time they all run
/// both things get tested.
fn processors(firmware: Firmware) -> u32 {
    let usual = || match firmware {
        // Without exceeding what this machine has.
        Firmware::Bios => thread::available_parallelism().map_or(1, |n| n.get().min(4) as u32),
        Firmware::Efi => 1,
    };
    PROCESSORS.get().copied().unwrap_or_else(usual)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut args: Vec<&str> = args.iter().map(String::as_str).collect();
    if let ["run" | "apps" | "test" | "measure", "--cpu", number, ..] = args[..] {
        let Some(number) = number.parse().ok().filter(|n| (1..=64).contains(n)) else {
            eprintln!("«--cpu» needs a number from 1 to 64");
            return ExitCode::FAILURE;
        };
        PROCESSORS.get_or_init(|| number);
        args.drain(1..3);
    }
    if let ["apps" | "test", "--final", ..] = args[..] {
        PROFILE.get_or_init(|| "usuario");
        args.remove(1);
    }
    let result = match args[..] {
        ["build"] => build().map(|iso| println!("{}", iso.display())),
        ["build", "--livecd" | "--memory"] => {
            build_in_memory().map(|iso| println!("{}", iso.display()))
        }
        ["build", "--tests"] => build_tests(),
        ["run", "--efi", ref program @ ..] => run(Firmware::Efi, program),
        ["run", ref program @ ..] => run(Firmware::Bios, program),
        ["test", ref names @ ..] => test(names),
        ["try", folder, command, ref steps @ ..] => folder::run(folder, command, steps),
        ["adapter", device] => adapter::run(device),
        ["apps", ref names @ ..] => apps::run(names),
        ["survey", folder, ref names @ ..] => survey::run(Path::new(folder), names),
        ["drivers-key"] => signing::new_key(),
        ["drivers-key", folder] => signing::new_test_key(Path::new(folder)),
        ["build-drivers", folder] => build_own_drivers(Path::new(folder)),
        ["drivers", folder, address] => drivers::run(Path::new(folder), address),
        ["disk", path] => new_disk(Path::new(path)),
        ["regional", image] => regional::take_from(Path::new(image)),
        ["measure", ref arguments @ ..] => benchmark::run(arguments),
        ["components", ref arguments @ ..] => components::run(arguments),
        ["gestor", ref arguments @ ..] => run_installed(MANAGER, arguments),
        // This is how `clipboard::start` calls it.
        [clipboard::COMMAND, machine] => clipboard::serve(machine),
        // This is how rustc calls `dlltool` (see `build_programs`).
        ["-d", definition, "-D", dll, "-l", library, ..] => {
            import_library(Path::new(definition), dll, library)
        }
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(|e| format!("could not read {}: {e}", path.display()).into())
}

/// How the Windows programs are built: `usuario`, as they go in the ISO, or `quick`, for the tests of
/// each day. They are in `Cargo.toml`.
static PROFILE: OnceLock<&str> = OnceLock::new();

fn profile() -> &'static str {
    PROFILE.get_or_init(|| "usuario")
}

/// Builds the kernel and returns the executable.
fn build_kernel() -> Result<Vec<u8>> {
    cargo(&[
        "build",
        "--package",
        "kernel",
        "--target",
        "x86_64-unknown-none",
    ])?
    .map_err(|errors| format!("{errors}\nthe kernel does not build"))?;
    read(&root().join("target/x86_64-unknown-none/debug/kernel"))
}

/// Runs Cargo and shows only what it is building. If it fails, returns all the rest.
fn cargo(arguments: &[&str]) -> Result<std::result::Result<(), String>> {
    let mut folders = vec![dlltool_folder()?];
    folders.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    let mut process = Command::new(env!("CARGO"))
        .env("PATH", std::env::join_paths(folders)?)
        .current_dir(root())
        .args(arguments)
        .stderr(Stdio::piped())
        .spawn()?;
    let output = process.stderr.take().ok_or("Cargo has no output")?;
    let mut rest = String::new();
    for line in BufReader::new(output).split(b'\n') {
        let line = line?;
        let line = String::from_utf8_lossy(&line);
        let line = line.trim_end();
        match line.trim_start().split(' ').next() {
            Some("Compiling") => eprintln!("{line}"),
            // They would be repeated for each group of packages.
            Some("Finished") => {}
            _ => rest += &format!("{line}\n"),
        }
    }
    let is_built = process.wait()?.success();
    if is_built && !rest.trim().is_empty() {
        // Warnings.
        eprint!("{rest}");
    }
    Ok(if is_built { Ok(()) } else { Err(rest) })
}

/// A file installed on windrost's disk.
#[derive(Clone)]
struct Installed {
    destination: String,
    data: Vec<u8>,
}

/// Everything needed to generate an ISO.
#[derive(Clone)]
struct Build {
    kernel: Vec<u8>,
    files: Vec<Installed>,
}

/// What Rust answers about itself.
fn ask_rust(arguments: &[&str]) -> Result<String> {
    let output = Command::new("rustc").args(arguments).output()?;
    Ok(String::from_utf8(output.stdout)?.trim().replace('\\', "/"))
}

/// One of the linkers that Rust ships, without the end of its name.
fn linker(name: &str) -> Result<String> {
    let host = match cfg!(windows) {
        true => WINDOWS.into(),
        false => ask_rust(&["--print", "host-tuple"])?,
    };
    let sysroot = ask_rust(&["--print", "sysroot"])?;
    let end = std::env::consts::EXE_SUFFIX;
    Ok(format!("{sysroot}/lib/rustlib/{host}/bin/{name}{end}"))
}

/// The libraries with which Rust links Windows programs. On Windows they come with it. Other systems
/// download the same ones, which are those of its version.
fn windows_libraries() -> Result<String> {
    let inner = format!("lib/rustlib/{WINDOWS}/lib/self-contained");
    if cfg!(windows) {
        return Ok(format!("{}/{inner}", ask_rust(&["--print", "sysroot"])?));
    }
    let version = ask_rust(&["--version"])?;
    let version = version.split(' ').nth(1).ok_or("Rust has no version")?;
    let name = format!("rust-mingw-{version}-{WINDOWS}");
    let target = root().join("target");
    let found = target.join(&name).join("rust-mingw").join(inner);
    if !found.exists() {
        fs::create_dir_all(&target)?;
        let file = format!("{name}.tar.xz");
        let (url, archive) = (format!("{RUST}/{file}"), target.join(&file));
        components::save(&url, &archive)?;
        let list = components::fetch(&format!("{url}.sha256"))?;
        components::check_hash(&archive, &list, &file)?;
        components::extract(&archive, &target)?;
        fs::remove_file(&archive)?;
    }
    Ok(found.display().to_string())
}

/// Where Rust publishes its parts.
const RUST: &str = "https://static.rust-lang.org/dist";

/// What links a program with the startup of the C library, also outside Windows.
fn startup_flags() -> Result<Vec<String>> {
    let mut flags = vec![format!("-Clink-arg=-B{}", llvm_linker()?)];
    if !cfg!(windows) {
        // With that of Rust, and not with that of the `gcc` of this system.
        flags.push("-Clink-self-contained=yes".into());
        flags.push(format!("-Lnative={}", windows_libraries()?));
    }
    Ok(flags)
}

/// A folder where this program is called `dlltool.exe`. What a library needs only while it is being
/// built is not given the options of the rest, and looks for it by its name.
fn dlltool_folder() -> Result<PathBuf> {
    let folder = root().join("target/dlltool");
    fs::create_dir_all(&folder)?;
    let name = match cfg!(windows) {
        true => "dlltool.exe",
        // What is built for Windows on another system looks for this one.
        false => "x86_64-w64-mingw32-dlltool",
    };
    let (own, copy) = (std::env::current_exe()?, folder.join(name));
    let age = |path: &Path| fs::metadata(path).and_then(|data| data.modified()).ok();
    if age(&copy).is_none_or(|copy| age(&own).is_some_and(|own| own > copy)) {
        // The copy has the same date.
        fs::copy(&own, &copy)?;
    }
    Ok(folder)
}

/// Acts as `dlltool`: creates a DLL's import library. The one Rust ships
/// needs an assembler Rust does not include; its linker does not.
fn import_library(definition: &Path, dll: &str, library: &str) -> Result {
    let functions = String::from_utf8(read(definition)?)?;
    let named = definition.with_extension("with-name.def");
    fs::write(&named, format!("LIBRARY \"{dll}\"\n{functions}"))?;
    let output = Command::new(linker("gcc-ld/lld-link")?)
        .args(["/lib", "/machine:x64"])
        .arg(format!("/def:{}", named.display()))
        .arg(format!("/out:{library}"))
        .output()?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(format!("could not create {library}: {error}").into());
    }
    Ok(())
}

/// A folder where `gcc` finds LLVM's linker as if it were its own, since the `gcc` that Rust ships
/// ignores `-fuse-ld`. When two crates import from the same DLL, GNU's linker leaves the functions of
/// one of them without an address.
fn llvm_linker() -> Result<String> {
    let folder = root().join("target/linker");
    fs::create_dir_all(&folder)?;
    let original = PathBuf::from(linker("rust-lld")?);
    let linker = folder.join(format!("ld{}", std::env::consts::EXE_SUFFIX));
    let size = |path: &Path| fs::metadata(path).map(|data| data.len()).ok();
    // The one that is there may be that of another version of Rust. If it is not, it stays, because
    // someone may be using it.
    if size(&linker) != size(&original) {
        if linker.exists() {
            fs::remove_file(&linker)?;
        }
        place_linker(&original, &linker)?;
    }
    Ok(folder.display().to_string().replace('\\', "/"))
}

/// Builds the drivers that are not in the image, and leaves each one in a folder of its own, with its license,
/// as `cargo xtask drivers` wants them.
fn build_own_drivers(target: &Path) -> Result {
    let flags = [
        format!("-Cdlltool={}", std::env::current_exe()?.display()),
        format!("-Clinker={}", linker("gcc-ld/ld.lld")?),
        "-Clinker-flavor=ld".into(),
        "-Clink-self-contained=no".into(),
        format!("-L{}", windows_libraries()?),
    ];
    let flags = format!("target.{WINDOWS}.rustflags={flags:?}");
    let panic = format!("profile.{}.panic=\"abort\"", profile());
    let mut arguments = vec!["build", "--locked", "--profile", profile()];
    arguments.extend(["--target", WINDOWS, "--config", &flags, "--config", &panic]);
    for name in &OWN_DRIVERS {
        arguments.extend(["--package", name]);
    }
    cargo(&arguments)??;
    for name in OWN_DRIVERS {
        let folder = target.join(name);
        fs::create_dir_all(&folder)?;
        let code = programs_dir().join(format!("{name}.dll"));
        let about = root().join(format!("drivers/{name}/{name}.inf"));
        fs::copy(code, folder.join(format!("{name}.sys")))?;
        fs::copy(about, folder.join(format!("{name}.inf")))?;
        fs::copy(root().join("LICENSE"), folder.join("LICENSE.txt"))?;
        println!("{}", folder.display());
    }
    Ok(())
}

#[cfg(windows)]
fn place_linker(original: &Path, new: &Path) -> Result {
    if fs::hard_link(original, new).is_err() {
        fs::copy(original, new)?;
    }
    Ok(())
}

/// It looks for the library of LLVM from where it really is.
#[cfg(not(windows))]
fn place_linker(original: &Path, new: &Path) -> Result {
    Ok(std::os::unix::fs::symlink(original, new)?)
}

/// Builds the Windows programs. Linked with `ld.lld`, without the startup of
/// the C library that the default linker adds.
fn build_programs() -> Result<Vec<Installed>> {
    // Some look for the code of a library without the Internet, and for that all of them must be there.
    if !cfg!(windows) {
        cargo(&["fetch", "--quiet", "--locked", "--target", WINDOWS])?
            .map_err(|errors| format!("{errors}\nthe libraries cannot be downloaded"))?;
    }
    // Our own DLLs have functions not in Rust's import
    // libraries: the ones that use it are linked with the library it
    // leaves next to it.
    let own = programs_dir().display().to_string().replace('\\', "/");
    let dlltool = format!("-Cdlltool={}", std::env::current_exe()?.display());
    let flags = [
        dlltool.clone(),
        format!("-Clinker={}", linker("gcc-ld/ld.lld")?),
        "-Clinker-flavor=ld".into(),
        "-Clink-self-contained=no".into(),
        format!("-L{own}"),
        format!("-L{}", windows_libraries()?),
        // The manager gets random numbers from the CPU (see `tls.rs`).
        r#"--cfg=getrandom_backend="custom""#.into(),
    ];
    let build = |packages: &[&str], flags: &[String], panic: &str| {
        let flags = format!("target.{WINDOWS}.rustflags={flags:?}");
        let panic = format!("profile.{}.panic={panic:?}", profile());
        let mut arguments = vec!["build", "--keep-going", "--profile", profile()];
        arguments.extend(["--target", WINDOWS, "--config", &flags, "--config", &panic]);
        for package in packages {
            arguments.extend(["--package", package]);
        }
        cargo(&arguments)
    };
    let failed = |errors: String| format!("{errors}\nthe programs do not build");
    // All at once, with every processor. A DLL that starts using a new function of another one may
    // be linked before that one leaves its library: then it is enough to repeat, while there are
    // fewer and fewer that fail.
    let count = |errors: &str| errors.matches("could not compile").count();
    let mut last = usize::MAX;
    loop {
        match build(&PACKAGES, &flags, "abort")? {
            Ok(()) => break,
            Err(errors) if count(&errors) < last => last = count(&errors),
            Err(errors) => return Err(failed(errors).into()),
        }
    }
    // The default linker adds the startup of the C library.
    let mut with_startup = vec![dlltool];
    with_startup.extend(startup_flags()?);
    let ordinary = [
        EXAMPLES,
        INSTALLER_LIBRARY,
        "msi-action",
        SCP,
        EXPLORER,
        PLAYER,
        VIEWER,
        CAMERA,
        INSTALLER,
        SIGN_IN,
        TASK_OBJECTS,
        OLD_TASK_OBJECTS,
        PROTECTED,
        REMOTE_CALLS,
        PERMISSIONS_PAGE,
        EVENT_LOG,
        TRACE_SCHEMAS,
        CABINETS,
        DLL_SERVICE,
        PAGE_HANDLER,
        SHARING,
        TOUCH_SCREENS,
        "accounts-server",
        VIDEO[0],
        VIDEO[1],
    ];
    build(&ordinary, &with_startup, "unwind")?.map_err(failed)?;
    let mut commands = vec![
        ORDERS,
        EDITOR,
        WIFI_SERVICE,
        FIREWALL,
        PERMISSIONS,
        FONT_VIEWER,
        SCREEN_KEYBOARD,
        CONSOLE,
        UPDATE,
        TOOLS,
        CONTROL,
        SERVICES,
        "startup",
    ];
    commands.extend(OTHER_TOOLS);
    // On Windows, Rust links them by itself. Another system would use its own linker and libraries.
    let alone = match cfg!(windows) {
        true => Vec::new(),
        false => startup_flags()?,
    };
    build(&commands, &alone, "unwind")?.map_err(failed)?;
    let install = |(name, folder): &(&str, &str)| {
        let mut data = read(&programs_dir().join(name))?;
        if *name == "msvcrt.dll" {
            set_linker(&mut data);
        }
        Ok(Installed {
            destination: format!("{folder}\\{name}"),
            data,
        })
    };
    let font = |(name, path): (&str, PathBuf)| {
        Ok(Installed {
            destination: format!("C:\\Windows\\Fonts\\{name}"),
            data: read(&path)?,
        })
    };
    let fonts = components::font_files().into_iter().map(font);
    let power = POWER_NAMES.map(|name| {
        Ok(Installed {
            destination: format!("{SYSTEM}\\{name}"),
            data: read(&programs_dir().join(POWER))?,
        })
    });
    let vulkan = [Ok(Installed {
        destination: format!("{SYSTEM}\\{}", VULKAN_LIBRARY.1),
        data: read(&programs_dir().join(VULKAN_LIBRARY.0))?,
    })];
    let launcher = read(&programs_dir().join("lanzador.exe"))?;
    let lists: [(&str, &str, &[&str]); 4] = [
        (ORDERS, SYSTEM, &ORDER_NAMES),
        (TOOLS, SYSTEM, &TOOL_NAMES),
        ("redes", SYSTEM, &NETWORK_NAMES),
        (TOOLS, ONLY_CMD, &ONLY_CMD_NAMES),
    ];
    let orders = lists.into_iter().flat_map(|(program, folder, names)| {
        let launcher = &launcher;
        names.iter().map(move |name| {
            let program = format!("{SYSTEM}\\{program}.exe");
            let argument = Some((*name).into());
            Ok(Installed {
                destination: format!("{folder}\\{name}.exe"),
                data: shortcut::create(launcher, &shortcut::Target { program, argument }),
            })
        })
    });
    let find = Installed {
        destination: format!("{ONLY_CMD}\\find.exe"),
        data: read(&programs_dir().join("ntfind.exe"))?,
    };
    let [zones, nations, keyboards, languages] = regional::files()?.map(Ok);
    let sample = Installed {
        destination: SAMPLE.into(),
        data: sound::sample(),
    };
    let console = |name: &str| {
        Ok(Installed {
            destination: format!("{SYSTEM}\\{name}"),
            data: read(&root().join("usuario/mmc/src").join(name))?,
        })
    };
    let consoles = [
        "services.msc",
        "taskschd.msc",
        "eventvwr.msc",
        "devmgmt.msc",
        "lusrmgr.msc",
    ]
    .map(console);
    // The event log also opens with the name of its program, which is the same one.
    let viewer = Installed {
        destination: format!(r"{SYSTEM}\eventvwr.exe"),
        data: read(&programs_dir().join("mmc.exe"))?,
    };
    // Other drivers look for them by these names.
    let library = |(ours, theirs): (&str, &str)| {
        Ok(Installed {
            destination: format!("{SYSTEM}\\drivers\\{theirs}"),
            data: read(&programs_dir().join(ours))?,
        })
    };
    let libraries = [
        ("kmdf.dll", "wdfldr.sys"),
        ("ndis.dll", "ndis.sys"),
        ("usbd.dll", "usbd.sys"),
    ]
    .map(library);
    // Those that are not in the kernel, to install them by hand.
    let packages = OWN_DRIVERS.iter().flat_map(|name| {
        let folder = format!(r"{TESTS}\drivers\{name}");
        let code = programs_dir().join(format!("{name}.dll"));
        let about = root().join(format!("drivers/{name}/{name}.inf"));
        [(code, "sys"), (about, "inf")].map(|(path, end)| {
            Ok(Installed {
                destination: format!(r"{folder}\{name}.{end}"),
                data: read(&path)?,
            })
        })
    });
    let line =
        |name| format!("pnputil /add-driver {TESTS}\\drivers\\{name}\\{name}.inf /install\r\n");
    let all = Installed {
        destination: format!(r"{TESTS}\drivers\install.cmd"),
        data: OWN_DRIVERS.map(line).concat().into_bytes(),
    };
    let wifi = WIFI_DRIVERS.iter().flat_map(|name| {
        let inf = root().join(format!("wifi/drivers/{name}/{name}.inf"));
        let driver = programs_dir().join(format!("{name}.dll"));
        [("inf", inf), ("sys", driver)].map(|(extension, path)| {
            Ok(Installed {
                destination: format!(r"{BUILT_IN_DRIVERS}\{name}\{name}.{extension}"),
                data: read(&path)?,
            })
        })
    });
    let programs = PROGRAMS
        .iter()
        .map(install)
        .chain(packages)
        .chain([Ok(all)])
        .chain(consoles)
        .chain(libraries)
        .chain(wifi)
        .chain([Ok(viewer)]);
    let files = programs
        .chain(power)
        .chain(vulkan)
        .chain(orders)
        .chain(fonts)
        .chain(icon_font()?.map(Ok))
        .chain([zones, nations, languages, keyboards, Ok(sample), Ok(find)]);
    files.collect()
}

/// The firmware of the adapters, compressed, with the licenses and where it comes from.
fn firmware() -> Result<Vec<Installed>> {
    let (files, origin) = components::firmware()?;
    let folder = ::firmware::FOLDER;
    let file = |file: components::Firmware| {
        let data = read(&file.path)?;
        Ok(if file.is_license {
            Installed {
                destination: format!(r"{folder}\{}\LICENSE.txt", file.maker),
                data,
            }
        } else if file.name.ends_with(".txt") {
            // What some have to say of what others have written in it.
            let name = file.name.replace('/', r"\");
            Installed {
                destination: format!(r"{folder}\{}\{name}", file.maker),
                data,
            }
        } else {
            let compressed = miniz_oxide::deflate::compress_to_vec(&data, 9);
            Installed {
                destination: ::firmware::path(file.maker, file.name),
                data: ::firmware::wrap(&data, &compressed),
            }
        })
    };
    let origin = Installed {
        destination: format!(r"{folder}\ORIGIN.txt"),
        data: origin.into_bytes(),
    };
    files.into_iter().map(file).chain([Ok(origin)]).collect()
}

/// Those of the font of the windows and those of the fixed-width one, which `gdi32` uses for what the
/// first one does not have.
#[cfg(windows)]
fn drawn_letters() -> Result<HashSet<char>> {
    let fonts = [components::interface_font(), components::fixed_font()];
    let mut all = HashSet::new();
    for font in fonts {
        all.extend(languages::letters(&read(&font)?).ok_or("a font cannot be read")?);
    }
    Ok(all)
}

/// The icon font, with the codes they have on Windows, and its licence.
fn icon_font() -> Result<[Installed; 2]> {
    let [font, license] = components::icons();
    let (data, missing) =
        icons::convert(&read(&font)?).ok_or("the icon font cannot be understood")?;
    if !missing.is_empty() {
        return Err(format!("these icons are missing: {}", missing.join(", ")).into());
    }
    let file = |name: &str, data| Installed {
        destination: format!("C:\\Windows\\Fonts\\{name}"),
        data,
    };
    Ok([
        file("iconos.ttf", data),
        file("iconos-LICENSE.txt", read(&license)?),
    ])
}

/// The fonts to write with, and their licenses. They are not in the tests, which count those there are.
fn font_pack() -> Result<Vec<Installed>> {
    let install = |(name, path): (String, PathBuf)| {
        Ok(Installed {
            destination: format!(r"C:\Windows\Fonts\{name}"),
            data: read(&path)?,
        })
    };
    components::font_pack().map(install).collect()
}

/// PHP looks at the version of the linker of the C library, and wants it to be at least that of its own. It is the
/// same one that the registry gives.
fn set_linker(library: &mut [u8]) {
    const PE_AT: usize = 0x3C;
    /// Behind the signature and the first header: its mark, and the two parts of the version.
    const LINKER: usize = 4 + 20 + 2;
    let at = library
        .get(PE_AT..PE_AT + 4)
        .and_then(|at| at.try_into().ok());
    let at = at.map_or(0, u32::from_le_bytes) as usize + LINKER;
    if let Some(version) = library.get_mut(at..at + 2) {
        version.copy_from_slice(&[14, 99]);
    }
}

fn programs_dir() -> PathBuf {
    root().join("target").join(WINDOWS).join(profile())
}

fn build_all() -> Result<Build> {
    thread::scope(|s| {
        let kernel = s.spawn(build_kernel);
        let files = build_programs()?;
        let kernel = kernel.join().map_err(|_| "the kernel does not build")??;
        Ok(Build { files, kernel })
    })
}

/// With the Unix commands, the windowed programs, Direct3D, Vulkan and OpenGL. It is what
/// starts with `run`.
fn build_complete() -> Result<Build> {
    let mut build = build_all()?;
    build.files.extend(coreutils()?);
    build.files.extend(unix()?);
    build.files.extend(bash_and_git()?);
    build.files.extend(firmware()?);
    build.files.extend(separate()?);
    build.files.extend(playforge()?);
    build.files.extend(sanderling()?);
    build.files.extend(arke()?);
    build.files.extend(desktop()?);
    build.files.extend(wallpapers()?);
    build.files.extend(settings()?);
    build.files.extend(font_pack()?);
    build.files.extend(start_menu());
    build.files.push(retired());
    build.add_graphics(DIRECT3D)?;
    build.add_graphics(OPENGL)?;
    Ok(build)
}

impl Build {
    /// The test programs only go in the machines that are for that.
    fn remove_tests(&mut self) {
        let start = format!("{TESTS}\\");
        self.files
            .retain(|file| !file.destination.starts_with(&start));
    }

    /// Adds what draws. The one of Direct3D 12 replaces ours, which only says that there is no
    /// card for it, and which programs would find first.
    fn add_graphics(&mut self, name: &str) -> Result {
        let files = graphics(name)?;
        let real = format!("{GRAPHICS}\\{D3D12}");
        if files.iter().any(|file| file.destination == real) {
            let ours = format!("{SYSTEM}\\{D3D12}");
            self.files.retain(|file| file.destination != ours);
        }
        self.files.extend(files);
        Ok(())
    }
}

/// The third-party DLLs that Direct3D, Vulkan or OpenGL programs draw with, with their
/// licence.
fn graphics(name: &str) -> Result<Vec<Installed>> {
    let file = |destination, data| Installed { destination, data };
    let mut files = Vec::new();
    for source in graphics_sources(name)? {
        for library in &source.libraries {
            files.push(file(
                format!("{GRAPHICS}\\{}", file_name(library)),
                read(library)?,
            ));
        }
        let folder = format!("{GRAPHICS}\\{}", source.folder);
        let license = read(&source.license)?;
        files.push(file(format!("{folder}\\LICENSE.txt"), license));
        let origin = source.origin.into_bytes();
        files.push(file(format!("{folder}\\ORIGEN.txt"), origin));
    }
    Ok(files)
}

fn graphics_sources(name: &str) -> Result<Vec<Graphics>> {
    let sources = match name {
        // DXVK and vkd3d-proton draw with Vulkan.
        DIRECT3D | DIRECT3D12 | VIDEO_TEXTURES => vec![
            components::lavapipe()?,
            components::dxvk()?,
            components::vkd3d()?,
        ],
        VULKAN => vec![components::lavapipe()?],
        _ => vec![components::mesa()?],
    };
    for Graphics {
        folder, libraries, ..
    } in &sources
    {
        if !libraries.iter().all(|library| library.exists()) {
            let order = "cargo xtask components prepare";
            return Err(format!("missing {folder}: run «{order}»").into());
        }
    }
    Ok(sources)
}

fn file_name(path: &Path) -> std::borrow::Cow<'_, str> {
    path.file_name().unwrap_or_default().to_string_lossy()
}

/// The settings, which work on Windows too and have their own repository. They are as `gestor` would
/// leave them, which updates them, and also in the folder of Windows: that one is what the system
/// opens, and it opens the other one unless the user has removed it. Without the settings there would
/// be no way to configure the network to install them again.
fn settings() -> Result<Vec<Installed>> {
    let components::Settings {
        tag,
        program,
        license,
        origin,
        digest,
    } = components::settings()?;
    if !program.exists() {
        return Err("missing windrost-settings: run «cargo xtask components prepare»".into());
    }
    let (program, license) = (read(&program)?, read(&license)?);
    let file = |destination: String, data| Installed { destination, data };
    let mut all = vec![file(
        format!(r"{WINDOWS_FOLDER}\configuracion.exe"),
        program.clone(),
    )];
    for folder in [
        format!(r"{WINDOWS_FOLDER}\Configuracion"),
        format!(r"{GESTOR}\configuracion"),
    ] {
        all.push(file(format!(r"{folder}\LICENSE.txt"), license.clone()));
        let origin = origin.clone().into_bytes();
        all.push(file(format!(r"{folder}\ORIGEN.txt"), origin));
    }
    all.push(file(
        format!(r"{GESTOR}\configuracion\configuracion.exe"),
        program,
    ));
    let record = format!(
        "version={tag}\r\narchivo=windrost-settings.exe\r\nsha256={digest}\r\n\
         programa=configuracion.exe\r\n\
         origen=https://github.com/dcapape/windrost-settings\r\nlicencia=GPL-3.0-or-later\r\n"
    );
    // Its shortcut is the one of the system, in `START_PROGRAMS`.
    let [command, _, record] = as_gestor("configuracion", "", record)?;
    all.extend([command, record]);
    Ok(all)
}

type Bundled = ([PathBuf; 2], String);

/// The third-party programs that come with windrost in their own folder: the notepad, the
/// task manager, Pinget, which is the `winget`, and Rustyard.
fn separate() -> Result<Vec<Installed>> {
    let notepad = bundled(
        WINDOWS_FOLDER,
        "Notepad0",
        "notepad0",
        components::notepad()?,
    )?;
    // The desktop and `taskmgr` open it from its folder, without a launcher.
    let mut tasks = bundled(WINDOWS_FOLDER, "Taskman", "taskman", components::tasks()?)?;
    tasks.retain(|file| !file.destination.starts_with(UNIX));
    // It only asks which cards there are: with DXVK's it would use three times the memory.
    for name in ["dxgi.dll", D3D12] {
        tasks.push(Installed {
            destination: format!(r"C:\Windows\Taskman\{name}"),
            data: read(&programs_dir().join(name))?,
        });
    }
    let pinget = bundled(PROGRAM_FILES, "Pinget", "pinget", components::pinget()?)?;
    let all = notepad.into_iter().chain(tasks);
    let rustyard = bundled(
        r"C:\Users\usuario\AppData\Local",
        "rustyard",
        "rustyard",
        components::rustyard()?,
    )?;
    Ok(all.chain(pinget).chain(rustyard).collect())
}

/// The settings of the media player, which the kernel only installs if there are none.
const PLAYFORGE_SETTINGS: &str = r"C:\Users\usuario\AppData\Roaming\PlayForge\PlayForge.json";
/// The processor decodes and draws. With those of PlayForge, which are meant for a graphics card, it
/// skips almost half of the images of a film at 1280 x 720; with these, none once it has started.
/// With "gpu" as "vo", it does skip some, and the sound is cut off at the start.
const PLAYFORGE_LIGHT: &str = r#"{
  "vo": "gpu-next",
  "gpu_api": "d3d11",
  "hwdec": "no",
  "scale": "bilinear",
  "hdr_peak_detect": false
}
"#;

/// What Rustyard leaves in the `PATH` for the media player, and its SHA-256.
const PLAYFORGE_COMMAND: &str = concat!(
    "@echo off\r\n",
    r#""C:\Users\usuario\AppData\Local\rustyard\apps\playforge\PlayForge.exe" %*"#,
    "\r\n"
);
const PLAYFORGE_COMMAND_HASH: &str =
    "89623a2a47687f63b3d97685a1ff7c5f0979a6b52b46a1bc413206ac008d1ef2";

/// The media player, which is not in the tests that do not use it: it takes up 125 MB. It is just as
/// Rustyard would leave it, with its receipt: that way there is only one, and Rustyard updates it and
/// removes it. The kernel only puts it the first time, or if it is newer.
fn playforge() -> Result<Vec<Installed>> {
    let components::Player {
        version,
        files,
        origin,
        digest,
    } = components::playforge()?;
    let file = |destination: String, data| Installed { destination, data };
    let mut all = Vec::new();
    for (name, path) in components::PLAYFORGE_FILES.iter().zip(&files) {
        if !path.exists() {
            return Err("missing playforge: run «cargo xtask components prepare»".into());
        }
        let name = name.replace('/', "\\");
        let destination = format!(r"{RUSTYARD}\apps\playforge\{name}");
        all.push(file(destination, read(path)?));
    }
    let program = format!(r"{RUSTYARD}\apps\playforge\PlayForge.exe");
    let archive = components::playforge_archive(&version);
    let receipt = format!(
        "id = \"playforge\"\n\
         name = \"PlayForge\"\n\
         version = \"v{version}\"\n\
         source = \"{archive}\"\n\
         verification = \"github-digest\"\n\
         installed_at = 0\n\
         files = [\n    '{RUSTYARD}\\apps\\playforge',\n    \
         '{RUSTYARD_MENU}\\PlayForge.lnk',\n]\n\
         executables = ['{RUSTYARD}\\bin\\PlayForge.cmd']\n\
         launch = '{program}'\n\
         gui = true\n\
         sha256 = \"{digest}\"\n\n\
         [method]\ntype = \"managed\"\nformat = \"zip\"\n\n\
         [copies]\n\"PlayForge.cmd\" = \"{PLAYFORGE_COMMAND_HASH}\"\n"
    );
    all.extend([
        file(
            format!(r"{RUSTYARD}\apps\playforge\ORIGEN.txt"),
            origin.into_bytes(),
        ),
        file(PLAYFORGE_SETTINGS.into(), PLAYFORGE_LIGHT.into()),
        file(
            format!(r"{RUSTYARD_MENU}\PlayForge.lnk"),
            link::create(&program),
        ),
        file(
            format!(r"{RUSTYARD}\bin\PlayForge.cmd"),
            PLAYFORGE_COMMAND.into(),
        ),
        // The last one: without it, it has not been put whole.
        file(
            format!(r"{RUSTYARD}\receipts\playforge.toml"),
            receipt.into_bytes(),
        ),
    ]);
    Ok(all)
}

/// The web browser, just as `gestor` would leave it, with its record, its command and its shortcut:
/// that way there is only one, and `gestor` updates it and removes it. As with the media player, the
/// kernel only puts it the first time, or if it is newer. It takes up 155 MB.
fn sanderling() -> Result<Vec<Installed>> {
    let components::Browser {
        tag,
        files,
        archive,
        digest,
    } = components::sanderling()?;
    let folder = format!(r"{GESTOR}\sanderling");
    let file = |destination: String, data| Installed { destination, data };
    let mut all = Vec::new();
    for (name, path) in components::SANDERLING_FILES.iter().zip(&files) {
        if !path.exists() {
            return Err("missing sanderling: run «cargo xtask components prepare»".into());
        }
        let name = name.replace('/', "\\");
        all.push(file(format!(r"{folder}\{name}"), read(path)?));
    }
    let record = format!(
        "version={tag}\r\narchivo={archive}\r\nsha256={digest}\r\nprograma=sanderling.exe\r\n\
         origen=https://github.com/dcapape/sanderling\r\nlicencia=MIT\r\n"
    );
    all.extend(as_gestor("sanderling", "Sanderling", record)?);
    Ok(all)
}

/// The file manager, also as `gestor` would leave it. The desktop opens folders with it, and with
/// `explorer` if the user removes it. It takes up 65 MB.
fn arke() -> Result<Vec<Installed>> {
    let components::Explorer {
        tag,
        files,
        origin,
        digest,
    } = components::arke()?;
    let folder = format!(r"{GESTOR}\arke");
    let file = |name: &str, data| Installed {
        destination: format!(r"{folder}\{name}"),
        data,
    };
    let mut all = Vec::new();
    for (name, path) in components::ARKE_FILES.iter().zip(&files) {
        if !path.exists() {
            return Err("missing arke: run «cargo xtask components prepare»".into());
        }
        let name = if *name == "LICENSE" {
            "LICENSE.txt"
        } else {
            name
        };
        all.push(file(name, read(path)?));
    }
    all.push(file("ORIGEN.txt", origin.into_bytes()));
    let record = format!(
        "version={tag}\r\narchivo=arke.exe\r\nsha256={digest}\r\nprograma=arke.exe\r\n\
         origen=https://github.com/Koimsurai/Arke\r\nlicencia=AGPL-3.0-only\r\n"
    );
    all.extend(as_gestor("arke", "Arke", record)?);
    Ok(all)
}

/// What `gestor` adds to the files of an app with windows: its command, its shortcut and its record.
fn as_gestor(id: &str, title: &str, record: String) -> Result<[Installed; 3]> {
    let program = format!(r"{GESTOR}\{id}\{id}.exe");
    let target = shortcut::Target {
        program: program.clone(),
        argument: None,
    };
    let launcher = read(&programs_dir().join("lanzador.exe"))?;
    let file = |destination: String, data| Installed { destination, data };
    Ok([
        file(
            format!(r"{GESTOR}\bin\{id}.exe"),
            shortcut::create(&launcher, &target),
        ),
        file(format!(r"{START_MENU}\{title}.lnk"), link::create(&program)),
        // The last one: without it, it has not been put whole.
        file(format!(r"{GESTOR}\{id}\gestor.txt"), record.into_bytes()),
    ])
}

/// What the Start menu shows of the programs that come with windrost, besides the media player and the
/// web browser. The names are those that the desktop gives them, so that they do not appear twice.
const START_PROGRAMS: [(&str, &str); 17] = [
    ("Archivos", r"C:\Windows\explorer.exe"),
    ("Terminal", r"C:\Windows\System32\consola.exe"),
    ("Teclado en pantalla", r"C:\Windows\System32\osk.exe"),
    ("Bloc de notas", r"C:\Windows\System32\notepad.exe"),
    ("Cámara", r"C:\Windows\System32\camera.exe"),
    ("Configuración", r"C:\Windows\configuracion.exe"),
    (
        "Administrador de tareas",
        r"C:\Windows\System32\taskmgr.exe",
    ),
    (
        "Administrador de dispositivos",
        r"C:\Windows\System32\devmgmt.msc",
    ),
    ("Editor del registro", r"C:\Windows\regedit.exe"),
    ("Firewall", r"C:\Windows\System32\firewall.exe"),
    ("Fuentes", r"C:\Windows\System32\fontview.exe"),
    ("Visor de imágenes", r"C:\Windows\System32\viewer.exe"),
    ("Servicios", r"C:\Windows\System32\mmc.exe"),
    ("Programador de tareas", r"C:\Windows\System32\taskschd.msc"),
    ("Visor de eventos", r"C:\Windows\System32\eventvwr.exe"),
    (
        "Windrost Update",
        r"C:\Windows\System32\windrost-update.exe",
    ),
    (
        "Rustyard",
        r"C:\Users\usuario\AppData\Local\rustyard\rustyard.exe",
    ),
];

fn start_menu() -> impl Iterator<Item = Installed> {
    START_PROGRAMS.iter().map(|(name, program)| Installed {
        destination: format!(r"{START_MENU}\{name}.lnk"),
        data: link::create(program),
    })
}

/// What earlier versions of windrost put in places where it no longer puts anything, one path per line.
/// The kernel deletes it from the disks on which nothing says what windrost has installed.
fn retired() -> Installed {
    const GRAPHICS_LIBRARIES: &str = "d3d8 d3d9 d3d10core d3d11 d3d12 d3d12core dxgi opengl32 \
        vulkan_lvp";
    const PLAYFORGE: &str = r"PlayForge.exe libmpv-2.dll LICENSE.txt LICENSE.libmpv.txt NOTICE.txt
        ORIGEN.txt shaders\grayscale.glsl shaders\night-warm.glsl shaders\sharpen.glsl
        shaders\vibrance.glsl shaders\vignette.glsl";
    let mut paths: Vec<String> = [
        r"C:\Windows\Unix\taskman.exe",
        r"C:\Windows\Unix\playforge.exe",
        r"C:\Windows\System32\d3d12.dll",
        r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\PlayForge.lnk",
    ]
    .map(String::from)
    .into();
    let mut add = |names: &str, start: &str, end: &str| {
        let names = names.split_whitespace();
        paths.extend(names.map(|name| format!("{start}{name}{end}")));
    };
    add(GRAPHICS_LIBRARIES, r"C:\Windows\Unix\", ".dll");
    add(PLAYFORGE, r"C:\Windows\PlayForge\", "");
    for folder in ["DXVK", "Mesa", "Lavapipe", "Vkd3d", "Pinget", "Rustyard"] {
        let start = format!(r"C:\Windows\{folder}\");
        add("LICENSE.txt ORIGEN.txt", &start, "");
    }
    add("pinget", r"C:\Windows\Pinget\", ".exe");
    add("rustyard", r"C:\Windows\Rustyard\", ".exe");
    for (name, _) in PROGRAMS.iter().filter(|(_, place)| *place == TESTS) {
        add(name, r"C:\Pruebas\", "");
    }
    Installed {
        destination: r"C:\Windows\System32\config\retired.txt".into(),
        data: paths.join("\n").into_bytes(),
    }
}

/// The pictures for the desktop, which `recursos/fondos/generar.py` draws.
fn wallpapers() -> Result<Vec<Installed>> {
    let folder = Path::new("recursos/fondos");
    let names = ["Aurora", "Dunas", "Flor", "Mareas"];
    let files = names.map(|name| {
        Ok(Installed {
            destination: format!("C:\\Windows\\Web\\Wallpaper\\Theme1\\{name}.jpg"),
            data: read(&folder.join(format!("{name}.jpg")))?,
        })
    });
    files.into_iter().collect()
}

/// The desktop, which the kernel opens at startup if present.
fn desktop() -> Result<Vec<Installed>> {
    let ([program, license], origin) = components::desktop()?;
    let file = |name: &str, data| Installed {
        destination: format!("C:\\Windows\\RustShell\\{name}"),
        data,
    };
    Ok(vec![
        file("rust-shell.exe", read(&program)?),
        file("LICENSE.txt", read(&license)?),
        file("ORIGEN.txt", origin.into_bytes()),
    ])
}

/// A third-party program in its folder, with its licence, and a launcher where
/// `notepad`, `winget` and the console find it if the manager has not installed another version.
fn bundled(
    place: &str,
    folder: &str,
    name: &str,
    ([executable, license], origin): Bundled,
) -> Result<Vec<Installed>> {
    let folder = format!("{place}\\{folder}");
    if !executable.exists() {
        return Err(format!("missing {name}: run «cargo xtask components prepare»").into());
    }
    let program = format!("{folder}\\{name}.exe");
    let target = shortcut::Target {
        program: program.clone(),
        argument: None,
    };
    let launcher = read(&programs_dir().join("lanzador.exe"))?;
    let file = |destination, data| Installed { destination, data };
    Ok(vec![
        file(program, read(&executable)?),
        file(format!("{folder}\\LICENSE.txt"), read(&license)?),
        file(format!("{folder}\\ORIGEN.txt"), origin.into_bytes()),
        file(
            format!("{UNIX}\\{name}.exe"),
            shortcut::create(&launcher, &target),
        ),
    ])
}

/// `coreutils.exe`, its licence and a launcher per command name.
fn coreutils() -> Result<Vec<Installed>> {
    let program = format!("{SYSTEM}\\coreutils.exe");
    let launcher = read(&programs_dir().join("lanzador.exe"))?;
    let [executable, license] = components::coreutils();
    if !executable.exists() {
        return Err("missing coreutils: run «cargo xtask components prepare»".into());
    }
    let mut files = vec![
        Installed {
            destination: program.clone(),
            data: read(&executable)?,
        },
        Installed {
            destination: format!("{UNIX}\\LICENSE.txt"),
            data: read(&license)?,
        },
    ];
    files.extend(shortcut::COREUTILS.split(' ').map(|name| {
        let target = shortcut::Target {
            program: program.clone(),
            argument: Some(name.into()),
        };
        Installed {
            destination: format!("{UNIX}\\{name}.exe"),
            data: shortcut::create(&launcher, &target),
        }
    }));
    Ok(files)
}

/// Our own Unix commands, which `coreutils` does not have, with a launcher for each one.
fn unix() -> Result<Vec<Installed>> {
    let program = format!("{SYSTEM}\\unix.exe");
    let launcher = read(&programs_dir().join("lanzador.exe"))?;
    let mut files = vec![Installed {
        destination: program.clone(),
        data: read(&programs_dir().join("unix.exe"))?,
    }];
    files.extend(shortcut::OUR_UNIX.split(' ').map(|name| {
        let target = shortcut::Target {
            program: program.clone(),
            argument: Some(name.into()),
        };
        Installed {
            destination: format!("{UNIX}\\{name}.exe"),
            data: shortcut::create(&launcher, &target),
        }
    }));
    Ok(files)
}

/// `bash` and `git`, in the folders where Git for Windows puts them, because there are programs that
/// look for them there and not in the `PATH`: Claude Code, for example.
fn bash_and_git() -> Result<Vec<Installed>> {
    let launcher = read(&programs_dir().join("lanzador.exe"))?;
    let folder = format!("{PROGRAM_FILES}\\Git");
    let mut files = Vec::new();
    for (name, place, names, ([program, license], origin)) in [
        ("bash", "bin", &["bash", "sh"][..], components::bash()?),
        ("git", "cmd", &["git"][..], components::git()?),
    ] {
        let destination = format!("{folder}\\{place}\\{name}.exe");
        let target = shortcut::Target {
            program: destination.clone(),
            argument: None,
        };
        let shortcut = |destination| Installed {
            destination,
            data: shortcut::create(&launcher, &target),
        };
        files.extend(
            names
                .iter()
                .map(|name| shortcut(format!("{UNIX}\\{name}.exe"))),
        );
        if name == "bash" {
            files.push(shortcut(format!("{folder}\\{place}\\sh.exe")));
        }
        for (destination, data) in [
            (destination, read(&program)?),
            (format!("{folder}\\LICENSE-{name}.txt"), read(&license)?),
            (format!("{folder}\\ORIGEN-{name}.txt"), origin.into_bytes()),
        ] {
            files.push(Installed { destination, data });
        }
    }
    Ok(files)
}

fn build() -> Result<PathBuf> {
    build_iso(&[])
}

/// What it is built from. With a `+` if there is something that is not in the commit.
fn commit() -> Result<String> {
    let git = |arguments: &[&str]| -> Result<String> {
        let output = Command::new("git")
            .args(arguments)
            .current_dir(root())
            .output()?;
        match output.status.success() {
            true => Ok(String::from_utf8(output.stdout)?.trim().into()),
            false => Err("git does not say which commit this is".into()),
        }
    };
    let changes = git(&["status", "--porcelain", "--untracked-files=no"])?;
    let mark = if changes.is_empty() { "" } else { "+" };
    Ok(git(&["rev-parse", "--short", "HEAD"])? + mark)
}

/// Generates the ISO that does not touch any disk. In its menu there is another entry, to install
/// windrost on one.
fn build_in_memory() -> Result<PathBuf> {
    let mut build = build_complete()?;
    build.remove_tests();
    let iso = root().join("target/windrost-livecd.iso");
    let commit = commit()?;
    let options = format!("{IN_MEMORY} {SHOW_REPORT} commit={commit}");
    write_iso(&iso, &build, &options)?;
    let records = stick::shape_of(&read(&iso)?);
    let (start, total) = (records.start, records.total());
    println!("The volume for records: {total} sectors, from {start}, up to the end");
    Ok(iso)
}

/// The tests that the kernel runs by itself, that of the services and that of the devices, for when
/// there is no VirtualBox. Their machine needs a disk that windrost may format.
fn build_tests() -> Result {
    let build = build_all()?;
    for name in ["nucleo", "usuario", "disco", "concentradores"] {
        let iso = root().join(format!("target/windrost-test-{name}.iso"));
        write_iso(&iso, &build, &format!("prueba={name}"))?;
        println!("{}", iso.display());
    }
    for (name, program) in [
        ("servicios", r"C:\Pruebas\service_control.exe"),
        ("dispositivos", r"C:\Pruebas\devices.exe"),
        ("acceso", r"C:\Pruebas\direct.exe"),
        ("edu", r"C:\Pruebas\edu.exe"),
        ("packages", r"C:\Pruebas\packages.exe"),
        ("sd", r"C:\Pruebas\sd_card.exe"),
        ("microphone", r"C:\Pruebas\microphone_test.exe"),
        ("camera", r"C:\Pruebas\camera_test.exe"),
        ("kmdf", r"C:\Pruebas\framework.exe"),
        ("ndis", r"C:\Pruebas\miniport.exe"),
        ("usb", r"C:\Pruebas\usb_drivers.exe"),
        ("memorias", r"C:\Pruebas\usb_format.exe"),
    ] {
        let iso = root().join(format!("target/windrost-test-{name}.iso"));
        write_iso(&iso, &build, &execute(program, &[])?)?;
        println!("{}", iso.display());
    }
    Ok(())
}

/// Generates the ISO. If a program is given, includes it and runs it at startup.
fn build_iso(program: &[&str]) -> Result<PathBuf> {
    let mut build = build_complete()?;
    build.remove_tests();
    let mut command_line = String::new();
    if let [path, arguments @ ..] = program {
        let path = Path::new(path);
        let name = path.file_name().and_then(|name| name.to_str());
        let name = name.ok_or("the program name is not valid")?;
        let destination = format!("{TESTS}\\{name}");
        command_line = execute(&destination, arguments)?;
        build.files.push(Installed {
            data: read(path)?,
            destination,
        });
    }
    save_iso(&build, &command_line)
}

fn save_iso(build: &Build, command_line: &str) -> Result<PathBuf> {
    let iso = root().join("target/windrost.iso");
    write_iso(&iso, build, command_line)?;
    Ok(iso)
}

/// Kernel command line that runs an already installed program.
fn execute(program: &str, arguments: &[&str]) -> Result<String> {
    if program.contains([';', '"']) || arguments.iter().any(|a| a.contains([';', '\n'])) {
        return Err("«;» is not supported yet".into());
    }
    let program = match program.contains(' ') {
        true => format!("\"{program}\""),
        false => program.into(),
    };
    let line = format!("run={program} {}", arguments.join(" "));
    Ok(line.trim_end().into())
}

/// Starts the machine with one of the programs windrost already carries.
fn run_installed(program: &str, arguments: &[&str]) -> Result {
    let command_line = execute(program, arguments)?;
    start(Firmware::Bios, || {
        let mut build = build_complete()?;
        build.remove_tests();
        save_iso(&build, &command_line)
    })
}

/// Generates an ISO that boots the kernel with the given command line.
/// Packs the files into a few, which is what Limine loads: if given more than about
/// 245, it fills its memory table and does not boot, saying nothing.
///
/// Each starts with one line per file, with its size and destination, and a null byte.
/// Afterwards come the files, each at the start of a page. Read by `kernel/src/limine.rs`.
fn packs(files: &[Installed]) -> Vec<Vec<u8>> {
    const PAGE: usize = 4096;
    /// The largest files go alone.
    const SIZE: usize = 16 << 20;
    let mut groups: Vec<(usize, Vec<&Installed>)> = Vec::new();
    for file in files {
        match groups.last_mut() {
            Some((size, group)) if *size + file.data.len() <= SIZE => {
                *size += file.data.len();
                group.push(file);
            }
            _ => groups.push((file.data.len(), vec![file])),
        }
    }
    let pack = |(_, group): (usize, Vec<&Installed>)| {
        let lines = group
            .iter()
            .map(|file| format!("{} {}\n", file.data.len(), file.destination));
        let mut pack = lines.collect::<String>().into_bytes();
        pack.push(0);
        for file in group {
            pack.resize(pack.len().next_multiple_of(PAGE), 0);
            pack.extend(&file.data);
        }
        pack
    };
    groups.into_iter().map(pack).collect()
}

/// The digests of the files of the system, for `sfc`.
fn digests(files: &[Installed]) -> Installed {
    let own = files
        .iter()
        .filter(|file| keeper::is_protected(&file.destination));
    let lines = own.map(|file| {
        let digest = digest::sha256(&file.data);
        let digest: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        format!("{digest} {}\n", file.destination)
    });
    Installed {
        destination: keeper::DIGESTS.into(),
        data: lines.collect::<String>().into_bytes(),
    }
}

fn write_iso(iso: &Path, build: &Build, command_line: &str) -> Result {
    // Different in each image, so that each one only writes in its own volume.
    let records = command_line
        .split(' ')
        .any(|option| option == SHOW_REPORT)
        .then(|| std::hash::BuildHasher::hash_one(&std::hash::RandomState::new(), 0) as u32);
    let mut command_line = command_line.to_owned();
    if let Some(serial) = records {
        let with_records = format!("{SHOW_REPORT} records={serial:08x}");
        command_line = command_line.replacen(SHOW_REPORT, &with_records, 1);
    }
    let has_installer = command_line.split(' ').any(|option| option == IN_MEMORY);
    let config = |packs| {
        let config = limine_config(&command_line, packs)?;
        match has_installer {
            true => add_installer(config, &command_line, packs),
            false => Ok(config),
        }
    };
    let mut bytes = image(build, has_installer, config)?.bytes;
    if let Some(serial) = records {
        stick::add_records(&mut bytes, serial)?;
    }
    fs::write(iso, bytes).map_err(|e| format!("could not write {}: {e}", iso.display()).into())
}

/// What tells Limine which packs of files to load, and windrost what to do.
fn limine_config(command_line: &str, packs: usize) -> Result<Vec<u8>> {
    let mut config = String::from_utf8(read(&root().join("limine.conf"))?)?;
    if !command_line.is_empty() {
        config += &format!("    cmdline: {command_line}\n");
    }
    for index in 0..packs {
        config += &format!("    module_path: boot():/boot/archivos/{index}\n");
    }
    Ok(config.into_bytes())
}

/// Another entry in the menu, which is then shown for a while: the first one starts on its own.
fn add_installer(config: Vec<u8>, command_line: &str, packs: usize) -> Result<Vec<u8>> {
    const AT_ONCE: &str = "timeout: 0\n";
    let mut config = String::from_utf8(config)?;
    if !config.starts_with(AT_ONCE) {
        return Err("limine.conf does not start with its timeout".into());
    }
    // `.github/install.py` chooses the other one.
    config.replace_range(..AT_ONCE.len(), "timeout: 5\ndefault_entry: 1\n");
    config = config.replacen(
        "/windrost\n",
        "/windrost (no toca los discos / uses no disk)\n",
        1,
    );
    config += "\n/Instalar windrost / Install windrost\n";
    config += "    protocol: limine\n    path: boot():/boot/kernel.elf\n";
    // It says which commit it is, as the other one.
    let mut options = vec![INSTALL];
    options.extend(
        command_line
            .split(' ')
            .filter(|option| option.starts_with("commit=")),
    );
    config += &format!("    cmdline: {}\n", options.join(" "));
    for index in 0..packs {
        config += &format!("    module_path: boot():/boot/archivos/{index}\n");
    }
    config += &format!("    module_path: boot():/{INSTALLER_PACK}\n");
    Ok(config.into_bytes())
}

/// What is only used to install: what the firmware starts. See `kernel/src/fs/installation.rs`.
const INSTALLER_PACK: &str = "boot/installer";

struct Bootable {
    bytes: Vec<u8>,
    /// How many packs of files it has.
    packs: usize,
    /// Where `limine.conf` is.
    config: u64,
}

/// `config` gives `limine.conf` for that many packs of files.
fn image(
    build: &Build,
    has_installer: bool,
    config: impl FnOnce(usize) -> Result<Vec<u8>>,
) -> Result<Bootable> {
    let limine = root().join("third_party/limine");
    if !limine.exists() {
        return Err("missing Limine: run «cargo xtask components prepare»".into());
    }
    let mut files = build.files.clone();
    files.push(digests(&files));
    let packs = packs(&files);
    let count = packs.len();
    let mut image = iso::Iso::new();
    // The first one: what is behind does not change its place.
    image.add("boot/limine/limine.conf", config(count)?);
    for (index, pack) in packs.into_iter().enumerate() {
        image.add(&format!("boot/archivos/{index}"), pack);
    }
    if has_installer {
        let start = Installed {
            destination: r"EFI:\EFI\BOOT\BOOTX64.EFI".into(),
            data: read(&limine.join("BOOTX64.EFI"))?,
        };
        for pack in self::packs(&[start]) {
            image.add(INSTALLER_PACK, pack);
        }
    }
    image.add("boot/kernel.elf", build.kernel.clone());
    for file in [
        "limine-bios.sys",
        "limine-bios-cd.bin",
        "limine-uefi-cd.bin",
    ] {
        image.add(&format!("boot/limine/{file}"), read(&limine.join(file))?);
    }
    let config = image.first_file();
    let bytes = image.build(
        "boot/limine/limine-bios-cd.bin",
        "boot/limine/limine-uefi-cd.bin",
    );
    Ok(Bootable {
        bytes,
        packs: count,
        config,
    })
}

fn run(firmware: Firmware, program: &[&str]) -> Result {
    start(firmware, || build_iso(program))
}

/// Starts the virtual machine with the generated ISO, once it is off.
fn start(firmware: Firmware, build: impl FnOnce() -> Result<PathBuf>) -> Result {
    let folder = root().join("vm");
    fs::create_dir_all(&folder)?;
    let serial_log = folder.join("serie.log");
    let name = vm_name();
    let vm = Vm {
        is_temporary: false,
        name: &name,
        folder: &folder,
        serial_log: &serial_log,
        megabytes: RUN_MEMORY_MEGABYTES,
        processors: processors(Firmware::Bios),
    };

    if !vm.exists()? {
        vm.create()?;
    } else if vm.is_on()? {
        // While on, the ISO is locked. The disk survives the cut: at most
        // the last second's worth is lost.
        vm.power_off()?;
        wait_off(&vm)?;
    }
    let iso = build()?;
    // The disk is kept from one run to the next.
    let disk = folder.join("disco.vhd");
    enlarge_disk(Some(&vm), &disk)?;
    if !disk.exists() {
        vbox::create_disk(&disk, DISK_MEGABYTES)?;
        disk::allow_format(&disk)?;
    }
    vm.configure(&iso, Some(&disk), firmware, true)?;
    vm.plug_sound(None)?;
    vm.plug_usb()?;
    vm.offer_clipboard()?;
    vm.start("gui")?;
    println!("Serial port: {}", serial_log.display());
    Ok(())
}

/// Makes a disk for a machine made by hand, which windrost will format the first time.
fn new_disk(path: &Path) -> Result {
    if path.exists() {
        return Err(format!("{} already exists", path.display()).into());
    }
    if path.extension().is_none_or(|extension| extension != "vhd") {
        return Err("the name of the disk has to end in .vhd".into());
    }
    let path = std::path::absolute(path)?;
    vbox::create_disk(&path, DISK_MEGABYTES)?;
    disk::allow_format(&path)?;
    println!("{}", path.display());
    Ok(())
}

/// Disks from earlier versions were smaller. Their contents move to one of the current size,
/// and they are kept under another name.
fn enlarge_disk(vm: Option<&Vm>, disk: &Path) -> Result {
    let new = disk.with_extension("nuevo.vhd");
    if !disk.exists() && new.exists() {
        // It was cut right between the two renames.
        return vbox::move_disk(&new, disk);
    }
    // The file carries 512 bytes on top of the contents.
    let megabytes = match fs::metadata(disk) {
        Ok(data) => data.len() >> 20,
        Err(_) => return Ok(()),
    };
    if megabytes >= DISK_MEGABYTES as u64 {
        return Ok(());
    }
    let name = disk.file_stem().and_then(|name| name.to_str());
    let old = disk.with_file_name(format!("{}-{megabytes}.vhd", name.unwrap_or("disco")));
    if old.exists() {
        return Err(format!("{} already exists: rename it", old.display()).into());
    }
    if new.exists() {
        // Whatever was left half-done. It may not be in VirtualBox's list.
        let _ = vbox::forget_disk(&new);
        fs::remove_file(&new)?;
    }
    println!("The disk goes from {megabytes} to {DISK_MEGABYTES} MB…");
    if let Some(vm) = vm {
        vm.remove_disk()?;
    }
    vbox::create_disk(&new, DISK_MEGABYTES)?;
    if !disk::grow(disk, &new)? {
        println!("Not a windrost disk: starting with an empty one");
        disk::allow_format(&new)?;
    }
    vbox::move_disk(disk, &old)?;
    vbox::move_disk(&new, disk)?;
    println!("The previous one stays at {}", old.display());
    Ok(())
}

fn wait_off(vm: &Vm) -> Result {
    let start = Instant::now();
    loop {
        // While the window closes, VirtualBox may reject the query.
        let busy = vm.is_on().and_then(|on| Ok(on || vm.is_locked()?));
        if let Ok(false) = busy {
            return Ok(());
        }
        // With the disk of the computer busy, VirtualBox takes long to close it.
        if start.elapsed() > Duration::from_secs(60) {
            busy?;
            return Err(format!("the machine {} does not shut down", vm.name).into());
        }
        thread::sleep(Duration::from_millis(200));
    }
}

struct Scenario<'a> {
    name: &'a str,
    firmware: Firmware,
    command_line: &'a str,
    disk: bool,
    /// With a network card and Internet access.
    network: bool,
    /// What is typed, and after which serial-port text.
    keys: &'static [(&'static str, &'static str)],
    /// Texts that must appear on the serial port. The last one ends the test.
    expected: &'static [&'static str],
}

const SCENARIOS: [Scenario; 202] = [
    Scenario {
        name: REPORT_UNPLUGGED,
        firmware: Firmware::Efi,
        command_line: "memory report commit=probando",
        disk: true,
        network: false,
        keys: &[
            ("HAZ UNA FOTO", "<sacar>"),
            (
                "Registros: ya no está la memoria USB",
                "<meter report-unplugged-stick>",
            ),
            (r"D:\registro-2.txt", "<esperar 2000><esc>"),
        ],
        expected: &[
            r"Registros: se guardan en D:\registro-1.txt",
            "USB: D: ya no está",
            r"Registros: se guardan en D:\registro-2.txt",
            "Se apaga porque has pulsado Esc",
            "Apagando.",
        ],
    },
    Scenario {
        name: REPORT,
        firmware: Firmware::Efi,
        command_line: r"memory report commit=probando run=C:\Pruebas\hola.exe",
        disk: true,
        network: false,
        keys: &[("HAZ UNA FOTO", "a<foto report-screen><intro>")],
        expected: &[
            "windrost probando",
            "PCI: ",
            r"Registros: se guardan en D:\registro-1.txt",
            "Registros: guardados",
            "Teclado PS/2: funciona",
            "[código de salida: 0x0]",
            "[ok] programas completados",
        ],
    },
    Scenario {
        name: MEMORY_UNTOUCHED,
        firmware: Firmware::Bios,
        command_line: r"memory run=C:\Pruebas\hola.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "Disco: en memoria, y los del ordenador no se tocan",
            "Disco: C:",
            "Archivos del sistema actualizados",
            "USB: xHCI",
            "[código de salida: 0x0]",
            "[ok] programas completados",
        ],
    },
    Scenario {
        name: "memory-disk",
        firmware: Firmware::Efi,
        command_line: "memory prueba=disco",
        disk: false,
        network: false,
        keys: &[],
        expected: &[
            "Disco: en memoria, y los del ordenador no se tocan",
            "[ok] pruebas completadas",
        ],
    },
    // As in the computers that no longer have the PIT running.
    Scenario {
        name: "acpi-clock",
        firmware: Firmware::Bios,
        command_line: "no-pit prueba=nucleo",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "Temporizador: sin el PIT, medido con el reloj de ACPI",
            "[ok] pruebas completadas",
        ],
    },
    foreign_disks(FOREIGN_DISKS[0]),
    foreign_disks(FOREIGN_DISKS[1]),
    foreign_disks(FOREIGN_DISKS[2]),
    // What Windows answers. The machine has the registers if this computer does.
    Scenario {
        name: "avx",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\avx.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "avx: true",
            "xsave y avx: [true, true]",
            "registros activos: 0x7",
            "sin AVX: (0, 0) (1, 3)",
            "ponerlos: 0",
            "sitios: [(256, 160), (416, 256), (0, 256)]",
            "máscara: (1, 3)",
            "ponerla: 1 (1, 7)",
            "copiar: 1",
            "copiado: 1234 (1, 7)",
            "copiar sin sitio: 0",
            "cada hilo con los suyos: true",
            "tras una excepción: [77, 77, 77, 77]",
            "los ha visto: 77",
            "cambiados: [78, 78, 78, 99]",
            "otro hilo: 1 4321 true",
            "AVX: todo bien",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: CPP_LIBRARY,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\msvcp.exe",
        disk: true,
        network: false,
        keys: &[],
        // The rest is checked by `compare_saved`.
        expected: &["zeta(3): 1.202056903160", PROGRAMS_DONE],
    },
    Scenario {
        name: REGISTRY,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\registro.exe;C:\Pruebas\registro.exe rounds",
        disk: true,
        network: false,
        keys: &[],
        // The rest is checked by `compare_saved`.
        expected: &["en memoria: 2904", "en el disco: 2904", PROGRAMS_DONE],
    },
    Scenario {
        name: TYPES,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\tipos.exe all",
        disk: true,
        network: false,
        keys: &[],
        // The rest is checked by `compare_saved`.
        expected: &[
            "de uno que no está: 800A0035",
            "potencia: 80070057",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: JOBS,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\trabajos.exe",
        disk: true,
        network: false,
        keys: &[],
        // The rest is checked by `compare_saved`.
        expected: &["frenado: true", PROGRAMS_DONE],
    },
    Scenario {
        name: CONFINED,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\confinado.exe",
        disk: true,
        network: false,
        keys: &[],
        // The rest is checked by `compare_saved`.
        expected: &["-- fin", PROGRAMS_DONE],
    },
    Scenario {
        name: REVOKED,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\revocacion.exe",
        disk: true,
        network: true,
        keys: &[],
        // The rest is checked by `compare_saved`.
        expected: &["confianza de lo de Microsoft: 0x0", PROGRAMS_DONE],
    },
    Scenario {
        name: MODEL,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\enriquecido.exe compare modelo;C:\Pruebas\enriquecido.exe compare modelo2;C:\Pruebas\enriquecido.exe compare servicios",
        disk: true,
        network: false,
        keys: &[],
        expected: &["-- por nombre", PROGRAMS_DONE],
    },
    Scenario {
        name: "reg",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Windows\System32\reg.exe add HKCU\Software\prueba\uno /v n /t REG_DWORD /d 42;C:\Windows\System32\reg.exe add HKCU\Software\prueba /v v /t REG_MULTI_SZ /d a\0b;C:\Windows\System32\reg.exe query HKCU\Software\prueba /s /z;C:\Windows\System32\reg.exe export HKCU\Software\prueba C:\Pruebas\p.reg;C:\Windows\System32\reg.exe delete HKCU\Software\prueba /f;C:\Windows\System32\reg.exe query HKCU\Software\prueba;C:\Windows\System32\reg.exe import C:\Pruebas\p.reg;C:\Windows\System32\reg.exe query HKCU\Software\prueba /s /f 42;C:\Windows\System32\reg.exe copy HKCU\Software\prueba HKCU\Software\otra;C:\Windows\System32\reg.exe compare HKCU\Software\prueba HKCU\Software\otra /s",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "    v    REG_MULTI_SZ (7)    a\\0b",
            "    n    REG_DWORD (4)    0x2a",
            "ERROR: El sistema no ha podido encontrar la clave o el valor del Registro",
            "Fin de la búsqueda: 1 coincidencias encontradas.",
            r"< Clave: HKEY_CURRENT_USER\Software\prueba\uno",
            "Resultado comparado: diferente",
            "[código de salida: 0x2]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "regedit",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\registro.exe regedit",
        disk: true,
        network: false,
        keys: &[
            (
                "editor abierto",
                "<foto regedit-abierto><tab><abajo><abajo><abajo><abajo><intro><foto regedit-cadena>cambiado<intro><arriba><intro><foto regedit-numero>ff<intro><abajo><f2>Nombre<intro><foto regedit-valores><arriba><arriba><supr><foto regedit-borrar><intro><mayús+tab><alt+e>n<foto regedit-menu>c<foto regedit-nueva>Delta<intro><alt+d>HKCU/Software/mi-os-regedit/Gamma<intro><f2>Omega<intro><alt+d>HKCU<intro><ctrl+f>aguja<foto regedit-buscar><intro><foto regedit-encontrado><f3><foto regedit-siguiente><f5><alt+d>HKCU/Software/mi-os-regedit/Alfa<intro><supr><intro><alt+d>HKCU/Software/mi-os-regedit<intro><ir 780,114><clic><ir 600,400><derecho><foto regedit-orden><esc><alt+f4>",
            ),
            ("pregunta: true", "<foto regedit-pregunta><intro>"),
        ],
        expected: &[
            "editor cerrado: exit code: 0",
            "\"Número\"=dword:000000ff",
            "\"Nombre\"=\"cambiado\"",
            r"[HKEY_CURRENT_USER\Software\mi-os-regedit\Delta]",
            // The one that changed name had been created by the other program, and that does not count as
            // a change of its own.
            "mi-os-regedit\\Omega\n| creación: <now> C:\\Pruebas\\registro.exe  WINDROST\\usuario\n| último cambio: <now> C:\\Pruebas\\registro.exe",
            r#"de vuelta: (["Beta", "Delta", "Omega"], 259) ([("Bytes", 3, 4), ("Nombre", 1, 18), ("Número", 4, 4), ("Varios", 7, 18)], 259)"#,
            r#"importado: ["Beta", "Delta", "Omega"]"#,
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "firewall",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\cortafuegos.exe",
        disk: true,
        network: true,
        keys: &[(
            "firewall abierto",
            "<foto firewall-abierto><ctrl+n>Juego<alt+l>7777<foto firewall-nueva><intro><foto firewall-reglas><alt+f4>",
        )],
        expected: &[
            "propio: None",
            "añadir: Aceptar",
            "prohibido: Some(10013)",
            "anotado: true",
            "sin la regla se prohíbe: false",
            "quitar: Reglas eliminadas: 1.",
            "red guardada: true",
            "en la pública se prohíbe: false",
            "es privada: true",
            "en la privada se prohíbe: true",
            "sin firewall se prohíbe: false",
            "red nueva: true",
            "la nueva es privada: false",
            "redes: Red, Red 2",
            "la de antes es privada: true",
            "en-US, es-ES: Turn the firewall off",
            "es-ES, en-US: Desactivar el firewall",
            "firewall cerrado: exit code: 0",
            "Nombre de regla:                      Juego",
            "Puerto local:                         7777",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: FONTS,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\fuentes.exe",
        disk: true,
        network: false,
        keys: &[(
            "visor abierto",
            "<foto fuentes-archivo><ctrl+f>calibri<foto fuentes-muestra><ctrl+2><foto fuentes-caracteres><ctrl+3><foto fuentes-detalles><alt+f4>",
        )],
        expected: &[
            FONT_FAMILIES,
            "Calibri: Calibri, mide como Carlito: true, línea de 39",
            "Cambria: Cambria, mide como Caladea: true, línea de 37",
            "Georgia: Georgia, mide como Gelasio: true, línea de 36",
            "sin alguna letra del español: []",
            "espacio que no se parte: true",
            "no son los del Mac: true",
            "faltan: \"ªº\"",
            "Gentium Plus: Gentium Plus",
            "DirectWrite: [true, true, true, true, true, false]",
            "GDI+: [true, true, true, true, true, false]",
            "licencias: 18",
            "no es una fuente: Some(11)",
            "instalar: Some(0)",
            "está: true",
            "otra vez: Some(12)",
            "quitar: Some(0)",
            "sigue: false",
            "quitar una del sistema: Some(14)",
            "fuera de la carpeta: Some(14)",
            "visor cerrado: 0",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "image-viewer",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\image_viewer.exe",
        disk: true,
        network: false,
        keys: &[
            ("empty in English", "<foto viewer-empty>"),
            ("zoomed", "<foto viewer-zoom>"),
            ("in the dark", "<foto viewer-dark>"),
            ("video stopped", "<foto viewer-video>"),
            ("a broken one", "<foto viewer-broken>"),
        ],
        expected: &[
            "English: Image viewer",
            "Spanish: Visor de imágenes",
            "closed when starting: 40 times",
            "it is opened: true",
            "under the pointer it stays: true",
            "it is larger: true",
            "whole again",
            "light: true, dark: true",
            "2.gif · 2/4 moves",
            "2.gif · 2/4 stops: true",
            "3.png · 3/4 moves",
            "3.png · 3/4 stops: true",
            "blue on the right: true",
            "the video plays",
            "the video stops: true",
            "the video zooms",
            "after the last one, the first one",
            "in a hurry: 20 times",
            "without the one deleted: true",
            "it goes on: true",
            "viewer closed",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: SETTINGS,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\ajustes.exe",
        disk: true,
        network: false,
        keys: &[
            ("página de la hora", "<foto ajustes-hora><tab><abajo>"),
            ("casilla del verano", "<tab> <foto ajustes-verano>"),
            ("página de la región", "<foto ajustes-region>"),
            ("formatos en inglés", "<foto ajustes-ingles>"),
            ("página de los números", "<foto ajustes-numeros>"),
            ("página de la moneda", "<foto ajustes-moneda>"),
            (
                "página del sistema",
                "<foto ajustes-acerca><tab><intro><mayús+tab><arriba><foto ajustes-vuelta><alt+f4>",
            ),
        ],
        expected: &[
            "Zona horaria | ",
            "cambia la zona: true",
            "cambia el verano: true",
            r#"Mostrar los segundos: Some("0x1") y luego Some("0x0")"#,
            r#"Mostrar la hora y la fecha: Some("0x0") y luego Some("0x1")"#,
            r#"Sincronizar al iniciar: Some("NTP") y luego Some("NoSync")"#,
            "sin red: No se encuentra time.cloudflare.com\n",
            "de fábrica: es-ES 05/04/2026 | domingo, 5 de abril de 2026 | 9:40 | 9:40:07 | \
             -1.234.567,89 | -1.234.567,89 €",
            "País o región: 217 -> ",
            "en inglés: en-US 4/5/2026 | Sunday, April 5, 2026 | 9:40 AM | 9:40:07 AM | \
             -1,234,567.89 | ($1,234,567.89)",
            "Primer día de la semana: 6 de 6",
            "Fecha corta: 4 de 4",
            "Fecha larga: 1 de 1",
            "Hora corta: 3 de 3",
            "Hora larga: 3 de 3",
            "Mañana y tarde: 3 de 3",
            "Símbolo decimal: 1 de 1",
            "Decimales: 9 de 9",
            "Separador de miles: 3 de 3",
            "Grupos de cifras: 2 de 2",
            "Signo negativo: 1 de 1",
            "Números negativos: 4 de 4",
            "Menores que uno: 1 de 1",
            "Separador de listas: 1 de 1",
            "Sistema de medidas: 1 de 1",
            "Símbolo: 3 de 3",
            "Cantidades positivas: 3 de 3",
            "Cantidades negativas: 15 de 15",
            "cambiado: es-ES 2026-04-05 | 5 de abril de 2026 | 09:40 a. m. | 09:40:07 a. m. | \
             -1 234 567.9 | -1'234'567.9 £",
            "sin cambios: 05/04/2026",
            "otra vez de fábrica: es-ES 05/04/2026 | ",
            "la segunda se cierra: exit code: 0",
            "Sistema | windrost ",
            "Licencia | GPL, versión 3 o posterior",
            "copiado: Sistema: windrost ",
            "cerrada: exit code: 0",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "msi-library",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\msi_library.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "making them:",
            "one that fails:",
            "msi library: 0 wrong",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "packages",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\paquetes.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "sin paquete: 1619",
            "mal escrita: 1605",
            "Prueba no quiere: por esto.",
            "instalar: 0",
            r#"primera: ["accion.txt", "datos", "grande.txt", "programa de prueba.exe"] ["dos.txt", "suelto.txt"]"#,
            "Número 4 [fe, ff, ff, ff]",
            "Bytes 3 [a, ff]",
            r#"claves Ok(["vacía"])"#,
            r#"tipo Some("MiOs.Prueba") Some("\"C:\\Users"#,
            "acceso directo true",
            r#"apuntado [Some("Prueba"), Some("1.0.0")"#,
            "funciona: Ok(Some(0))",
            "igual: true",
            "actualizar: 0",
            r#""programa de prueba.exe", "tres.txt"] []"#,
            "apuntado [None, None, None]",
            r#"apuntado [Some("Prueba"), Some("2.0.0")"#,
            "acción: \"Prueba-{11111111-2222-3333-4444-555555555501}\"",
            "diario: true",
            "quitar: 0",
            "quitado: [] []",
            "acceso directo false",
            "queda la carpeta: false",
            "falla: 1603",
            // What a package program does, nobody but it knows.
            r#"deshecho: ["accion.txt"] []"#,
            "otra carpeta: 0",
            "quitar con el paquete: 0",
            r#"["accion.txt"]"#,
            "con servicio: 0",
            r#"servicio Some(0) Some("STATE              : 4  RUNNING")"#,
            r#"Some("Servicio de Prueba") Some("Lo pone un paquete")"#,
            "encima: 0",
            r#"servicio Some(0) Some("STATE              : 4  RUNNING")"#,
            "quitar el del servicio: 0",
            "servicio Some(1060) None",
            "queda su programa: false",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: WITH_COREUTILS,
        firmware: Firmware::Bios,
        // `env` looks the others up in the `PATH`, and `where` says where they are.
        command_line: r"run=C:\Windows\Unix\env.exe ls C:\Windows;C:\Windows\Unix\env.exe seq 41 42;C:\Windows\System32\where.exe sort;C:\Windows\System32\gestor.exe list coreutils;C:\Windows\System32\where.exe notepad0;C:\Windows\System32\gestor.exe list notepad0;C:\Windows\System32\gestor.exe list taskman;C:\Windows\System32\taskmgr.exe --selfcheck;C:\Windows\System32\where.exe pinget;C:\Windows\System32\gestor.exe list pinget;C:\Windows\System32\winget.exe --version;C:\Windows\System32\where.exe rustyard;C:\Windows\System32\gestor.exe list rustyard;C:\Windows\Unix\rustyard.exe --version",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "Fonts",
            "Unix",
            "41\n42",
            r"C:\Windows\Unix\sort.exe",
            "[ya viene en el sistema]",
            r"C:\Windows\Unix\notepad0.exe",
            "[ya viene en el sistema]",
            "[ya viene en el sistema]",
            "\"error\":null",
            r"C:\Windows\Unix\pinget.exe",
            "[ya viene en el sistema]",
            r"System32\winget.exe --version",
            "0.",
            "[código de salida: 0x0]",
            r"C:\Windows\Unix\rustyard.exe",
            "[ya viene en el sistema]",
            "rustyard 0.",
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: WITH_BASH,
        firmware: Firmware::Bios,
        command_line: r#"run=C:\Windows\Unix\bash.exe -c "echo a-$((40+2)) b | awk '{ print $1 }' | gzip | zcat";C:\Windows\Unix\cygpath.exe -u C:\Windows;C:\Windows\Unix\git.exe init C:\Temp\r;C:\Windows\Unix\sh.exe -c "cd /tmp/r && echo x > f && git add f && git -c user.name=yo -c user.email=y commit -qm primera && git log --format=%an:%s && git status --short | wc -l""#,
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "a-42\n",
            "[código de salida: 0x0]",
            "/c/Windows\n",
            "[código de salida: 0x0]",
            "Initialized empty Git repository in C:/Temp/r/.git/",
            "[código de salida: 0x0]",
            "yo:primera\n0\n",
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "common",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\comunes.exe",
        disk: true,
        network: false,
        keys: &[
            ("ventana lista", "<foto comunes><ir 340,187><clic>"),
            (
                "elegido «canción.mp3», en total 1",
                "<mayús+abajo><mayús+abajo>",
            ),
            (
                "elegido «banco.xlsx», en total 3",
                "<foto comunes-varios><ir 340,143><clic>",
            ),
            (
                "ordenar por la columna 0",
                "<foto comunes-orden><ir 404,143><arrastrar 60,0><ir 360,118><clic>",
            ),
            ("pestaña 1", "<foto comunes-pestaña><ir 310,118><clic>"),
            (
                "pestaña 0",
                "<foto comunes-columna><ir 102,135><clic><ir 152,135><clic>",
            ),
            ("rama «Cocina»", "<abajo>"),
            ("rama «Mesa»", "<foto comunes-arbol><ir 170,155><clic>"),
            ("cambiando un nombre", "Banco<intro>"),
            ("nuevo nombre «Banco»", "<foto comunes-nombre><alt+f4>"),
        ],
        expected: &["adiós", PROGRAMS_DONE],
    },
    Scenario {
        name: "rich",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\enriquecido.exe",
        disk: true,
        network: false,
        keys: &[
            (
                "ventana lista",
                "<foto enriquecido-ventana><ir 205,293><clic>",
            ),
            ("enlace «http://ejemplo.es/uno»", "<ir 320,293><clic>"),
            ("enlace «http://ejemplo.es/dos»", "<ir 86,344><doble>"),
            ("elegido \"Final\"", "<ir 110,92><clic>"),
            ("botón «Negrita»", "<ir 326,92><clic>"),
            ("botón «Rojo»", "<ir 542,92><clic>"),
            ("botón «Centro»", "<fin><intro>nueva<mayús+inicio>"),
            (
                "elegido \"nueva\"",
                "<ctrl+c><fin> y <ctrl+v>x<ctrl+z><foto enriquecido-escrito><ir 635,92><clic>",
            ),
            (
                "guardado y leído, igual: true",
                "<ir 82,187><arrastrar 200,17><foto enriquecido-elegido>",
            ),
            ("elegido \"Este párrafo", "<ir 356,362><doble>"),
            // A word is moved to another line, and then undone.
            (
                "elegido \"nueva \"",
                "<arrastrar -236,-136><foto enriquecido-arrastrado><ctrl+z><foto enriquecido-devuelto><ctrl+y><alt+f4>",
            ),
        ],
        expected: &[
            "modelo: copiar 0x0, se puede pegar 0x0 -1",
            r#"modelo: pegar 0x0 "uno dos\rtresdos" (15, 15) (0, -1)"#,
            r#"modelo: cortar 0x0 "dos\rtresdos""#,
            "modelo: letra -1 0 (0, 0)",
            "modelo: párrafo -1 0 (0, 2)",
            r#"modelo: historia 0x0 Some("uno dos\r")"#,
            r#"modelo: pegar texto 0x0 "uno \rtresdos""#,
            "modelo: copiar nada 0x1",
            "«nueva Pan»",
            "adiós",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "common-bars",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\comunes.exe",
        disk: true,
        network: false,
        keys: &[
            ("ventana lista", "<ir 153,447><arrastrar 50,0>"),
            ("deslizador: 7", "<ir 696,442><clic><clic><ir 102,84>"),
            ("aviso emergente «Iconos»", "<foto comunes-aviso><clic>"),
            ("orden 101", "<foto comunes-iconos><ir 221,84><clic>"),
            (
                "flecha de un botón",
                "<ir 148,84><clic><ir 704,484><arrastrar 200,120>",
            ),
            ("orden 103", "<foto comunes-lista><ir 322,230><doble>"),
            ("abrir 5", "<alt+f4>"),
        ],
        expected: &["adiós", PROGRAMS_DONE],
    },
    Scenario {
        name: "common-others",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\comunes.exe others",
        disk: true,
        network: false,
        keys: &[
            (
                "ventana lista",
                "<foto comunes-otros-ventana><ir 150,85><clic><foto comunes-otros-meses><ir 297,227><clic><ir 173,178><clic>",
            ),
            (
                "días (2026, 12, 16) a (2026, 12, 16)",
                "<ir 530,93><clic><foto comunes-otros-fecha><ir 545,213><clic>",
            ),
            ("se cierra el calendario", "<ir 370,127><clic><arriba>"),
            (
                "fecha 3: true (2026, 12, 27) 17:06",
                "<ir 372,195><doble>172",
            ),
            ("dirección 172.0.2.15", "<ir 370,229><clic><ctrl+c>"),
            (
                "tecla rápida 0x243",
                "<ir 420,297><clic><fin><mayús+inicio>Documentos<intro>",
            ),
            (
                "escrito «Documentos»",
                "<foto comunes-otros-escrito><ir 530,264><clic><foto comunes-otros-iconos><abajo><abajo><intro>",
            ),
            (
                "icono «Imágenes»",
                "<ir 311,405><clic><clic><foto comunes-otros-final><alt+f4>",
            ),
        ],
        expected: &[
            "fallos: 0",
            "fecha 2: true (2026, 12, 19) 17:05",
            "adiós",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "parts",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\piezas.exe;C:\Pruebas\piezas.exe tasks;C:\Pruebas\piezas.exe shapes;C:\Pruebas\piezas.exe dialogs;C:\Pruebas\piezas.exe system;C:\Pruebas\piezas.exe console",
        disk: true,
        network: false,
        keys: &[
            // Put "Paste" before "Copy" and remove "Save".
            (
                "ventana lista",
                "<foto piezas-ventana><ir 400,85><doble><foto piezas-elegir><ir 140,238><clic><ir 470,238><clic><ir 363,303><clic><ir 470,310><clic><ir 363,335><clic><foto piezas-elegidos><ir 688,214><clic>",
            ),
            (
                "acaba de elegir",
                "<ir 762,283><clic><ir 724,169><clic><ir 480,169><clic><ir 70,277><clic><ir 475,408><clic><foto piezas-usada><alt+f4>",
            ),
            ("cuadro abierto", "<foto piezas-tareas><ir 393,433><clic>"),
            ("detalles a la vista: 1", "<foto piezas-detalles><alt+r>"),
            ("página 1", "<foto piezas-pagina><esc>"),
            ("formas listas", "<foto piezas-formas><ctrl+alt+k>"),
            ("puntero en marcha", "<foto piezas-sin-forma><alt+f4>"),
            ("colores a la vista", "<foto piezas-colores><esc>"),
            (
                "eligiendo",
                "<foto piezas-raiz>C:/<intro><foto piezas-dentro><esc>",
            ),
        ],
        expected: &[
            "barra: [100, 102, 101, 0]",
            "grupo 7: plegado 1",
            "orden del grupo 3",
            "pestaña cambiada en 1",
            "grupo 9: entero",
            "adiós",
            "cuadro cerrado: 0x0 2",
            "atajo 9: 0x4b0003",
            "forma quitada",
            "color elegido: 0 0000ff",
            "cuadro nuevo cerrado: 0x800704c7",
            "fallos de ventana: 0",
            "fallos de tareas: 0",
            "fallos de formas: 0",
            "fallos de cuadros: 0",
            "fallos de sistema: 0",
            "fallos de consola: 0",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "dialogs",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\cuadros.exe save;C:\Pruebas\cuadros.exe open",
        disk: true,
        network: false,
        keys: &[
            (
                "cuadro de guardar",
                "<ir 230,225><clic>Mis cosas<intro><foto cuadros-carpeta><intro><ir 420,557><clic>notas<intro>",
            ),
            (
                "cuadro de abrir",
                "<ir 250,399><clic><ir 420,557><clic>C:\\Pruebas<intro><esperar 1000><ir 420,295><clic><mayús+abajo><mayús+abajo><foto cuadros-varios><ir 700,592><clic>",
            ),
        ],
        expected: &[
            r"1 0x0: «C:\Users\usuario\Documents\Mis cosas\notas.txt», filtro 3",
            r"1 0x0: «C:\Pruebas|",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "dialogs-new",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\cuadros.exe new save;C:\Pruebas\cuadros.exe new open;C:\Pruebas\cuadros.exe new folder;C:\Pruebas\cuadros.exe new changes;C:\Pruebas\cuadros.exe new browse",
        disk: true,
        network: false,
        keys: &[
            (
                "cuadro nuevo de guardar",
                "<ir 285,574><clic><foto cuadros-nuevos-lista><abajo><intro><ir 400,574><clic><ir 480,574><clic><ir 420,541><clic>notas<foto cuadros-nuevos-guardar><ir 700,608><clic>",
            ),
            (
                "cuadro nuevo de abrir",
                "<ir 250,399><clic><ir 420,334><doble><foto cuadros-nuevos-abrir><esc>",
            ),
            (
                "cuadro nuevo de carpeta",
                "<ir 250,399><clic><ir 420,334><clic><foto cuadros-nuevos-carpeta><ir 683,592><clic>",
            ),
            (
                "cuadro nuevo de cambios",
                "<ir 260,574><clic>hola<ir 365,574><clic> <ir 610,574><clic><foto cuadros-nuevos-cambios><abajo><abajo><intro><ir 420,541><clic>otra<ir 700,608><clic>",
            ),
            (
                "cuadro de carpetas",
                "<ir 683,592><clic><foto cuadros-nuevos-carpetas><ir 250,399><clic><ir 420,334><clic><ir 683,592><clic>",
            ),
        ],
        expected: &[
            r"0x0
«C:\Users\usuario\Documents\notas.txt»",
            "letras 1, copia 0",
            r"0x0
«C:\Pruebas»",
            // The first folder is refused by the program, and the dialog opens again.
            "empieza, 77\nelige «C:\\Windows»\nelige «C:\\Pruebas»\n«Pruebas» «C:\\Pruebas»",
            // The typed text and keyboard stay put even if the program changes the controls.
            "control 3: marcado 1\n    control 3: marcado 0\n    control 2: se abre",
            "escrito «hola»",
            "elegido 8",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "printing",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\completas.exe print",
        disk: true,
        network: false,
        keys: &[
            ("> C:", "<foto imprimir-pagina><intro>"),
            ("página: 1", "<foto imprimir-cuadro><intro>"),
            ("imprimir: 1", "<foto imprimir-archivo><intro>"),
        ],
        expected: &[
            "página: 1 [21000, 29700] Rect { left: 1000, top: 1500, right: 1000, bottom: 1550 }",
            "imprimir: 1 0x0 1-20, 1 copias",
            "documento: Ok(())",
            r#"archivo: "Mi informe.pdf" true"#,
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "dialogs-others",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\cuadros.exe color;C:\Pruebas\cuadros.exe font;C:\Pruebas\cuadros.exe find;C:\Pruebas\cuadros.exe replace;C:\Pruebas\cuadros.exe tasks",
        disk: true,
        network: false,
        keys: &[
            (
                "cuadro de color",
                "<ir 640,300><clic><ir 625,541><clic><foto cuadros-color><ir 322,541><clic>",
            ),
            ("cuadro de letra", "<foto cuadros-letra><intro>"),
            ("cuadro de buscar", "casa<foto cuadros-buscar><intro><esc>"),
            (
                "cuadro de reemplazar",
                "casa<tab>nido<foto cuadros-reemplazar><intro><esc>",
            ),
            // The first time "Save" is pressed, the program will not let it close.
            (
                "cuadro de tareas",
                "<foto cuadros-tareas><alt+o><alt+v><alt+g><foto cuadros-tareas-elegido><alt+g>",
            ),
        ],
        expected: &[
            "1 «Segoe UI»",
            "«casa» «»",
            "«casa» «nido»",
            "cuadro cerrado",
            "tareas: 0x0 100 201 1",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "normal",
        firmware: Firmware::Bios,
        command_line: "",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "¡Hola, mundo, desde kernel32.dll!",
            "cargo xtask gestor install brush",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: DESKTOP,
        firmware: Firmware::Bios,
        command_line: "",
        disk: true,
        network: false,
        keys: &[
            (
                r"> C:\Windows\RustShell\rust-shell.exe",
                "<esperar 8000><foto escritorio-recien><win><esperar 1500><foto escritorio-menu>terminal<esperar 1000><foto escritorio-inicio><intro>",
            ),
            (r"C:\>", "echo hola desde su ventana<intro>"),
            // When the menu closes, the keyboard returns to the previous window.
            (
                "\nhola desde su ventana",
                "<foto escritorio-consola><win><esperar 1500><esc><esperar 1500>echo de vuelta<intro>",
            ),
            // The desktop menu, which does not cover the console, a folder's menu, renaming it
            // and what is highlighted on hover.
            (
                "\nde vuelta",
                "<ir 1000,700><derecho><esperar 1000><foto escritorio-esquina><esc><ir 400,300><clic>exit<intro><esperar 1500><ir 300,100><derecho><esperar 1000><foto escritorio-derecho><arriba><arriba><arriba><arriba><arriba><arriba><arriba><arriba><derecha><intro><esperar 2000><ir 60,155><esperar 500><foto escritorio-encima><derecho><esperar 1000><foto escritorio-carpeta><arriba><arriba><intro><esperar 1000>Cosas<foto escritorio-nombre><intro><esperar 1500><f2><esperar 1000>Mis cosas<intro><esperar 1500><foto escritorio-nombrada><derecho><esperar 1000><abajo><abajo><intro>",
            ),
            (
                r"Desktop\Mis cosas>",
                "echo hola> carta.txt<intro>exit<intro>",
            ),
            // Copy and paste alongside, compress, create a shortcut, cut the copy and paste it
            // in the folder, and the properties of the folder and of the shortcut.
            (
                "carta.txt",
                "<esperar 2000><ir 60,155><derecho><esperar 1000><abajo><abajo><abajo><abajo><intro><esperar 500><ctrl+v><esperar 2000><ir 60,155><derecho><esperar 1000><arriba><arriba><arriba><arriba><arriba><intro><esperar 2000><ir 60,155><derecho><esperar 1000><arriba><arriba><arriba><arriba><intro><esperar 1500><foto escritorio-copias><ir 60,250><clic><ctrl+x><esperar 500><ir 60,155><derecho><esperar 1000><foto escritorio-pegar><arriba><arriba><arriba><arriba><arriba><arriba><intro><esperar 2000><ir 60,155><derecho><esperar 1000><arriba><intro><esperar 2500><foto escritorio-propiedades><esc><esperar 1000><ir 60,345><derecho><esperar 1000><arriba><intro><esperar 2500><foto escritorio-acceso><esc><esperar 1000><ir 300,100><derecho><esperar 1000><arriba><arriba><arriba><arriba><arriba><intro>",
            ),
            (r"Desktop>", "dir /b /s<intro>exit<intro>"),
            (
                "\\Mis cosas - copia\\carta.txt",
                "<esperar 2000><ir 300,100><derecho><esperar 1000><arriba><arriba><arriba><derecha><abajo><esperar 500><foto escritorio-efectos><intro><esperar 1000><derecho><esperar 1000><arriba><arriba><intro><esperar 1500><foto escritorio-tiempo><esc><esperar 1000><ir 647,744><esperar 500><foto escritorio-barra><win><esperar 1500><ir 400,280><esperar 500><foto escritorio-anclado>terminal<esperar 1000><intro>",
            ),
            // Its settings, in the user's folder. The other terminal has already written that, and this
            // one is still opening.
            (
                r"C:\>",
                r"<esperar 3000>dir /b %LOCALAPPDATA%\RustShell<intro>",
            ),
        ],
        expected: &[
            "\nhola desde su ventana",
            "\nde vuelta",
            "\\Mis cosas - copia\\carta.txt",
            "\ndesktop-effects.json",
        ],
    },
    Scenario {
        name: DESKTOP_SETTINGS,
        firmware: Firmware::Bios,
        command_line: "",
        disk: true,
        network: false,
        keys: &[
            (
                r"> C:\Windows\RustShell\rust-shell.exe",
                "<esperar 8000><ir 889,744><clic><esperar 1500><foto network-off><esc><esperar 500><win><esperar 1500>configuraci<esperar 1500><foto reloj-buscar><intro><esperar 2500><foto reloj-ajustes><tab><tab><tab><tab> <esperar 1500><foto reloj-segundos><tab> <esperar 4000><foto reloj-permiso><izquierda><intro><esperar 8000><foto reloj-sin-red><intro><esperar 2000><foto reloj-internet> <esperar 4000><izquierda><intro><esperar 4000><alt+f4><esperar 1000><ir 400,744><derecho><esperar 1000><foto reloj-menu><esc><esperar 500><win><esperar 1500>terminal<esperar 1000><intro>",
            ),
            (
                r"C:\>",
                r"reg query HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced<intro><esperar 1500>w32tm /query /status<intro>",
            ),
        ],
        expected: &["ShowSecondsInSystemClock", "0x1", "Al encender: no"],
    },
    Scenario {
        name: TIME_STARTUP,
        firmware: Firmware::Bios,
        command_line: "",
        disk: true,
        network: true,
        keys: &[
            (
                r"> C:\Windows\RustShell\rust-shell.exe",
                "<esperar 8000><ir 889,744><clic><esperar 1500><foto network-on><esc><esperar 500><win><esperar 1500>terminal<esperar 1000><intro>",
            ),
            (
                r"C:\>",
                "sudo w32tm /config /syncfromflags:manual /manualpeerlist:10.0.2.2:41231<intro><esperar 5000><izquierda><intro><esperar 4000>reboot<intro>",
            ),
            ("Reiniciando.", "<esperar 100>"),
            (
                r"> C:\Windows\RustShell\rust-shell.exe",
                // What it waits for is already there from the first time.
                "<esperar 20000><win><esperar 1500>terminal<esperar 1000><intro><esperar 5000>w32tm /query /status<intro>",
            ),
        ],
        expected: &[
            "Al encender: sí",
            "Reiniciando.",
            "Última vez: 14/03/2031 10:",
        ],
    },
    Scenario {
        name: TASKBAR,
        firmware: Firmware::Bios,
        command_line: "",
        disk: true,
        network: false,
        keys: &[
            (
                r"> C:\Windows\RustShell\rust-shell.exe",
                "<esperar 8000><win><esperar 1500>terminal<esperar 1000><intro>",
            ),
            (
                r"C:\>",
                "echo la primera<intro><esperar 1000><win><esperar 1500>terminal<esperar 1000><intro><esperar 3000>echo la segunda<intro>",
            ),
            // The task manager, from the menu of the taskbar and with the keys, and the settings.
            (
                "\nla segunda",
                r"<foto barra-dos><ir 559,744><clic><esperar 1000><foto barra-elegir><ir 200,744><derecho><esperar 1000><foto barra-menu><arriba><arriba><intro><esperar 8000><foto barra-tareas><ir 400,300><ctrl+mayús+esc><esperar 2500><foto barra-tareas-otra><alt+f4><esperar 2000><win><esperar 1500>administrador<esperar 1000><foto barra-tareas-buscar><intro><esperar 8000><foto barra-tareas-inicio><alt+f4><esperar 2000><win><esperar 1500>bloc<esperar 1000><intro><esperar 5000><foto barra-notas><alt+f4><esperar 2000><ir 200,744><derecho><esperar 1000><arriba><intro><esperar 2500><foto barra-ajustes><alt+f4><esperar 1500><ir 400,300><clic><esperar 500>reg query HKCU\Software\RustShell\Taskbar<intro>",
            ),
        ],
        expected: &["\nla segunda", "AutoHide", "ShowHiddenIcons"],
    },
    Scenario {
        name: TRAY,
        firmware: Firmware::Bios,
        command_line: "",
        disk: true,
        network: false,
        keys: &[
            (
                r"> C:\Windows\RustShell\rust-shell.exe",
                "<esperar 8000><win><esperar 1500>terminal<esperar 1000><intro>",
            ),
            (r"C:\>", r"C:\Pruebas\notification-area.exe<intro>"),
            // Its tip, and the notice that a click shows.
            (
                "iconos puestos",
                "<esperar 1000><ir 783,744><esperar 1500><foto notification-area-icons><clic><esperar 1500><foto notification-area-notice><ir 800,660><clic>",
            ),
            (
                "icono 1: 0x405",
                "<esperar 500><ir 809,744><clic><esperar 500><derecho><esperar 1500><ir 835,744><clic>",
            ),
            // The one behind the arrow, that ends the program without taking its icons away.
            (
                "quitar otra vez 3: 0",
                "<esperar 1000><ir 758,744><clic><esperar 1500><foto notification-area-arrow><ir 758,690><clic>",
            ),
            (
                "icono 6: 0x202",
                "<esperar 2500><foto notification-area-end>",
            ),
        ],
        expected: &[
            "quitar sin poner 1: 0",
            "poner 6: 1",
            "sitio de otro: 0x80004005",
            "icono 1: 0x201\nicono 1: 0x202\navisar 1: 1",
            "icono 1: 0x402",
            "icono 1: 0x405",
            "icono 2: 0x202\ncambiar 2: 1\nicono 2: 0x400",
            "icono 2: 0x205\nicono 2: 0x7b",
            "quitar 3: 1",
            "\nfin",
        ],
    },
    Scenario {
        name: DESKTOP_BIN,
        firmware: Firmware::Bios,
        command_line: "",
        disk: true,
        network: false,
        keys: &[
            (
                r"> C:\Windows\RustShell\rust-shell.exe",
                "<esperar 8000><win><esperar 1500>terminal<esperar 1000><intro>",
            ),
            // What another program makes, renames and deletes is seen without doing anything.
            (
                r"C:\>",
                r"<ir 400,42><arrastrar 185,140>cd /d %USERPROFILE%\Desktop<intro>echo hola> carta.txt<intro>mkdir Cosas<intro>echo creados<intro>",
            ),
            (
                "\ncreados",
                "<esperar 2500><foto cubo-creados>ren carta.txt nota.txt<intro>rmdir Cosas<intro>echo cambiados<intro>",
            ),
            // To the bin with the keyboard, and from it to its place.
            (
                "\ncambiados",
                "<esperar 2500><foto cubo-cambiados><ir 60,155><clic><esperar 500><supr><esperar 3000><foto cubo-lleno><ir 60,60><doble><esperar 4000><foto cubo-abierto><ir 79,129><derecho><esperar 1000><foto cubo-restaurar><abajo><intro><esperar 2500><foto cubo-restaurado><alt+f4><esperar 1500><ir 60,155><clic><esperar 500><foto cubo-vuelve><supr><esperar 2500><ir 60,60><derecho><esperar 1000><foto cubo-menu><abajo><abajo><intro><esperar 2000><foto cubo-vaciar><intro><esperar 2500><foto cubo-vacio>",
            ),
        ],
        expected: &["\ncreados", "\ncambiados"],
    },
    Scenario {
        name: DESKTOP_DRAG,
        firmware: Firmware::Bios,
        command_line: "",
        disk: true,
        network: false,
        keys: &[
            (
                r"> C:\Windows\RustShell\rust-shell.exe",
                "<esperar 8000><win><esperar 1500>terminal<esperar 1000><intro>",
            ),
            (
                r"C:\>",
                r"<ir 400,42><arrastrar 185,300>mkdir \Cosas<intro>echo dentro> \Cosas\dentro.txt<intro>cd /d %USERPROFILE%\Desktop<intro>echo hola> carta.txt<intro>mkdir Carpeta<intro>echo creados<intro>",
            ),
            (
                "\ncreados",
                // The file, to the folder that is above it.
                r"<esperar 2500><foto arrastre-creados><ir 54,228><arrastrar 0,-96><esperar 4000><foto arrastre-carpeta><ir 600,660><clic>if exist Carpeta\carta.txt if not exist carta.txt echo movida<intro>",
            ),
            (
                "\nmovida",
                // Apart, so that the icons are seen.
                r"start arke C:\Cosas<intro><esperar 12000><ir 600,38><arrastrar 130,0><esperar 1000><ir 218,459><clic><esperar 3000><foto arrastre-arke><ir 490,152><arrastrar -436,268><esperar 5000><foto arrastre-traido><ir 600,710><clic>if exist dentro.txt if not exist \Cosas\dentro.txt echo traida<intro>",
            ),
            (
                "\ntraida",
                r"<esperar 1000><ir 54,132><arrastrar 546,68><esperar 5000><foto arrastre-llevado><ir 600,710><clic>if exist \Cosas\Carpeta\carta.txt if not exist Carpeta echo llevada<intro>",
            ),
            (
                "\nllevada",
                // To the Recycle Bin.
                r#"<esperar 1000><ir 54,420><arrastrar 0,-380><esperar 5000><foto arrastre-papelera><ir 600,710><clic>if not exist dentro.txt dir /s /a /b C:\$Recycle.Bin | find ".txt" && echo reciclada<intro>"#,
            ),
        ],
        expected: &[
            "\ncreados",
            "\nmovida",
            "\ntraida",
            "\nllevada",
            "\nreciclada",
        ],
    },
    Scenario {
        name: STARTUP,
        firmware: Firmware::Bios,
        command_line: "",
        disk: true,
        network: false,
        keys: &[
            (
                "abierto: 1",
                "ls 'a b' | cat > /x_1; echo $((2*3)) \\ #{}<intro>",
            ),
            ("abierto: 2", "x"),
        ],
        expected: &[
            r#"línea: "ls 'a b' | cat > /x_1; echo $((2*3)) \\ #{}\r\n""#,
            "tecla: 0x58",
            "[código de salida: 0x3]",
            "abierto: 3",
            "respuesta: true",
            "se ha cerrado sin leer ninguna tecla: no se vuelve a abrir",
            "cargo xtask gestor install brush",
        ],
    },
    Scenario {
        name: "compare",
        firmware: Firmware::Bios,
        command_line: COMPARE,
        disk: true,
        network: true,
        keys: &[],
        expected: &[PROGRAMS_DONE],
    },
    // It writes in the registry: it cannot be compared with Windows.
    Scenario {
        name: "windows-commands",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\windows_commands.exe network",
        disk: true,
        network: true,
        // What the guardian of the keys asks. The one that says no is the last one.
        keys: &[
            (
                "question 1 on",
                "<esperar 1000><foto pregunta-raiz><esperar 2500><intro>",
            ),
            ("question 2 on", "<esperar 2500><izquierda><intro>"),
            ("question 3 on", "<esperar 2500><intro>"),
            ("question 4 on", "<esperar 2500><izquierda><intro>"),
            ("question 5 on", "<esperar 2500><izquierda><intro>"),
            ("question 6 on", "<esperar 2500><izquierda><intro>"),
            ("question 7 on", "<esperar 2500><izquierda><intro>"),
            ("question 8 on", "<esperar 2500><izquierda><intro>"),
            ("question 9 on", "<esperar 2500><izquierda><intro>"),
        ],
        expected: &["lines, 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: "tab-key",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\tab_key.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &["tab key: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: "extras",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\extras.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "contexto: 0",
            "anterior: 0",
            "quitarlo: 1, 0",
            "composición: 0x0 1",
            "marco pintado: 0x0 1",
            "límites: 0x0 true",
            "oscuro: 0x0",
            "extender: 0x0",
            "desenfocar: 0x80070057",
            "esperar: 0x0",
            "temas: 0 0",
            "tema: 0, error 0x80070490",
            "animación: 0 0 0",
            "sin nombre: true",
            "precisión: [10, 1000000], 97 97",
            "tarjetas: 0 0",
            "cualquiera: 2",
            "alias m»: 266 «»",
            "from 0»: 263 «»",
            "cortado: 1, 236, 0xcc",
            r#"1, 0: Ok("")"#,
            "cortado: 1, 252, 0xcc",
            r#"1, 9: Ok("Pequeña\0")"#,
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "loose",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\sueltas.exe;C:\Pruebas\nativas.exe registry",
        disk: true,
        network: true,
        // The first button, which is the one that says yes.
        keys: &[("aviso a la vista", "<esperar 1000><intro>")],
        expected: &[
            "abrir acceso: 1 \"uno dos\"",
            "programas cargados para leerlos: bien",
            "enlaces: bien",
            "945 funciones\r\nmapas de bits: 0 mal\r\ntextos: 0 mal\r\nfechas: 0 mal",
            "compresión: 0 mal\r\ntablas: 0 mal\r\ndispersión: 0 mal\r\nárboles: 0 mal",
            "permisos: 0 mal\r\narchivos: 0 mal\r\nobjetos: 0 mal\r\nsistema: 0 mal",
            "átomos: 0 mal\r\nvariables: 0 mal\r\nimágenes: 0 mal\r\ntareas: 0 mal\r\nesperas: 0 mal",
            "varias: 0 mal\r\nprocesos: 0 mal\r\ncontextos: 0 mal\r\nrojos y negros: 0 mal",
            "citas: 0 mal\r\núltimas: 0 mal\r\nestados: 0 mal",
            "registro: 0 mal",
            "cadena del portapapeles: bien",
            "ratón fingido y última ventana activa: bien",
            "ventana de otro programa: bien",
            "ventana con forma: bien",
            "dibujos de los menús: bien",
            "atajos del registro: bien",
            "teclado en la ventana activa: bien",
            "dibujos del programa: bien",
            r#"letras: 112 ["Arial", "Arimo", "Courier New", "Cousine", "Noto Sans Symbols", "Noto Sans Symbols 2", "Segoe Fluent Icons", "Segoe MDL2 Assets", "Segoe UI", "Selawik", "Times New Roman", "Tinos"]"#,
            r#"[("Segoe UI", "Normal", 400, 4), ("Segoe UI", "Cursiva", 400, 4), ("Segoe UI", "Negrita", 700, 4)"#,
            "hay red: 1 1",
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: COMPLETED,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\completas.exe compare <server> <nul;C:\Pruebas\completas.exe own",
        disk: true,
        network: true,
        keys: &[],
        // The rest is checked by `compare_with_windows`.
        expected: &["todo bien", PROGRAMS_DONE],
    },
    Scenario {
        name: WATCHING,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\vigilancia.exe <server>",
        disk: true,
        network: true,
        keys: &[],
        // If something goes wrong, it ends with another code.
        expected: &[
            "parar: 0 1",
            "clase de otro: 0x40",
            "puesto: 1 0x0",
            "sigue activo: 0 0",
            "conexión: Some((5, true, true))",
            r#"discos: ["0 C:", "_Total"]"#,
            "volcado entero: 1 [7, 15, 3, 5, 4, 16, 9]",
            r#"escrito: "Hol→жa9""#,
            "ratón: [5, -7]",
            "sin atenderla: 1",
            "mensaje: 0 1460",
            "PNG roto: 0",
            "iconos de taskman: 1",
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "keyboard",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\teclado.exe",
        disk: true,
        network: false,
        keys: &[
            // Accents, deletion, arrows and capitals when editing a line.
            (
                "nombre: ",
                "jos´exx<atrás><atrás> pèrez<inicio><supr>J<fin> ñ@<intro>",
            ),
            // The previous line, from history.
            ("otra vez: ", "<arriba>!<intro>"),
            ("pulsa teclas", "a<arriba>€<f1><intro>"),
            ("modo terminal", "x<izquierda>ñ<supr>."),
            ("sin eco", "k<f1>"),
            ("pulsa Ctrl+C", "<ctrl+c>"),
            ("ahora sin atenderlo", "<ctrl+c>"),
        ],
        expected: &[
            r#"leído: "José pèrez ñ@\r\n""#,
            r#"leído: "José pèrez ñ@!\r\n""#,
            "tecla 0x41 Some('a') 0x20",
            r"tecla 0x26 Some('\0') 0x120",
            "tecla 0x45 Some('€') 0x29",
            r"tecla 0x70 Some('\0') 0x20",
            r#"bytes: "x\u{1b}[Dñ\u{1b}[3~""#,
            r#"posición: "\u{1b}[5;9R" [8, 4]"#,
            "_getch: [107, 0, 59]",
            "aviso de la consola: 0",
            "[código de salida: 0xc000013a]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: DIRECTWRITE,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\directwrite.exe measure C:\Windows\Fonts;C:\Pruebas\directwrite.exe;C:\Pruebas\directwrite.exe layout C:\Windows\Fonts;C:\Pruebas\directwrite.exe analyze C:\Windows\Fonts",
        disk: true,
        network: false,
        keys: &[],
        // The first part, with the numbers Windows gives with the same fonts.
        expected: &[
            "  tramo 0 3 en 0.000 17.000, tamaño 14: [2, 100, 2] 9.030 8.695 9.030 [0, 1, 2]",
            "directwrite: hecho",
            "familia Segoe UI",
            "directwrite: hecho",
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: GDIPLUS,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\gdiplus.exe;C:\Pruebas\gdiplus.exe more",
        disk: true,
        network: false,
        keys: &[],
        // What Windows gives with the same fonts.
        expected: &[
            "borde suavizado: [0, 0, 64, 128, 128, 128, 64, 0] 0xffff0000",
            "mezcla: 0xc05500aa",
            "sustituye: 0x400000ff",
            "prestado: 4 0xff00ff00",
            "región 3: [5.0, 5.0, 45.0, 40.0], de GDI 3 [5, 5, 50, 45]",
            "al revés: [1.0, -0.0, -0.0, 0.125, -2.5, -2.25]",
            "familia que no está: 14",
            "Selawik 16: 2048 2210 514 2724",
            "  \"Hola que tal, mundo\" normal: 154.0 23.3, 19 en 1",
            "  \"una\\ndos\" ajustado: 26.2 42.6, 7 en 2",
            "  trozo [36.0, 0.0, 26.0, 22.0]",
            "  se dibuja: true",
            "vuelta 5: 2x3 000055 001055 100055 101055 200055 201055",
            "al doble: ff001055 ff001055 ff101055 ff101055 ff201055 ff201055",
            "cambiada: 0xff1000ee",
            "en GDI: 0x302010 0xffffff",
            "dibujado en GDI: 0xff",
            "png: 20 iguales, 200 100 ppp",
            "bmp: (5, 4), 200 100 ppp",
            "cuadro 1 de 2: 0 0xff0000ff 0xffff0000",
            "propiedad 0x5100: 4 [10, 0, 0, 0, 20, 0, 0, 0]",
            "lo que no es una imagen: 2",
            "gdiplus: hecho",
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: LETTERS,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\directwrite.exe vertical C:\Windows\Fonts;C:\Pruebas\directwrite.exe colors C:\Windows\Fonts;C:\Pruebas\directwrite.exe woff2 C:\Windows\Fonts;C:\Pruebas\directwrite.exe sets C:\Windows\Fonts;C:\Pruebas\directwrite.exe remote C:\Windows\Fonts",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "directwrite: hecho",
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "modern",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\moderno.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "trabajo suelto: bien",
            "dos temporizadores que se cierran solos: bien",
            "temporizador a una hora: bien",
            "recibe el temporizador: bien",
            "temporizador repetido: bien",
            "temporizador parado: bien",
            "temporizador adelantado: bien",
            "avisar a los demás procesadores: bien",
            "objeto a otro hilo: bien",
            "referencia para todos los hilos: bien",
            "clase propia: bien",
            "clase quitada: bien",
            "no queda ninguna referencia: bien",
            "formatos: 1 3 [1, 13, 15, 0]",
            "ayudante de arrastrar: bien",
            r"tecla 36: 36 1'6' 1'&' 1'6' 1'¬' 0'\0'",
            r"tecla de: 800000b4 -1'´' -1'¨' -1'´' 1'{' 0'\0'",
            "pantalla: 1 12 1",
            "cuenta del hilo: 1 2 0 true",
            "la de siempre del menú: -1 20 1",
            "copia: 0 hola",
            "copia de lo que no está: 80070002",
            "moderno: hecho",
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "operations",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\operaciones.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "operaciones: hecho",
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "letters",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\letras.exe",
        disk: true,
        network: false,
        keys: &[("letras dibujadas", "<foto letras-ventana><alt+f4>")],
        expected: &[
            "espacio de no separación: bien",
            "fuente de símbolos: bien",
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "windows",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\ventanas.exe",
        disk: true,
        network: false,
        // The drawing area starts at (58, 101), after the frame, title and menu.
        keys: &[
            ("ventana lista", "ñ<ir 268,301><clic>"),
            ("suelto: 210 200", "<rueda 1>"),
            // Checkbox, button and keyboard response.
            ("rueda: 120", "<ir 90,171><clic>"),
            ("casilla: 1", "<ir 128,136><clic>"),
            ("orden: 0x1\n", "<foto mensaje><tab><intro>"),
            // The menu, with the mouse, with the keyboard and with a shortcut.
            (
                "respuesta: 7",
                "<ir 75,91><clic><ir 110,115><foto menu><clic>",
            ),
            // Alt alone marks the bar without opening anything, and from it a command is chosen.
            ("orden: 0x64", "<alt><foto menu-marcado><derecha><intro>"),
            // Down into a menu, and on leaving it back to the bar.
            ("orden: 0x66", "<alt><abajo>"),
            (
                "menú: se abre",
                "<foto menu-abierto><esc><foto menu-otra-vez>a",
            ),
            ("menú: se abre", "<alt>"),
            ("menú: sale", "<f5>"),
            ("orden: 0x10064", "<ir 298,301><derecho>"),
            ("menú suelto", "<ir 320,336><clic>"),
            // Move, resize, maximise and close.
            ("elegido: 32", "<ir 200,65><arrastrar 100,40>"),
            (
                "colocada: Rect { left: 150,",
                "<ir 545,385><arrastrar 50,-30>",
            ),
            ("right: 600,", "<ir 300,105><doble>"),
            ("tamaño: 2", "<foto maximizada><alt+f4>"),
        ],
        expected: &[
            "translúcida: (1, 128), 0",
            "naranja: 80ff Rect { left: 0, top: 0, right: 384, bottom: 241 }",
            "con el foco: true",
            "carácter: Some('ñ')",
            "botón izquierdo: 210 200",
            "menú: entra\nmenú: sale\norden: 0x66",
            "menú: entra\nmenú: se abre\nmenú: se abre\nmenú: sale\norden: 0x10064",
            "colocada: Rect { left: 150, top: 90, right: 550, bottom: 390 } 384 241",
            "colocada: Rect { left: 150, top: 90, right: 600, bottom: 360 } 434 211",
            "fondo del texto: f0f0f0",
            "tamaño: 2 1024 de [1024, 768]",
            "destruida",
            "fin: 0",
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "huge-window",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\huge_window.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "huge windows end: true, error 8",
            "still usable: true",
            "resized or untouched: true",
            "too large to resize: true, error 8",
            "still usable: true",
            "a program after it: true",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "view",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\explorador.exe view",
        disk: true,
        network: false,
        keys: &[(
            "vista lista",
            "<foto vista><ir 400,350><derecho><foto vista-fondo><esc><ir 100,125><derecho><foto vista-menu><esc><f2><foto vista-nombre>otro<intro><foto vista-otro><ir 100,107><doble><ir 100,143><arrastrar 0,-36><foto vista-movido><ir 100,143><clic><supr><foto vista-borrar><tab><intro><supr><intro><foto vista-borrado><ir 400,350><derecho><abajo><abajo><abajo><derecha><foto vista-agrupar><intro><foto vista-grupos><alt+f4>",
        )],
        expected: &[
            "lista 4: 0x0, [256, 256], tiene true, es la de antes: false",
            "ir 0x4000: 0x0, se ven 4",
            "acabar: 0x0\nquedan 0",
            "ventana: 0x0 «SHELLDLL_DefView»",
            "columnas: [\"Nombre\", \"Tamaño\", \"Tipo\", \"Fecha de modificación\", \"0x80070057\"]",
            "vaciar: 0x0\n  []",
            "  quitar: 0x0 [\"Notas\"]",
            "  ([(\"Muy pequeño (0 - 16 KB) (2)\", 0, 2), (\"Mediano (1 - 128 MB) (1)\", 2, 1), (\"Sin especificar (1)\", 3, 1)], [\"a2.txt\", \"a10.txt\", \"grande.bin\", \"Notas\"])",
            "sin grupos: 0x0 ([], [\"Notas\", \"a2.txt\", \"a10.txt\", \"grande.bin\"])",
            "pocas: 0x0 (0, [14, 10, 12])",
            "  en [(\"A - H (2)\", 0, 2), (\"I - P (1)\", 2, 1)]",
            "orden 12 -1: 0x0 [\"Notas\", \"grande.bin\", \"a10.txt\", \"a2.txt\"]",
            "otro: [\"Notas\", \"a2.txt\"] «2 elementos seleccionados»",
            "[\"a2 - copia.txt\"]",
            "creado: [\"Notas\", \"a2 - copia.txt\", \"a2.txt\", \"a10.txt\", \"b nuevo.txt\", \"grande.bin\"]",
            "elegido [\"otro\"]\nir a «otro» con 0x1001",
            "hay [\"otro\", \"a10.txt\", \"b nuevo.txt\", \"grande.bin\"]",
            "hay [\"otro\", \"b nuevo.txt\", \"grande.bin\"], elegido []",
            "carpeta: quedan 0",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: DIRECT2D,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\direct2d.exe counts;C:\Pruebas\direct2d.exe paint;C:\Pruebas\direct2d.exe contexts;C:\Pruebas\direct2d.exe drawings;C:\Pruebas\direct2d.exe svg;C:\Pruebas\direct2d.exe newer;C:\Pruebas\direct2d.exe",
        disk: true,
        network: false,
        keys: &[("dibujado: 0x0", "<foto direct2d-ventana><alt+f4>")],
        expected: &["dibujado: 0x0\nquedan 0\nfábrica: quedan 0", PROGRAMS_DONE],
    },
    Scenario {
        name: "recycle-bin",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\explorador.exe recycle-bin",
        disk: true,
        network: false,
        keys: &[
            ("ventana 1", "<foto papelera-carpeta>"),
            ("ventana 2", "<foto papelera-elegido>"),
            ("ventana 3", "<foto papelera-vacia>"),
            ("cuadro 1", "<foto papelera-propiedades><intro>"),
            ("cuadro 2", "<foto papelera-acerca><intro>"),
            ("cuadro 3", "<foto papelera-formatear><intro>"),
        ],
        expected: &[
            "vacía: (0, 0), otra vez 0x8000ffff",
            "borrar [\"dos.txt\"]: 0x0, hay (2, 9)",
            "  «carpeta» de «<raíz>», 6 bytes, true",
            "restaurar: 0x0 0x0, hay (0, 0)",
            "  carpeta\\dentro\\b.txt: Some(\"bb\")",
            "vaciar: 0x0, hay (0, 0)",
            "imagen: 0x0, 48 x 48",
            "almacén: 0x0, hay true, tamaño 5",
            "por la carpeta: 0x0 «datos.txt»",
            "preparar: 0x80070003 0x0 true",
            "enseñar un archivo: 0x0",
            "ventana 3: «Papelera de reciclaje»",
            "acerca de: 1",
            "formatear: 0xfffffffd",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "drag",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\explorador.exe drag",
        disk: true,
        network: false,
        // To the zone that accepts data, to one that does not, and one that is cancelled.
        keys: &[
            (
                "ventana lista",
                "<foto iconos><ir 120,250><arrastrar 200,0>",
            ),
            ("arrastre 1:", "<ir 120,250><arrastrar 60,40>"),
            ("arrastre 2:", "<ir 120,250><clic>"),
            ("arrastre 3:", "<alt+f4>"),
            // Replace: no and yes. Delete: no and yes.
            ("pregunta 0", "<foto pregunta><tab><intro>"),
            ("pregunta 1", "<intro>"),
            ("pregunta 2", "<foto borrar><tab><intro>"),
            ("pregunta 3", "<intro>"),
        ],
        expected: &[
            "puesto: 0x0, «texto arrastrado», «de un flujo», 0x80040064",
            "suelto: 0x0, «texto arrastrado», «de un flujo», 0x80040064",
            "vacío: 0x80040064",
            "referencias: 0",
            "entra: «texto arrastrado», se permite 3",
            "suelta: «texto arrastrado» en [320, 250]",
            "arrastre 1: 0x40100, efecto 1, quedan (0, 0)",
            "arrastre 2: 0x40100, efecto 0, quedan (0, 0)",
            "arrastre 3: 0x40101, efecto 0, quedan (0, 0)",
            "quitar: 0x0, quedan 0",
            "respuesta 0: 0, cancelado 1, «uno.txt» «dos.txt»",
            "respuesta 1: 0, cancelado 0, «uno.txt» «uno.txt»",
            "respuesta 2: 1223, cancelado 1, «uno.txt» «uno.txt»",
            "respuesta 3: 0, cancelado 0, «» «uno.txt»",
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    // Two programs, each one with its window. From one to the other: text, rich text, and a file to
    // a window that wants them, to a field inside it, to one that only takes the path and to a
    // target of OLE.
    Scenario {
        name: "drag-between",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\drag_between.exe",
        disk: true,
        network: false,
        keys: &[
            (
                "ventanas listas",
                "<esperar 1000><foto entre-antes><ir 45,40><esperar 500><arrastrar 500,0>",
            ),
            (
                "derecha campo: «dos campo uno»",
                "<esperar 2500><ir 425,150><arrastrar -200,0>",
            ),
            (
                "izquierda enriquecido: «base rico»",
                "<esperar 2500><foto entre-texto><ir 60,300><arrastrar 500,0>",
            ),
            (
                "derecha recibe 1:",
                "<esperar 2500><ir 60,300><arrastrar 500,-220>",
            ),
            (
                "en [159, 59]",
                "<esperar 2500><ir 60,300><arrastrar 0,-220>",
            ),
            (
                "izquierda campo: «C:",
                "<esperar 2500><foto entre-archivos><ir 425,40><arrastrar -300,350>",
            ),
            (
                "zona, suelta:",
                "<esperar 2500><foto entre-fin><ir 60,40><clic><esc>",
            ),
        ],
        expected: &[
            "izquierda campo: «»",
            "derecha enriquecido: «»",
            "izquierda enriquecido: «base rico», negrita true",
            r"derecha recibe 1: C:\Users\usuario\arrastrado.txt en [1",
            "archivo soltado, efecto 1",
            r"izquierda campo: «C:\Users\usuario\arrastrado.txt»",
            "zona, entra: «dos campo uno», formatos [13], archivos 0x80040064, se permite 3",
            "zona, suelta: «dos campo uno»",
            "adiós",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "controls",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\controles.exe",
        disk: true,
        network: false,
        keys: &[
            (
                "ventana lista",
                "<foto barras><ir 120,110><foto barra-encima><clic><ir 633,270><foto marco-encima><arrastrar 0,80>",
            ),
            (
                "barra 1:",
                "<ir 633,90><clic><ir 633,490><clic><ir 300,513><arrastrar 60,0><ir 90,110><mantener 900>",
            ),
            (
                "barra 0:",
                "<foto barras-fin><ir 120,235><foto lista-encima><clic><abajo>",
            ),
            (
                "lista 3: 5",
                "<foto listas><ir 290,265><clic><mayús+arriba><mayús+arriba>",
            ),
            (
                "lista 4: 4",
                "<foto listas-varios><ir 120,307><foto desplegable-encima><clic><ir 120,360><foto desplegable-abierto><clic>",
            ),
            ("desplegable 6: 2", "<foto desplegable-elegido><f4><abajo>"),
            (
                "desplegable 6: 3",
                "<intro><foto desplegable-cerrado><ir 120,357><foto texto-encima><clic><fin> m´as",
            ),
            (
                "texto 10: \"Una línea más\"",
                "<mayús+inicio><foto texto-elegido><ctrl+c><fin><ctrl+v>",
            ),
            (
                "texto 10: \"Una línea másUna línea más\"",
                "<ctrl+z><ir 300,357><clic><fin>ab",
            ),
            (
                "texto 11: \"secretoab\"",
                "<foto clave><ir 120,395><clic><fin><intro>nueva",
            ),
            (
                r#"texto 13: "Varias líneas\r\nnueva\r\nque"#,
                "<arriba><mayús+abajo><mayús+abajo><foto varias-lineas><ir 480,427><clic><ctrl+a>M",
            ),
            (
                "texto 20: \"M",
                "<foto texto-desplegable>u<f4><foto texto-desplegable-abierto><abajo>",
            ),
            ("desplegable 20: 3", "<intro><foto controles-fin><alt+f4>"),
            ("diálogo listo", "<foto dialogo>Ana<tab>1234<tab><abajo>"),
            ("cambia 202", "<tab><tab><abajo><mayús+abajo>"),
            ("cambia 204", "<tab><abajo>"),
            ("cambia 205", "<tab>Hola<intro>mundo<tab><abajo>"),
            (
                "cambia 207",
                "<tab><abajo><alt+c><f4><foto dialogo-desplegado><esc><ir 400,236><derecho><foto menu-texto><esc><alt+n><foto dialogo-lleno><intro>",
            ),
        ],
        expected: &[
            "estilo 0x10101",
            "200: \"Ana\"",
            "201: \"1234\"",
            "202: \"Málaga\"",
            r#"206: "Hola\r\nmundo""#,
            "207: \"11:00\"",
            "frutas 2",
            "color 3",
            "dos 1",
            "fin: 1",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: SIGN_IN_TEST,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\sign_in.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &["inicio de sesión terminado", PROGRAMS_DONE],
    },
    Scenario {
        name: SOUND,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\sound.exe wave;C:\Pruebas\sound.exe wasapi;C:\Pruebas\sound.exe record",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "Sonido: Intel HD Audio",
            "ondas reproducidas",
            "sonido compartido",
            "1 para grabar: Micrófono",
            "48000 Hz, 2 canales, 16 bits: cerrar mientras: 33",
            "enteros: true, silencio: true, a su ritmo: true, posición: 19200",
            "enteros: true, silencio: true, a su ritmo: true, posición: 6400",
            "enteros: true, silencio: true, a su ritmo: true, posición: 4408",
            "al parar: true, y al olvidarlo: true",
            "volumen 1, silencio: true, con cortes: false, seguido: true",
            "sonido grabado",
            PROGRAMS_DONE,
        ],
    },
    // The first card has nowhere to sound, as when it is that of the screen.
    Scenario {
        name: TWO_SOUND_CARDS,
        firmware: Firmware::Bios,
        command_line: r"two-cards run=C:\Pruebas\sound.exe dsound;C:\Pruebas\sound.exe xaudio2;C:\Pruebas\sound.exe record",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "no se usa, no tiene salidas",
            "Sonido: Intel HD Audio",
            "sonido de DirectSound",
            "partes: 10 empiezan, 10 acaban, fin: true",
            "vueltas: 9, oídas: 24000",
            "volumen antes de aplicarlo: 1, y después: 0.5",
            "medido: 1.0 de pico y 0.7 de media",
            "a 2.00 m: matriz 0.224 0.447, tono 1.1111, filtro 0.75",
            "la reverberación sigue: true, y se apaga: true",
            "fuentes al final: 0",
            "otros nombres: 4 de 4",
            "la 2.7: 1 dispositivo, Altavoces",
            "sonido de XAudio2",
            "1 para grabar: Micrófono",
            "sonido grabado",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: OLD_SOUND,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\sound.exe wave;C:\Pruebas\sound.exe wasapi;C:\Pruebas\sound.exe record",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "Sonido: AC'97",
            "ondas reproducidas",
            "sonido compartido",
            "1 para grabar: Micrófono",
            "48000 Hz, 2 canales, 16 bits: cerrar mientras: 33",
            "enteros: true, silencio: true, a su ritmo: true, posición: 19200",
            "enteros: true, silencio: true, a su ritmo: true, posición: 6400",
            "enteros: true, silencio: true, a su ritmo: true, posición: 4408",
            "al parar: true, y al olvidarlo: true",
            "volumen 1, silencio: true, con cortes: false, seguido: true",
            "sonido grabado",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: VIDEO_TEST,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\video.exe",
        disk: true,
        network: false,
        keys: &[("cambia de color", "<foto video-session>")],
        expected: &["Sonido: Intel HD Audio", "vídeo terminado", PROGRAMS_DONE],
    },
    Scenario {
        name: VIDEO_TEXTURES,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\video.exe texturas",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "una textura con el color 2",
            "vídeo terminado",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: GAME_SOUND,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\sound.exe dsound;C:\Pruebas\sound.exe xaudio2",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "Sonido: Intel HD Audio",
            "sonido de DirectSound",
            "partes: 10 empiezan, 10 acaban, fin: true",
            "vueltas: 9, oídas: 24000",
            "volumen antes de aplicarlo: 1, y después: 0.5",
            "medido: 1.0 de pico y 0.7 de media",
            "a 2.00 m: matriz 0.224 0.447, tono 1.1111, filtro 0.75",
            "la reverberación sigue: true, y se apaga: true",
            "fuentes al final: 0",
            "otros nombres: 4 de 4",
            "la 2.7: 1 dispositivo, Altavoces",
            "sonido de XAudio2",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: SOUND_FILE,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\hola.exe;C:\Windows\explorer.exe C:\Users\usuario\Music",
        disk: true,
        network: false,
        keys: &[(
            "Sonido: Intel HD Audio",
            "<esperar 6000><foto sound-file-folder><ir 200,120><doble><esperar 1500><foto sound-file-playing><esperar 5000><foto sound-file-after><alt+f4>",
        )],
        expected: &["Sonido: Intel HD Audio", PROGRAMS_DONE],
    },
    Scenario {
        name: PLAYFORGE,
        firmware: Firmware::Bios,
        command_line: r#"run=C:\Pruebas\hola.exe;"C:\Users\usuario\AppData\Local\rustyard\apps\playforge\PlayForge.exe" C:\Pruebas\h264.mp4"#,
        disk: true,
        network: false,
        keys: &[(
            "Sonido: Intel HD Audio",
            "<esperar 12000><foto playforge-video><alt+f4>",
        )],
        expected: &["Sonido: Intel HD Audio", PROGRAMS_DONE],
    },
    Scenario {
        name: PLAYFORGE_FILE,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\hola.exe;C:\Windows\explorer.exe C:\Users\usuario\Music",
        disk: true,
        network: false,
        keys: &[(
            "Sonido: Intel HD Audio",
            "<esperar 6000><ir 200,120><doble><esperar 5000><foto playforge-file-playing><esperar 6000><foto playforge-file-after><alt+f4><esperar 1000><alt+f4>",
        )],
        expected: &["Sonido: Intel HD Audio", PROGRAMS_DONE],
    },
    Scenario {
        name: DIRECT3D,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\direct3d.exe compare <nul;C:\Pruebas\direct3d.exe compile <nul;C:\Pruebas\direct3d.exe surface;C:\Pruebas\direct3d.exe parts;C:\Pruebas\direct3d.exe store;C:\Pruebas\direct3d.exe",
        disk: true,
        network: false,
        keys: &[
            (
                "en pantalla: 400x300",
                "<foto direct3d-ventana><ir 300,65><doble>",
            ),
            ("en pantalla: 1024x", "<foto direct3d-maximizada><alt+f4>"),
        ],
        expected: &[
            "triángulos dibujados",
            "objetos de la tienda: todo bien",
            // Calculated by the card, with constants from a `tbuffer`.
            "17.13 50.10 4294967000 -3",
            // The ranges of the model 5.1, one of each kind.
            "dcl_constantbuffer CB1[2:4][4], dynamicIndexed, space=1",
            "dcl_sampler S1[0:2047], mode_comparison, space=1",
            "dcl_resource_texture2d (float,float,float,float) T1[5:8], space=3",
            "dcl_uav_structured U1[1:4], 4, space=7",
            // What few use.
            "ps_5_0, firma: true",
            "dcl_resource_buffer (mixed,mixed,mixed,mixed) t2",
            "dcl_uav_typed_texture2d_rov (float,float,float,float) u1",
            "dcl_output oStencilRef",
            "dcl_resource_buffer (mixed,mixed,mixed,mixed) T0[2:2], space=0",
            "con espacios:  X3721",
            "sin final:  X3596",
            "fuera de la firma:  X4614",
            "firma a medias:  X4612",
            "sombreadores compilados",
            "por trozos: 10 de 10 en pantalla",
            "ventana cerrada",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: DIRECT3D12,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\direct3d12.exe;C:\Pruebas\direct3d12.exe model51;C:\Pruebas\direct3d12.exe model6;C:\Pruebas\direct3d12.exe window",
        disk: true,
        network: false,
        keys: &[
            (
                "en pantalla: 400x300",
                "<foto direct3d12-window><ir 300,65><doble>",
            ),
            ("en pantalla: 1024x", "<foto direct3d12-maximized><alt+f4>"),
        ],
        expected: &["Direct3D 12 terminado", "ventana cerrada", PROGRAMS_DONE],
    },
    Scenario {
        name: VULKAN,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\vulkan.exe compare <nul;C:\Pruebas\vulkan.exe",
        disk: true,
        network: false,
        keys: &[
            (
                "en pantalla: 400x300",
                "<foto vulkan-ventana><ir 300,65><doble>",
            ),
            ("en pantalla: 1024x", "<foto vulkan-maximizada><alt+f4>"),
        ],
        expected: &["triángulo dibujado", "ventana cerrada", PROGRAMS_DONE],
    },
    Scenario {
        name: OPENGL,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\opengl.exe compare <nul;C:\Pruebas\opengl.exe",
        disk: true,
        network: false,
        keys: &[
            (
                "en pantalla: 400x300",
                "<foto opengl-ventana><ir 300,65><doble>",
            ),
            ("en pantalla: 1024x", "<foto opengl-maximizada><alt+f4>"),
        ],
        expected: &["triángulo dibujado", "ventana cerrada", PROGRAMS_DONE],
    },
    Scenario {
        name: OLD_DISK,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\old_disk.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "new disk: ok",
            "Reiniciando.",
            "moved: ok",
            "deleted: ok",
            "kept: ok",
            "Reiniciando.",
            "not put back: ok",
            "Apagando.",
        ],
    },
    Scenario {
        name: SHUTDOWN[1],
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\apagado.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: SHUTDOWN_EXPECTED,
    },
    Scenario {
        name: SHUTDOWN[2],
        firmware: Firmware::Efi,
        command_line: r"run=C:\Pruebas\apagado.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: SHUTDOWN_EXPECTED,
    },
    Scenario {
        name: SHUTDOWN[3],
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\registro.exe reboot",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "sin archivos: true",
            // From a registry from before who changes it was recorded.
            "| último cambio: <2024> programa desconocido  usuario desconocido\n|     x\n\
             | creación: no se sabe\n",
            // What is of each user is set apart as soon as it is read, without waiting for a change.
            "versión: Some('3')",
            "versión: Some('3') (0, 1, 10, [104, 0, 111, 0, 108, 0, 97, 0, 0, 0])",
            "registro antiguo: 0",
            "autores al escribir: true",
            "del equipo: 0 0",
            r#"(0, "de todos")"#,
            r#"(0, "del usuario") ([".abc", ".xyz"], 259)"#,
            r#"0 (0, "de todos")"#,
            "fijas: 5 5",
            "vistas: bien",
            "archivos usados: 2",
            "tamaño contenido: true",
            "sin huecos: true",
            "se puede seguir: 0",
            r#"lista: (["volátil"], 259)"#,
            "Reiniciando.",
            "tras reiniciar: ([], 259) 21",
            "está todo: true (0, 1, 38, [])",
            // After restarting and going through several copies of the registry.
            "autores tras reiniciar: true",
            "equipo: 0",
            "ha crecido: true",
            "segundo: (0, 4, 4, [2, 0, 0, 0])",
            "cortado: 2",
            "otro proceso: 0",
            "tercera vez: (0, 1, 32, [])",
            "sigue: 23 0",
            "[ok] registro",
            "Apagando.",
        ],
    },
    Scenario {
        name: "languages",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\languages.exe compare;C:\Pruebas\languages.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "hay más de cien: true",
            "de quien lo usa: -1.234,50 | -1.234,50 € | 05/03/2026 14:07:09 | jueves, 5 de marzo de 2026 | marzo",
            "[ok] languages",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: SHUTDOWN[5],
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\hora.exe <hora>",
        disk: true,
        network: true,
        keys: &[],
        expected: &[
            "de fábrica: 0 Servidor: time.cloudflare.com | Al encender: no | Última vez: nunca",
            "a mano, mes 1: 1 2028-1-15 11:30",
            "a mano, mes 7: 1 2028-7-15 10:30",
            "y aquí: 2028-7-15 12:30",
            "imposible: 0 2028-7-15 10:30",
            "nadie: 1 10.0.2.2:1 no ha contestado qué hora es.",
            "mal: 1",
            "| Al encender: sí | Última vez: nunca",
            "red: 0 En hora. Se ha movido +",
            "ahora: 2031-3-14 9:2",
            "Reiniciando.",
            "tras reiniciar: 2031-3-14 9:",
            "| Al encender: sí | Última vez: 14/03/2031 10:2",
            "Apagando.",
        ],
    },
    Scenario {
        name: "virtualbox-window",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\virtualbox.exe window",
        disk: true,
        network: false,
        keys: WINDOW_KEYS,
        expected: WINDOW_EXPECTED,
    },
    Scenario {
        name: "sata-disk",
        firmware: Firmware::Bios,
        command_line: "prueba=disco",
        disk: true,
        network: false,
        keys: &[],
        expected: &["Disco: SATA", "[ok] pruebas completadas"],
    },
    Scenario {
        name: "efi-sata-disk",
        firmware: Firmware::Efi,
        command_line: "prueba=disco",
        disk: true,
        network: false,
        keys: &[],
        expected: &["Disco: SATA", "[ok] pruebas completadas"],
    },
    Scenario {
        name: "nvme-disk",
        firmware: Firmware::Bios,
        command_line: "prueba=disco",
        disk: true,
        network: false,
        keys: &[],
        expected: &["Disco: NVMe", "[ok] pruebas completadas"],
    },
    Scenario {
        name: "virtio-disk",
        firmware: Firmware::Bios,
        command_line: "prueba=disco",
        disk: true,
        network: false,
        keys: &[],
        expected: &["Disco: VirtIO", "[ok] pruebas completadas"],
    },
    Scenario {
        name: "virtio-network",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\red.exe",
        disk: true,
        network: true,
        keys: &[],
        expected: &["[ok] red", PROGRAMS_DONE],
    },
    Scenario {
        name: "pcnet-network",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\red.exe",
        disk: true,
        network: true,
        keys: &[],
        expected: &["[ok] red", PROGRAMS_DONE],
    },
    Scenario {
        name: "pcnet-old-network",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\red.exe",
        disk: true,
        network: true,
        keys: &[],
        expected: &["[ok] red", PROGRAMS_DONE],
    },
    Scenario {
        name: "vmsvga-window",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\virtualbox.exe window",
        disk: true,
        network: false,
        keys: WINDOW_KEYS,
        expected: WINDOW_EXPECTED,
    },
    Scenario {
        name: "vboxsvga-window",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\virtualbox.exe window",
        disk: true,
        network: false,
        keys: WINDOW_KEYS,
        expected: WINDOW_EXPECTED,
    },
    Scenario {
        name: "efi-vmsvga-window",
        firmware: Firmware::Efi,
        command_line: r"run=C:\Pruebas\virtualbox.exe window",
        disk: true,
        network: false,
        keys: WINDOW_KEYS,
        expected: WINDOW_EXPECTED,
    },
    Scenario {
        name: SHARED_CLIPBOARD,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\virtualbox.exe clipboard",
        disk: true,
        network: false,
        keys: &[
            ("copiar fuera", "<copiar Año 2027: 3 € 😀|segunda línea>"),
            ("copiar mucho fuera", "<copiar-líneas 40000>"),
            ("copiado dentro", "<pegado De dentro: ñ, 5 € 😀|otra línea>"),
            ("copiar otra vez fuera", "<copiar otra vez>"),
            (
                "copiado mucho dentro",
                "<pegado-líneas 30000><copiar-imagen 61,40>",
            ),
            ("copiar una imagen grande", "<copiar-imagen 1601,1000>"),
            ("imagen copiada dentro", "<pegada-imagen 75,30>"),
            (
                "mapa de bits copiado dentro",
                "<pegada-imagen 90,21><copiar fin>",
            ),
        ],
        expected: &[
            "copiar fuera: true",
            "se avisa: true",
            "copiar mucho fuera: true",
            "no vuelve: true",
            "copiar otra vez fuera: true",
            "copiar una imagen: true",
            "copiar una imagen grande: true",
            "lo último: true",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: SHARED_FOLDERS,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\shared_folders.exe",
        disk: true,
        network: false,
        keys: &[
            ("cambiar desde fuera", "<crear-fuera nuevo.txt=desde fuera>"),
            ("mirar desde fuera", "<fuera dentro.txt=desde dentro: ñ €>"),
            ("compartir otra", "<compartir>"),
            ("dejar de compartirla", "<no-compartir>"),
        ],
        expected: &[
            "unidades: C E Z",
            "clases: 3 4 4",
            r"E: es VBOX_trabajo, VBoxSharedFolderFS, \Device\VBoxMiniRdr\;E:\VBoxSvr\trabajo",
            "tamaño: bien",
            "leer: bien",
            "escribir: bien",
            "carpetas: bien",
            "errores: bien",
            "atributos: bien",
            "entre unidades: bien",
            "carpeta actual: bien",
            "en memoria: bien",
            "un programa: bien",
            "solo para leer: bien",
            "cambiar desde fuera: bien",
            "llega otra: bien",
            "se va: bien",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: POWER_BUTTON,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\virtualbox.exe power",
        disk: true,
        network: false,
        keys: &[
            ("pulsar el botón", "<botón>"),
            ("pulsar una vez", "<botón>"),
            ("insistir", "<botón>"),
        ],
        expected: &[
            "pregunta: no",
            "decidido: false",
            "No se apaga: un programa no ha querido.",
            "pedido: 1",
            "pregunta: sí",
            "se cuelga",
            "decidido: true",
            "aviso a la consola: 6",
            "Reiniciando.",
            "tras reiniciar: guardado al apagar",
            "pedido otra vez: 1",
            "Apagando.",
        ],
    },
    Scenario {
        name: SAVED_STATE[0],
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\virtualbox.exe saved-all <server>",
        disk: true,
        network: true,
        keys: &[
            SAVED_KEYS[0],
            SAVED_KEYS[1],
            SAVED_KEYS[2],
            SAVED_KEYS[3],
            SAVED_KEYS[4],
            SAVED_KEYS[5],
            ("mirar desde fuera", "<fuera abierto.txt=antes y después>"),
            ("copiar fuera", "<copiar copiado fuera>"),
            ("copiado dentro", "<pegado copiado dentro>"),
        ],
        expected: &[
            "sigue sonando: bien",
            "red al volver: bien",
            "poner en la grande: bien",
            "archivo de fuera: bien",
            "carpeta de fuera: bien",
            "copiar fuera: true",
            "disco: bien",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: SAVED_STATE[1],
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\virtualbox.exe saved <server>",
        disk: true,
        network: true,
        keys: SAVED_KEYS,
        expected: SAVED_EXPECTED,
    },
    Scenario {
        name: SAVED_STATE[2],
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\virtualbox.exe saved <server>",
        disk: true,
        network: true,
        keys: SAVED_KEYS,
        expected: SAVED_EXPECTED,
    },
    Scenario {
        name: SAVED_STATE[3],
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\virtualbox.exe saved <server>",
        disk: true,
        network: true,
        keys: SAVED_KEYS,
        expected: SAVED_EXPECTED,
    },
    Scenario {
        name: "clock-after-pause",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\clock_after_pause.exe",
        disk: true,
        network: false,
        keys: &[("para la máquina", "<pausa 20000>")],
        expected: &[
            "sin parar: true",
            "a mano: 1",
            "lo que ha estado parada: true",
            "otra vez: false",
            "sigue la elegida: true",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: SHUTDOWN[4],
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\zona.exe reboot",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "de fábrica: true",
            "orden: true",
            "elegir: 0 |",
            "Tokio: Tokyo Standard Time (Tokyo Standard Time), estado false, -540 -540 minutos",
            "ahora: -540",
            "biblioteca de C: 9",
            "otro proceso: -540",
            "no existe: 1 Error: no hay ninguna zona con «Marte»",
            "varias: true",
            "Nueva York sin verano: Eastern Standard Time (Eastern Standard Time), estado false, 300 300 minutos",
            "orden: 0 Eastern Standard Time_dstoff|",
            "universal: UTC (Coordinated Universal Time), estado false, 0 0 minutos",
            "Reiniciando.",
            "tras reiniciar: India Standard Time (India Standard Time), estado false, -330 -330 minutos",
            "ahora: -330",
            "[ok] zona",
            "Apagando.",
        ],
    },
    Scenario {
        name: "bios-kernel",
        firmware: Firmware::Bios,
        command_line: "prueba=nucleo",
        disk: true,
        network: false,
        keys: &[],
        expected: &["[ok] pruebas completadas"],
    },
    Scenario {
        name: "bios-user",
        firmware: Firmware::Bios,
        command_line: "prueba=usuario",
        disk: true,
        network: false,
        keys: &[],
        expected: &["[ok] pruebas completadas"],
    },
    Scenario {
        name: "bios-disk",
        firmware: Firmware::Bios,
        command_line: "prueba=disco",
        disk: true,
        network: false,
        keys: &[],
        expected: &["Disco: con DMA", "[ok] pruebas completadas"],
    },
    Scenario {
        name: "folder-dates",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\folder_dates.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "crear: [true, false]",
            "escribir: [false, false]",
            "vaciar: [false, false]",
            "leer: [false, false]",
            "cambiar el nombre: [true, false]",
            "mover: [true, true]",
            "borrar: [false, true]",
            "crear una carpeta: [true, false]",
            "más abajo: [false, true]",
            "abierta, crear: [true, false]",
            "abierta, se ve lo mismo: true",
            "abierta, no vuelve atrás: true",
            "seguidos, se distinguen: true",
            "fechas de carpetas: bien",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "efi-kernel",
        firmware: Firmware::Efi,
        command_line: "prueba=nucleo",
        disk: true,
        network: false,
        keys: &[],
        expected: &["[ok] pruebas completadas"],
    },
    Scenario {
        name: "efi-user",
        firmware: Firmware::Efi,
        command_line: "prueba=usuario",
        disk: true,
        network: false,
        keys: &[],
        expected: &["[ok] pruebas completadas"],
    },
    Scenario {
        name: "efi-disk",
        firmware: Firmware::Efi,
        command_line: "prueba=disco",
        disk: true,
        network: false,
        keys: &[],
        expected: &["Disco: con DMA", "[ok] pruebas completadas"],
    },
    Scenario {
        name: STRESS[0],
        firmware: Firmware::Bios,
        command_line: "prueba=esfuerzo",
        disk: true,
        network: false,
        keys: &[],
        expected: &["[ok] pruebas completadas"],
    },
    Scenario {
        name: STRESS[1],
        firmware: Firmware::Efi,
        command_line: "prueba=esfuerzo",
        disk: true,
        network: false,
        keys: &[],
        expected: &["[ok] pruebas completadas"],
    },
    Scenario {
        name: "paging",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\paginacion.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "hay archivo de paginación: true",
            "no se puede abrir: true",
            "páginas mal: 0",
            "han ido al disco y han vuelto: true",
            "dos programas a la vez: [Some(0), Some(0)]",
            "se recupera: true",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: USB_KERNEL,
        firmware: Firmware::Bios,
        command_line: "prueba=usb",
        disk: false,
        network: false,
        keys: &[],
        expected: &["[ok] pruebas completadas"],
    },
    Scenario {
        name: "touchpad",
        firmware: Firmware::Bios,
        command_line: "prueba=touchpad",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "Panel táctil: 0001:0002, avisa, con cada dedo",
            "velocidad del panel: [10, 15, 15, 15]",
            "movido: [1, 1]",
            "rueda, de línea en línea: true",
            "botón derecho: true",
            "[ok] pruebas completadas",
        ],
    },
    // A screen inside a laptop, which the kernel makes up: VirtualBox only has USB ones.
    Scenario {
        name: "touch-screen-i2c",
        firmware: Firmware::Bios,
        command_line: "prueba=pantalla-tactil",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "Pantalla táctil: 1234:0001, avisa",
            "[ok] pruebas completadas",
        ],
    },
    Scenario {
        name: USB_STICK,
        firmware: Firmware::Bios,
        // The one that stays plugged in is FAT32, which keeps the dates in steps of two seconds.
        command_line: r"run=C:\Pruebas\shared_folders.exe usb;C:\Pruebas\folder_dates.exe D:\",
        disk: true,
        network: false,
        keys: &[
            ("enchufar otra", "<enchufar>"),
            ("desenchufar", "<desenchufar fuera.txt=desde dentro: ñ €>"),
            ("enchufar otra vez", "<enchufar>"),
        ],
        expected: &[
            "hay una: true",
            r"D: es SIN TABLA, FAT32, \Device\HarddiskVolume2",
            "sin tabla: Ok(\"hola desde la primera\")",
            "llega otra: true",
            r"E: es LAPIZ USB, FAT32, \Device\HarddiskVolume3",
            "tamaño: bien",
            "leer: bien",
            "escribir: bien",
            "carpetas: bien",
            "errores: bien",
            "atributos: bien",
            "entre unidades: bien",
            "carpeta actual: bien",
            "en memoria: bien",
            "un programa: bien",
            "se va: true",
            "lo que estaba abierto: 433",
            "lo demás: 3",
            "vuelve: true",
            "la otra sigue: true",
            "crear: [true, false]",
            "escribir: [false, false]",
            "vaciar: [false, false]",
            "leer: [false, false]",
            "cambiar el nombre: [true, false]",
            "mover: [true, true]",
            "borrar: [false, true]",
            "crear una carpeta: [true, false]",
            "más abajo: [false, true]",
            "abierta, crear: [true, false]",
            "abierta, se ve lo mismo: true",
            "abierta, no vuelve atrás: true",
            "seguidos, se distinguen: false",
            "fechas de carpetas: bien",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: USB_UNIX,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\usb_unix.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "D:\\ es Some((\"Btrfs ñ\", \"Btrfs\"))",
            r"D:\ distintos: 0",
            "D:\\ por un enlace: Some(\"Hello from Linux\\n\")",
            "D:\\ por otro desde la raíz: Some(\"Hello from Linux\\n\")",
            r"D:\ por una carpeta: Some(5000)",
            "D:\\ mayúsculas: Some(\"upper\"), Some(\"lower\")",
            "D:\\ sin ellas: Some(\"Hello from Linux\\n\")",
            r"D:\ en medio: true",
            r"D:\ no se cambia: true",
            "E:\\ es Some((\"test_small\", \"ZFS\"))",
            r"E:\ distintos: 0",
            "E:\\ por un enlace: Some(\"Hello from Linux\\n\")",
            "E:\\ por otro desde la raíz: Some(\"Hello from Linux\\n\")",
            r"E:\ por una carpeta: Some(5000)",
            "E:\\ mayúsculas: Some(\"upper\"), Some(\"lower\")",
            "E:\\ sin ellas: Some(\"Hello from Linux\\n\")",
            r"E:\ en medio: true",
            r"E:\ no se cambia: true",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: USB_FORMAT,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\usb_format.exe;C:\Pruebas\usb_format.exe window",
        disk: true,
        network: false,
        keys: &[
            ("saca la memoria 1.", "<sacar><revisar stick-formatted>"),
            ("pon la memoria 1.", "<meter stick-formatted>"),
            ("quita la memoria 1.", "<sacar>"),
            ("repón la memoria 1.", "<meter stick-formatted>"),
            ("saca la memoria 2.", "<sacar><revisar stick-formatted>"),
            ("pon la memoria 2.", "<meter stick-formatted>"),
            ("quita la memoria 2.", "<sacar>"),
            ("repón la memoria 2.", "<meter stick-formatted>"),
            ("saca la memoria 3.", "<sacar><revisar stick-formatted>"),
            ("pon la memoria 3.", "<meter stick-formatted>"),
            ("quita la memoria 3.", "<sacar>"),
            ("repón la memoria 3.", "<meter stick-formatted>"),
            ("ventana de C: true", "<foto format-system><intro>"),
            (
                "ventana para dejarlo: true",
                "<foto format-window><intro><esperar 1500><foto format-question><intro><esperar 500><esc>",
            ),
            (
                "ventana para aceptar: true",
                "<intro><esperar 1500><izquierda><intro><esperar 6000><foto format-done><intro>",
            ),
        ],
        expected: &[
            "formats: 0 wrong",
            "la de windrost: -3",
            "sin aceptar: -2",
            "sigue: true",
            "aceptada: 0",
            "queda: false",
            "con las ventanas: (\"FINAL\", \"exFAT\")",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: DEVICE_NOTICES,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\device_notices.exe",
        disk: true,
        network: false,
        keys: &[
            ("enchufar", "<enchufar>"),
            ("desenchufar", "<desenchufar>"),
            ("enchufar otra vez", "<enchufar>"),
        ],
        expected: &[
            "pedidos: 0 true true",
            "sin ventana: 0",
            "llega: true",
            "se va: true",
            "dejar de pedirlos: (0, 1)",
            "vuelve: true",
            "ya no se avisa: true",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "file-cache",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\file_cache.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "en la caché: true",
            "cuenta como libre: true",
            "sin el disco: true",
            "tamaños: 0 true 0",
            "vaciar: 1 true",
            "del disco: true",
            "límite: 1 true",
            "sin límite: 1",
            "por adelantado: 1 true true",
            "memoria de sobra: [0, 1]",
            "falta: 0",
            "y la caché la ha dejado: true",
            "vuelve: 0",
            "otra vez: [0, 1]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: FILE_CACHE_RESTART,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\file_cache.exe restart",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "cargada: true",
            "apuntada: true",
            "la usada ya estaba: true",
            "Apagando.",
        ],
    },
    Scenario {
        name: USB_EJECT,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\usb_eject.exe",
        disk: true,
        network: false,
        keys: &[
            ("enchufar", "<enchufar>"),
            ("desenchufar", "<desenchufar fuera.txt=antes, luego>"),
            ("enchufar otra vez", "<enchufar>"),
        ],
        expected: &[
            "la de windrost: [5, 5, 5], None",
            "una que no hay: 2",
            "llega: true",
            "qué es: 0, 7",
            "sin permiso: 5",
            "con algo abierto: [5, 5, 170], Some((23, 5))",
            "sigue ahí: true",
            "se puede seguir: 0",
            "avisado, bloquear: 0",
            "avisado, desbloquear: 0",
            "sin avisar, bloquear: 5",
            "bloquear: 0",
            "bloqueada, abrir: 5",
            "bloqueada, otro: [5, 158, 5]",
            "desbloquear: 0",
            "desbloqueada, abrir: 0",
            "expulsar: Some((0, 0))",
            "ya no está: true",
            "quien miraba: true",
            "abrir: 3",
            "no vuelve sola: true",
            "llega: true",
            "por partes: [0, 0, 0, 0]",
            "ya no está: true",
            "otra orden: 433",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: USB_INPUT,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\bluetooth.exe input",
        disk: true,
        network: false,
        keys: &[("escribe:", "hola<intro>"), ("mueve:", "<ir 700,500>")],
        expected: &[
            "USB: xHCI",
            "escrito: «hola»",
            "movido: [1, 1]",
            PROGRAMS_DONE,
        ],
    },
    // The touch screen, whose driver is outside the kernel, and the keyboard on the screen. Where its
    // keys are is known because it always opens at the same place.
    Scenario {
        name: TOUCH,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\touch.exe",
        disk: true,
        network: false,
        keys: &[
            ("dedos: un toque.", "<dedos 300,200;=60;->"),
            ("dedos: dos toques.", "<dedos 300,200;-;=80;306,204;->"),
            (
                "dedos: arrastrar.",
                "<dedos 200,150;220,150;260,170;300,200;->",
            ),
            ("dedos: mantener.", "<dedos 300,200;=1000;->"),
            ("dedos: con dos.", "<dedos 250,200 350,200;->"),
            (
                "dedos: hacia arriba.",
                "<dedos 250,350 350,350;250,330 350,330;250,290 350,290;250,250 350,250;->",
            ),
            (
                "dedos: separar.",
                "<dedos 290,200 310,200;270,200 330,200;230,200 370,200;190,200 410,200;->",
            ),
            (
                "dedos: punteros.",
                "<dedos 300,200;320,200;320,200 500,200;- 500,200;->",
            ),
            ("dedos: táctil.", "<dedos 300,200;320,200;->"),
            ("dedos: tras abrirlo.", "<dedos 300,200;=60;->"),
            (
                "teclas: hola.",
                "<foto touch-keyboard><dedos 489,655;-;612,618;-;623,655;-;264,655;->",
            ),
            (
                "teclas: a la vez.",
                "<dedos 388,691;388,691 264,655;- 264,655;309,655 264,655;309,655 -;309,655 264,655;- 264,655;->",
            ),
            (
                "teclas: mayúscula.",
                "<dedos 197,691;-><foto touch-capitals><dedos 668,655;-;522,618;->",
            ),
            (
                "teclas: tercera.",
                "<dedos 651,728;-><foto touch-third><dedos 320,581;-;264,655;->",
            ),
            ("teclas: acento.", "<dedos 713,655;-;343,618;->"),
            (
                "teclas: repetir.",
                "<dedos 264,655;=1500><foto touch-held><dedos 264,655;->",
            ),
            ("teclas: cerrar.", "<dedos 837,547;->"),
            (
                "question 1 on",
                "<esperar 2500><foto touch-question><dedos 640,464;=60;->",
            ),
            (
                "teclas: administrador.",
                "<dedos 489,655;-;612,618;-;623,655;-;264,655;-><foto touch-administrator>",
            ),
            ("teclas: cerrar del todo.", "<dedos 837,547;->"),
        ],
        expected: &[
            "un toque: [\"pulsa 300,200\", \"suelta 300,200\"]",
            "dos toques: [\"pulsa 300,200\", \"suelta 300,200\", \"doble 300,200\", \"suelta 300,200\"]",
            "arrastrar: [\"pulsa 200,150\", \"suelta 300,200\"]",
            "mantener: [\"derecho 300,200\"]",
            "con dos: [\"derecho 300,200\"]",
            "hacia arriba: -240",
            "separar: 360",
            "pantallas: 1, de 10 dedos",
            "punteros: [\"baja 300,200 de 1 primero\", \"mueve 320,200 de 1 primero\", \"baja 500,200 de 2\", \"sube 320,200 de 2 primero\", \"sube 500,200 de 1\"]",
            "táctil: [\"toca 300,200\", \"sigue 320,200\", \"deja 320,200\"]",
            "driver matado: false",
            "driver parado: true",
            "y abierto: true",
            "tras abrirlo: [\"pulsa 300,200\", \"suelta 300,200\"]",
            "se abre: true",
            "no quita el foco: true",
            "hola: \"hola\"",
            "a la vez: \"casa\"",
            "mayúscula: \"Ñu\"",
            "tercera: \"@a\"",
            "acento: \"é\"",
            "repetir: true",
            "sigue el foco: true",
            "se cierra: true",
            "se abre otra vez: true",
            "y se cierra: true",
            "teclado a pelo: true",
            "teclado del usuario: true",
            "manda en el teclado: false",
            "permitido con el dedo: true",
            "nadie más ha contestado: true",
            "ventana de administrador: true",
            "administrador: escrito \"hola\"",
            "cerrado: true",
            "como usuario: 0",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: BLUETOOTH,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\bluetooth.exe",
        disk: true,
        network: false,
        keys: &[
            (
                "escribe:",
                "radio: press 0 11;press 0 18;press 0 15;press 0 4;press 0 40",
            ),
            ("mueve:", "radio: move 0 20 10 0"),
            (
                "conectar el teclado:",
                "radio: press 2 11;press 0 18;press 0 15;press 0 4;press 0 40",
            ),
            ("se va el teclado:", "radio: leave"),
            ("vuelve el teclado:", "radio: return"),
        ],
        expected: &[
            "registro: 0 6 true",
            "radio: 0 00025B000001 «WINDROST»",
            "de otro tamaño: 1306",
            "sin quien conteste: true",
            "con su PIN: 0",
            "escrito: «hola»",
            "movido: [1, 1]",
            "apagada: Err(259)",
            "[ok] bluetooth",
            "Reiniciando.",
            "tras reiniciar:",
            "conectar el teclado: 0",
            "escrito: «Hola»",
            "ha vuelto solo",
            "Apagando.",
        ],
    },
    Scenario {
        name: WIFI,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\wifi.exe",
        disk: true,
        network: false,
        keys: &[
            ("cambia la clave de todos.", "radio: rekey Casa"),
            ("se va Estudio.", "radio: off Estudio ñ"),
            ("la red echa a todos.", "radio: put-out Casa"),
        ],
        expected: &[
            "[ok] wifi",
            "Reiniciando.",
            "[ok] wifi, otra vez",
            "Apagando.",
        ],
    },
    Scenario {
        name: "no-dma",
        firmware: Firmware::Bios,
        command_line: "prueba=disco-sin-dma",
        disk: true,
        network: false,
        keys: &[],
        expected: &["Disco: sin DMA", "[ok] pruebas completadas"],
    },
    Scenario {
        name: POWER_CUTS[0],
        firmware: Firmware::Bios,
        command_line: "prueba=corte",
        disk: true,
        network: false,
        keys: &[],
        expected: &["recuperada: ", "asegurada: "],
    },
    Scenario {
        name: POWER_CUTS[1],
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\registro.exe cut",
        disk: true,
        network: false,
        keys: &[],
        expected: &["recuperada: ", "asegurada: "],
    },
    Scenario {
        name: "page-fault",
        firmware: Firmware::Bios,
        command_line: "prueba=fallo-pagina",
        disk: false,
        network: false,
        keys: &[],
        expected: &[
            "#PF fallo de página",
            "Hilo: inicio",
            "Al escribir en 0xfffff000dead0000: página no presente",
            "Sistema detenido.",
        ],
    },
    Scenario {
        name: "overflow",
        firmware: Firmware::Bios,
        command_line: "prueba=desbordamiento",
        disk: false,
        network: false,
        keys: &[],
        expected: &[
            "#DF doble fallo",
            "Hilo: recursivo",
            "Desbordamiento de pila en 0xffffd000",
            "Sistema detenido.",
        ],
    },
    Scenario {
        name: "deadlock",
        firmware: Firmware::Bios,
        command_line: "prueba=interbloqueo",
        disk: false,
        network: false,
        keys: &[],
        expected: &[
            "PÁNICO",
            "tests.rs",
            "interbloqueo: el cerrojo ya estaba tomado",
        ],
    },
    Scenario {
        name: "saved-keys",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\saved_keys.exe",
        disk: true,
        network: false,
        keys: &[
            (
                "question 1 on",
                "<esperar 1000><foto pregunta-clave><esperar 2500><intro>",
            ),
            ("question 2 on", "<esperar 2500><izquierda><intro>"),
            ("question 3 on", "<esperar 2500><intro>"),
            (
                "question 4 on",
                "<esperar 2500><izquierda><izquierda><intro>",
            ),
            (
                "question 5 on",
                "<esperar 1000><foto pregunta-llevarse><esperar 2500><intro>",
            ),
            ("question 6 on", "<esperar 2500><izquierda><intro>"),
            ("question 7 on", "<esperar 2500><izquierda><intro>"),
            ("question 8 on", "<esperar 2500><izquierda><intro>"),
            (
                "question 9 on",
                "<esperar 2500><izquierda><izquierda><intro>",
            ),
        ],
        expected: &["saved keys: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: "account-control",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\account_control.exe",
        disk: true,
        network: false,
        keys: &[
            (
                "question 1 on",
                "<esperar 1000><foto pregunta-administrador><esperar 2500><intro>",
            ),
            ("question 2 on", "<esperar 2500><izquierda><intro>"),
            ("question 3 on", "<esperar 2500><izquierda><intro>"),
            ("question 4 on", "<esperar 2500><izquierda><intro>"),
        ],
        // What is tested goes on by itself.
        expected: &[
            "credentials of the test: ok",
            "opening it for the user: ok",
            PROGRAMS_DONE,
            "account control: 0 wrong",
        ],
    },
    Scenario {
        name: "services",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\service_control.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &["services: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: "remote-calls",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\remote_calls.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &["remote calls: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: "network-folders",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\network_folders.exe",
        disk: true,
        network: true,
        keys: &[],
        expected: &["network folders: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: "drivers",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\drivers.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &["drivers: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: WIFI_DRIVERS_TEST,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\wifi_drivers.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &["wifi drivers: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: DRIVERS_RESTART,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\drivers.exe restart",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "Reiniciando.",
            "it is loaded on its own: ok",
            "drivers: 0 wrong",
            "Apagando.",
        ],
    },
    Scenario {
        name: "services-window",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\service_control.exe window",
        disk: true,
        network: false,
        // It starts one of them and, in its properties, disables it.
        keys: &[(
            "services window: open",
            "<esperar 1000><inicio><abajo><foto servicios><alt+c>i<esperar 3000><foto servicios-iniciado><intro><esperar 1000><foto servicios-propiedades><alt+t><fin><intro><esperar 3000><alt+f4>",
        )],
        expected: &["services window: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: SERVICES_RESTART,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\service_control.exe restart",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "Reiniciando.",
            "it runs on its own: ok",
            "it was told of the end: ok",
            "services: 0 wrong",
            "Apagando.",
        ],
    },
    Scenario {
        name: "devices",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\devices.exe",
        disk: true,
        network: true,
        keys: &[],
        expected: &["devices: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: "devices-window",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\devices.exe window",
        disk: true,
        network: false,
        // The properties of the first device, and the devices by connection.
        keys: &[(
            "devices window: open",
            "<esperar 1000><foto dispositivos><abajo><derecha><abajo><intro><esperar 1000><foto dispositivo><esc><esperar 500><alt+v>c<esperar 1000><foto dispositivos-conexion><alt+f4>",
        )],
        expected: &["devices window: closed", PROGRAMS_DONE],
    },
    Scenario {
        name: "event-log",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\event_log.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &["event log: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: "events-window",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\event_log.exe window",
        disk: true,
        network: false,
        // The log of the programs, one event and its XML, only the errors, saving them, the
        // properties of the log, clearing it and the one of security.
        keys: &[(
            "events window: open",
            "<esperar 3000><foto eventos><tab><tab><arriba><arriba><esperar 2000><tab><foto eventos-aplicacion><intro><esperar 2000><foto evento><alt+v><esperar 1000><foto evento-xml><esc><esperar 1000><alt+c>f<esperar 2000><alt+e><foto eventos-filtro><intro><esperar 2000><foto eventos-filtrados><alt+c>g<esperar 3000>kept<foto eventos-guardar><intro><esperar 3000><alt+c>q<esperar 1000><alt+c>p<esperar 2000><foto eventos-propiedades><esc><esperar 1000><alt+c>v<esperar 2000><alt+s><esperar 2000><foto eventos-vacio><tab><tab><abajo><esperar 3000><foto eventos-seguridad><alt+f4>",
        )],
        expected: &["events window: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: "event-schemas",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\event_schemas.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &["event schemas: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: "tasks",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\scheduled_tasks.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &["tasks: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: "old-tasks",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\old_tasks.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &["old tasks: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: "session",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\session.exe",
        disk: true,
        network: false,
        keys: &[(
            "session: locked",
            "<esperar 3000><foto session-locked><intro>",
        )],
        expected: &["session: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: "composition",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\composition.exe;C:\Pruebas\composition.exe show",
        disk: true,
        network: false,
        keys: &[("0 wrong, shown", "<foto composition>")],
        expected: &["composition: 0 wrong\n", "0 wrong, shown", PROGRAMS_DONE],
    },
    Scenario {
        name: ATTENTION,
        firmware: Firmware::Bios,
        command_line: "",
        disk: true,
        network: false,
        // Only the system sees the keys. Then, what the screen offers: a password, which is asked
        // for to come back, and the Task Manager.
        keys: &[
            (
                r"> C:\Windows\RustShell\rust-shell.exe",
                "<esperar 15000><win><esperar 2000>terminal<esperar 2000><intro>",
            ),
            (
                r"C:\>",
                r"<esperar 2000>C:\Pruebas\composition.exe attention<intro>",
            ),
            (
                "attention: press it",
                "<esperar 1000><códigos 1d 38 e0 53 e0 d3 b8 9d>",
            ),
            (
                "winlogon: security screen",
                "<esperar 3000><foto attention-screen><esc>",
            ),
            (
                "attention: 0 wrong",
                "<esperar 1000><códigos 1d 38 e0 53 e0 d3 b8 9d><esperar 3000><abajo><abajo><intro><esperar 2000><foto attention-change><intro><esperar 2000><foto attention-new>Horse-7<intro><esperar 2000>Horse-7<intro><esperar 5000><foto attention-changed><códigos 1d 38 e0 53 e0 d3 b8 9d><esperar 3000><intro><esperar 3000><foto attention-locked>Horse-7<intro><esperar 4000><códigos 1d 38 e0 53 e0 d3 b8 9d><esperar 3000><abajo><abajo><abajo><intro><esperar 8000><foto attention-tasks>",
            ),
        ],
        expected: &[
            "attention: 0 wrong",
            "winlogon: password changed",
            "winlogon: Lock",
            "winlogon: TaskManager",
        ],
    },
    Scenario {
        name: "tasks-window",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\scheduled_tasks.exe window",
        disk: true,
        network: false,
        // It runs one of them, disables it, creates another one, gives it another trigger, and
        // creates a folder.
        keys: &[(
            "tasks window: open",
            "<esperar 2000><inicio><esperar 1000><alt+c>e<esperar 4000><foto tareas><alt+c>d<esperar 2000><alt+a>c<esperar 2000>made<tab><tab><abajo><tab><tab><tab>cmd<foto tareas-crear><intro><esperar 3000><foto tareas-creada><intro><esperar 3000><foto tareas-propiedades><mayús+tab><esperar 1000><derecha><esperar 1000><alt+n><esperar 2000><abajo><abajo><abajo><abajo><esperar 1000><foto tareas-evento><abajo><abajo><abajo><abajo><abajo><abajo><esperar 1000><intro><esperar 2000><foto tareas-desencadenadores><tab><tab><tab><intro><esperar 3000><alt+a>n<esperar 2000>folder<intro><esperar 3000><foto tareas-carpeta><alt+f4>",
        )],
        expected: &["tasks window: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: TASKS_RESTART,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\scheduled_tasks.exe restart",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "Reiniciando.",
            "it runs on turning on: ok",
            "tasks: 0 wrong",
            "Apagando.",
        ],
    },
    Scenario {
        name: SESSION_PROCESSES,
        firmware: Firmware::Bios,
        // With programs in the command line, the sessions are not started whole. The program goes in
        // the place of the command interpreter, which is opened at power-on: there is no desktop
        // where it would have to ask for permission or for who comes in.
        command_line: "",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "session processes before: 0 wrong",
            "Reiniciando.",
            "session processes after: 0 wrong",
            "Apagando.",
        ],
    },
    Scenario {
        name: "accounts",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\local_accounts.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &["accounts: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: "accounts-isolation",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\local_accounts.exe isolation",
        disk: true,
        network: false,
        keys: &[],
        expected: &["isolation: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: "users-window",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\local_accounts.exe window",
        disk: true,
        network: false,
        keys: &[
            (
                "users window: open",
                "<esperar 2000><foto usuarios><alt+c>n<esperar 1500>eva<tab>Eva Prueba<tab>Writes<tab>Horse-7<tab>Horse-7<tab> <foto usuarios-nuevo><intro>",
            ),
            (
                "users window: there is a user",
                "<esperar 3000><esc><esperar 1500><foto usuarios-creado><alt+c>g<esperar 1500>readers<tab>All who read<alt+a><esperar 2000><inicio> <foto usuarios-elegir><intro><esperar 1000><foto usuarios-grupo><alt+r>",
            ),
            (
                "users window: there is a group",
                "<esperar 3000><esc><esperar 1500><f2><esperar 1500>lectores<intro>",
            ),
            (
                "users window: it has another name",
                "<esperar 3000><foto usuarios-grupos><intro><esperar 2000><foto usuarios-miembros><esc><esperar 1000><tab><arriba><esperar 1500><tab><inicio><esperar 500><intro><esperar 2000><foto usuarios-propiedades><alt+h><intro>",
            ),
            (
                "users window: it is disabled",
                "<esperar 3000><foto usuarios-deshabilitado><fin><esperar 500><supr><esperar 1500><foto usuarios-borrar><intro><esperar 2000><foto usuarios-no><intro><esperar 1000><alt+f4>",
            ),
        ],
        expected: &["users window: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: ACCOUNTS_UPGRADE,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\local_accounts.exe upgrade",
        disk: true,
        network: false,
        keys: &[],
        expected: &["Reiniciando.", "upgrade: 0 wrong", "Apagando."],
    },
    Scenario {
        name: SIGN_IN_RESTART,
        firmware: Firmware::Bios,
        command_line: "",
        disk: true,
        network: false,
        // The only account gets a password: it is asked for when starting, and to unlock.
        keys: &[
            (
                r"> C:\Windows\RustShell\rust-shell.exe",
                "<esperar 50000><win><esperar 2000>terminal<esperar 2000><intro>",
            ),
            (
                r"C:\>",
                "<esperar 2000>sudo net user usuario Horse-7<intro><esperar 20000><izquierda><intro><esperar 8000>shutdown /r /t 0<intro>",
            ),
            (
                "winlogon: who is it?",
                "<esperar 3000>no<intro><esperar 3000><foto entrada-clave>Horse-7<intro><esperar 50000><win><esperar 2000>terminal<esperar 2000><intro><esperar 8000>echo ya dentro<intro>",
            ),
            (
                "\nya dentro",
                "rundll32 user32.dll,LockWorkStation<intro><esperar 5000><foto bloqueo>no<intro><esperar 3000><foto bloqueo-mal>Horse-7<intro><esperar 4000><foto bloqueo-fuera>echo sigo aqui<intro>",
            ),
            ("\nsigo aqui", "shutdown /s /t 0<intro>"),
        ],
        expected: &["Reiniciando.", "\nsigo aqui", "Apagando."],
    },
    Scenario {
        name: SIGN_OUT,
        firmware: Firmware::Bios,
        command_line: "",
        disk: true,
        network: false,
        // Win+L covers nothing while nobody is in. The second time, the desktop of ana closes as soon as
        // it opens: it has to ask who it is again, and not open anything else.
        keys: &[
            (
                r"> C:\Windows\RustShell\rust-shell.exe",
                "<esperar 50000><win><esperar 2000>terminal<esperar 2000><intro>",
            ),
            (
                r"C:\>",
                r"<esperar 2000>sudo C:\Pruebas\local_accounts.exe leave<intro><esperar 20000><izquierda><intro>",
            ),
            ("leaving: 0 wrong", "<esperar 2000>shutdown /l<intro>"),
            (
                "winlogon: who is it?",
                "<esperar 3000><win+l><esperar 3000><abajo><esperar 1000>Horse-7<foto salida-bloqueo><intro>",
            ),
            (
                "winlogon: ana",
                r"<esperar 50000><win><esperar 2000>terminal<esperar 2000><intro><esperar 8000>C:\Pruebas\local_accounts.exe arrive<intro><esperar 40000><foto salida-llegada>",
            ),
            (
                "arriving: 0 wrong",
                "<esperar 1000>shutdown /l<intro><esperar 15000>Horse-7<intro><esperar 45000><foto salida-cerrado><arriba><esperar 1000>Horse-7<intro><esperar 50000><win><esperar 2000>terminal<esperar 2000><intro><esperar 8000>echo vuelve %USERNAME%<intro>",
            ),
        ],
        expected: &[
            "winlogon: signed out",
            "arriving: 0 wrong",
            "\nvuelve usuario",
        ],
    },
    Scenario {
        name: SIGN_IN_SCREEN,
        firmware: Firmware::Bios,
        command_line: "",
        disk: true,
        network: false,
        // Two accounts more, signing out, a wrong password and the right one; what needs an
        // administrator asks for one, and then back as the one that has no password.
        keys: &[
            (
                r"> C:\Windows\RustShell\rust-shell.exe",
                "<esperar 50000><win><esperar 2000>terminal<esperar 2000><intro>",
            ),
            (
                r"C:\>",
                "<esperar 2000>sudo net user ana Horse-7 /add<intro><esperar 20000><izquierda><intro><esperar 8000>shutdown /l<intro>",
            ),
            (
                "winlogon: who is it?",
                "<esperar 3000><foto entrada><abajo><esperar 1000>no<intro><esperar 3000><foto entrada-mal>Horse-7<intro>",
            ),
            // What has already been written counts for the steps that follow, so each one waits for
            // something that is only said once.
            (
                "winlogon: ana",
                "<esperar 50000><foto entrada-ana><win><esperar 2000>terminal<esperar 2000><intro><esperar 8000>echo soy %USERNAME%<intro>",
            ),
            (
                "\nsoy ana",
                "<esperar 1000>sudo net user ana /comment:changed<intro><esperar 15000><foto entrada-permiso><intro><esperar 8000>net user ana<intro>",
            ),
            // From the menu of the Start button.
            (
                "Comment                      changed",
                "<esperar 2000><win+x><esperar 2000><arriba><derecha><esperar 1000><foto entrada-menu><intro><esperar 3000><foto entrada-salir><izquierda><intro><esperar 20000><arriba><esperar 1000><intro><esperar 50000><foto entrada-vuelta><win><esperar 2000>terminal<esperar 2000><intro><esperar 8000>echo otra vez %USERNAME%<intro>",
            ),
        ],
        expected: &["winlogon: signed out", "\notra vez usuario"],
    },
    Scenario {
        name: "permissions",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\file_permissions.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &["permissions: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: "file-deletion",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\file_deletion.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &["file deletion: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: "file-moving",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\file_moving.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &["file moving: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: "audit",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\audit.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &["audit: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: "audit-window",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\audit.exe window",
        disk: true,
        network: false,
        keys: &[(
            "audit window: true",
            "<esperar 3000><foto auditoria-permisos><alt+u><esperar 2000><foto auditoria><alt+g><esperar 1000>Everyone<foto auditoria-regla><intro><esperar 1000><foto auditoria-con-regla><tab><tab><tab><tab><intro><esperar 1000><esc>",
        )],
        expected: &["audit: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: AUDIT_RESTART,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\audit.exe restart",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "Reiniciando.",
            "it is noted: ok",
            "audit: 0 wrong",
            "Apagando.",
        ],
    },
    Scenario {
        name: "object-permissions",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\object_permissions.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &["object permissions: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: "file-permissions-window",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\file_permissions.exe window",
        disk: true,
        network: false,
        // The page of the properties of a folder, of a file and of a folder that needs the rights of
        // an administrator, which are asked for.
        keys: &[
            (
                "security page 1: open",
                "<esperar 1000><foto permisos-pagina><alt+e><esperar 4000><foto permisos-carpeta><alt+g><esperar 1000>Everyone<alt+m><foto permisos-regla><tab><tab><tab><intro><esperar 1000><alt+h><esperar 500><foto permisos-sin-heredar><intro>",
            ),
            (
                "security page 2: open",
                "<esperar 1000><alt+e><esperar 4000><alt+g><esperar 1000>Users<tab><abajo><alt+l><tab><intro><esperar 1000><foto permisos-archivo><tab><tab><tab><tab><intro>",
            ),
            (
                "security page 3: open",
                "<esperar 1000><foto permisos-escudo><ctrl+tab><foto acceso-efectivo><ctrl+mayús+tab><alt+e><esperar 5000><foto permisos-administrador><izquierda><intro><esperar 5000><alt+g><esperar 1000>Everyone<alt+l><tab><intro><esperar 1000><tab><tab><tab><tab><intro>",
            ),
            // What only its folder lets delete.
            ("deletion page of", "<esperar 1000><foto deleted-by-folder>"),
            (
                "effective page of",
                "<esperar 1000><foto deleted-by-folder-effective>",
            ),
            // Of several things at once, which had the same ones and which did not.
            (
                "security page 4: open",
                "<esperar 1000><foto permisos-varios><ctrl+mayús+tab><foto varios-general><ctrl+tab><alt+e><esperar 4000><alt+g><esperar 1000>Users<alt+e><tab><tab><intro><esperar 1000><foto permisos-varios-regla><tab><tab><tab><tab><intro>",
            ),
            (
                "security page 5: open",
                "<esperar 1000><foto permisos-distintos><alt+e><esperar 4000><foto permisos-pregunta><intro><esperar 2000><foto permisos-igualar><tab><tab><tab><tab><tab><tab><intro>",
            ),
        ],
        expected: &["file permissions window: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: "property-pages",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\property_pages.exe",
        disk: true,
        network: false,
        // The page of another program, the one of `aclui.dll` and its dialog on its own.
        keys: &[
            (
                "another program: open",
                "<esperar 1500><foto pagina-de-otro>",
            ),
            (
                "aclui page: open",
                "<esperar 1000><foto aclui-pagina><alt+e><esperar 3000><foto aclui-permisos><alt+g><esperar 1000>Everyone<foto aclui-regla><intro><esperar 1000><tab><tab><tab><tab><intro>",
            ),
            (
                "aclui dialog: open",
                "<esperar 3000><foto aclui-solo><alt+q><esperar 1000><tab><intro>",
            ),
        ],
        expected: &["property pages: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: "key-permissions-window",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\object_permissions.exe window",
        disk: true,
        network: false,
        keys: &[(
            "editor open",
            "<esperar 5000><alt+d>HKLM/SOFTWARE/mi-os-permissions/window<intro><esperar 2000><alt+e>p<esperar 2000><foto permisos-clave><alt+g>Everyone<alt+t><tab><tab><intro><alt+g>Users<tab><abajo><tab><tab> <tab><tab><tab> <tab> <tab><tab> <tab><tab><tab> <foto permisos-entrada><tab><tab><tab><intro><esperar 1000><alt+h><esperar 1000><foto permisos-propios><mayús+tab><mayús+tab><mayús+tab><mayús+tab><mayús+tab><ctrl+a>system<intro><alt+f4>",
        )],
        expected: &["key permissions window: 0 wrong", PROGRAMS_DONE],
    },
    Scenario {
        name: PERMISSIONS_RESTART,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\file_permissions.exe restart",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "Reiniciando.",
            "kept, level: ok",
            "permissions: 0 wrong",
            "Apagando.",
        ],
    },
    Scenario {
        name: "packages-as-user",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\paquetes.exe all",
        disk: true,
        network: false,
        keys: &[
            ("question 1 on", "<esperar 2500><intro>"),
            ("question 2 on", "<esperar 2500><izquierda><intro>"),
            ("question 3 on", "<esperar 2500><izquierda><intro>"),
        ],
        expected: &[
            "sin permiso: 0",
            r#"apuntado [Some("Prueba"), Some("1.0.0")"#,
            "quitar sin permiso: 0",
            "apuntado [None, None, None]",
            "preguntas: 0",
            "que no: 1602",
            "  []",
            "para todos: 0",
            r#"["accion.txt", "datos", "grande.txt", "programa de prueba.exe"]"#,
            r#"apuntado Some("Prueba")"#,
            "quitar lo de todos: 0",
            r#"["accion.txt"]"#,
            "apuntado None",
            "preguntas: 3",
            "alguien más ha contestado: false",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "signed-messages",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\signed_messages.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &["mensajes firmados: todo bien", PROGRAMS_DONE],
    },
    Scenario {
        name: "system-dlls",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\system_dlls.exe;C:\Pruebas\system_dlls.exe internet",
        disk: true,
        network: true,
        keys: &[],
        expected: &[
            "bibliotecas: todo bien",
            "internet: todo bien",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "network-settings",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\network_settings.exe;C:\Pruebas\network_settings.exe internet",
        disk: true,
        network: true,
        keys: &[],
        expected: &[
            "red elegida: todo bien",
            "internet: todo bien",
            PROGRAMS_DONE,
        ],
    },
    // The knob of the volume in the taskbar stays where it is put.
    Scenario {
        name: VOLUME_SLIDER,
        firmware: Firmware::Bios,
        command_line: "",
        disk: true,
        network: false,
        keys: &[(
            r"> C:\Windows\RustShell\rust-shell.exe",
            "<esperar 8000><ir 919,744><clic><esperar 2000><foto volume-panel>",
        )],
        // The rest is seen in the pictures: `watch_slider`.
        expected: &[r"> C:\Windows\RustShell\rust-shell.exe"],
    },
    // The one of `gestor` is opened while it is there, and that of the system without it.
    Scenario {
        name: SETTINGS_MANAGER,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\settings_manager.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            r"instalada, el programa: C:\Program Files\Gestor\configuracion\configuracion.exe",
            r"instalada, ms-settings: C:\Program Files\Gestor\configuracion\configuracion.exe",
            r"instalada, la orden: C:\Program Files\Gestor\configuracion\configuracion.exe",
            "quitada: Ok(Some(0))",
            "queda algo: [false, false]",
            r"quitada, el programa: C:\Windows\configuracion.exe",
            r"quitada, ms-settings: C:\Windows\configuracion.exe",
            PROGRAMS_DONE,
        ],
    },
    // Each row of the tree opens its page, however fast they are pressed.
    Scenario {
        name: SETTINGS_TREE,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\settings_tree.exe",
        disk: true,
        network: true,
        keys: &[
            // The rows go every 32 pixels, and the others close when one opens.
            ("pulsa Sonido.", "<ir 110,341><clic>"),
            ("pulsa Programas.", "<ir 110,373><clic>"),
            ("pulsa Red.", "<foto settings-tree><ir 110,213><clic>"),
            ("pulsa Proxy.", "<ir 110,341><clic>"),
            ("pulsa Región.", "<ir 110,149><clic>"),
            ("pulsa Moneda.", "<ir 110,213><clic>"),
            ("pulsa plegar.", "<ir 44,149><clic>"),
            ("pulsa desplegar.", "<foto settings-tree-closed><clic>"),
            ("pulsa la marca de Teclado.", "<ir 44,437><clic>"),
            ("pulsa tres abajo.", "<abajo><abajo><abajo>"),
            ("pulsa dos arriba.", "<arriba><arriba>"),
            ("pulsa doble en Teclado.", "<ir 110,405><doble>"),
            ("pulsa Fecha y hora.", "<ir 110,117><clic>"),
            ("pulsa Idioma.", "<ir 110,181><clic>"),
            (
                "escribe énfasis.",
                "<ctrl+f>enfasis<foto settings-tree-search><intro>",
            ),
            ("borra lo escrito.", "<ctrl+f><esc>"),
            ("cerrar", "<alt+f4>"),
        ],
        expected: &[
            "empieza bien: true",
            "árbol: 14 pasos, 0 fallos",
            "buscado: true 1",
            "todas: true",
            "saltos: 870 de 870",
            "ráfagas: 30 de 30",
            "cerrada: Ok(Some(0))",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: SETTINGS_BLUETOOTH,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\settings_bluetooth.exe",
        disk: true,
        network: false,
        keys: &[
            ("foto del número.", "<foto settings-bluetooth-number>"),
            ("cambia el PIN.", "radio: pin 1234"),
            ("escribe el PIN.", "1234<foto settings-bluetooth-pin><tab> "),
            ("foto de agregar.", "<foto settings-bluetooth-add>"),
            (
                "foto de los dispositivos.",
                "<foto settings-bluetooth-devices>",
            ),
            ("cierra.", "<alt+f4>"),
        ],
        expected: &[
            "detectable: true",
            "teclado: true",
            "móvil: true",
            "el móvil no se conecta: true",
            "pide el PIN: true",
            "ratón: true",
            "otro ratón: true",
            "desconectado: true",
            "conectado: true",
            "quitado: true",
            "apagado: true",
            "encendido: true",
            "cerrada: Some(0)",
            "[ok] settings-bluetooth",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: SETTINGS_WIFI,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\settings_wifi.exe",
        disk: true,
        network: false,
        keys: &[
            ("foto de las redes.", "<foto settings-wifi>"),
            (
                "escríbela mal.",
                "equivocada<foto settings-wifi-password><tab> <esperar 500><foto settings-wifi-visible>",
            ),
            ("cierra el aviso.", "<foto settings-wifi-wrong><intro>"),
            ("escríbela bien.", "contrasena"),
            ("foto de la conexión.", "<foto settings-wifi-connected>"),
            ("escribe la oculta.", "Secreta<tab><tab>contrasena"),
            ("foto de la oculta.", "<foto settings-wifi-hidden>"),
            ("cierra.", "<alt+f4>"),
        ],
        expected: &[
            "redes: true",
            "la oculta no sale: true",
            "avisa del fallo: true",
            "no la recuerda: true",
            "dentro: true",
            "la recuerda: true",
            "fuera: true",
            "dentro sin preguntar: true",
            "en la oculta: true",
            "avisa de que es abierta: true",
            "en la abierta: true",
            "olvidada: true",
            "apagado: true",
            "encendido, y vuelve a una conocida: true",
            "cerrada: Some(0)",
            "[ok] settings-wifi",
            PROGRAMS_DONE,
        ],
    },
    // The sound, also from the settings window. It restarts in the middle.
    Scenario {
        name: SETTINGS_SOUND,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\settings_sound.exe",
        disk: true,
        network: false,
        keys: &[
            ("baja el volumen.", "<tab><inicio>"),
            ("sube el volumen.", "<derecha><derecha><derecha>"),
            ("foto del sonido.", "<esperar 1000><foto settings-sound>"),
            (
                "foto de los programas.",
                "<esperar 1000><foto settings-sound-programs>",
            ),
            ("cierra la ventana.", "<alt+f4>"),
        ],
        expected: &[
            "al empezar: [100, 100]",
            "salida: Altavoces",
            "formato: 2 canales, 16 bits, 48000 Hz",
            "volumen: 100 %",
            "balance: Centro",
            "a cero: true, 0 %",
            "tres pasos: true, 3 %",
            "arrastrado: true, y escrito: true",
            "sigue ahí: true",
            "a la derecha: true, Derecha 100",
            "por el silencio: true, 0, true",
            "silenciado: true",
            "y otra vez no: true",
            "cambiado desde fuera: true",
            "la prueba suena: true",
            "mono: [true, true, false]",
            "la segunda acaba: true",
            "sale en la lista: true",
            "su volumen: true, silenciado: true",
            "el de todo no cambia: [30, 30]",
            "restablecido: Some((100, false, true))",
            "cerrada: Some(0)",
            "se guarda solo: true",
            "Reiniciando.",
            "tras reiniciar: [37, 37], silenciado: true, mono: true",
            "Apagando.",
        ],
    },
    // The keyboards, also from the settings window. The keys go by their codes: what each one types
    // is what is being tested.
    Scenario {
        name: SETTINGS_KEYBOARD,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\settings_keyboard.exe",
        disk: true,
        network: false,
        keys: &[
            ("escribe en español.", "<tab><tab><tab>ñ´a@´´Y"),
            ("mantén pulsada.", "<códigos 2d><esperar 1500><códigos ad>"),
            (
                "mantén otra vez.",
                "<tab><códigos 11><esperar 2200><códigos 91>",
            ),
            ("foto del teclado.", "<foto settings-keyboard>"),
            (
                "foto de las distribuciones.",
                "<foto settings-keyboard-layouts>",
            ),
            (
                "cambia con Windows.",
                "<tab><tab><tab><win+ ><códigos 15 95 2c ac><win+ ><códigos 1e 9e 2c ac>",
            ),
            (
                "cambia con Alt.",
                "<códigos 38 2a aa b8 15 95><códigos 2a 38 b8 aa 15 95><códigos 38 2a b8 aa 1e 9e>",
            ),
            ("vuelve.", "<códigos 38 2a aa b8 15 95>"),
            (
                "de una en una.",
                "<tab><tab><tab><códigos 2a aa 1e 9e 1e 9e><códigos 2a aa 2a aa 1e 9e 1e 9e><códigos 2a aa 1e 9e><códigos e0 38 e0 b8 10 90>",
            ),
            ("dos a la vez.", "<códigos 2a 1e 9e aa 1e 9e>"),
            ("foto de la accesibilidad.", "<foto settings-keyboard-aids>"),
            (
                "dos veces seguidas.",
                "<tab><esperar 1300><tab><esperar 1300><tab><códigos 1e 9e 1e 9e 30 b0>",
            ),
            (
                "corta y larga.",
                "<códigos 0f><esperar 900><códigos 8f><códigos 0f><esperar 900><códigos 8f><códigos 0f><esperar 900><códigos 8f><códigos 1e 9e><códigos 30><esperar 900><códigos b0>",
            ),
            ("cierra la ventana.", "<alt+f4>"),
            (
                "escribe en la consola: ",
                "<códigos 15 95 2c ac 0d 8d 12 92><intro>",
            ),
        ],
        expected: &[
            "al empezar: 0000040A [\"040A0C0A\"]",
            "siguen: 0000040A 8",
            "no hay: 0",
            "quedan: 0000040A [\"040A0C0A\"]",
            "se repite: 1 31",
            "distribución: Español",
            "retraso: 500 ms",
            "velocidad: 30 por segundo",
            "escrito: \"ñá@´´Y\"",
            "más despacio: 3 0, 1000 ms, 2 por segundo",
            "repetidas: true",
            "la segunda acaba: true",
            "hay para añadir: true",
            "al principio: [\"Español\"]",
            "añadidas: [\"Español\", \"Alemán\", \"Griego\"] [\"040A0C0A\", \"04070407\", \"04080408\"]",
            "en uso: 0000040A",
            "con Windows y espacio: \"zyαζ\"",
            "se ve: true",
            "con Alt y Mayús: \"zyαζyzα\"",
            "la primera otra vez: \"zyαζyzαy\" 0000040A",
            "predeterminada: true 00000407",
            "quitada: true [\"04070407\", \"040A0C0A\"]",
            "teclas especiales: 183",
            "de una en una: \"AaAAa@\"",
            "dos a la vez: \"AaAAa@Aa\" 182",
            "filtro: 3 0 true, bloqueo: 3",
            "dos veces seguidas: \"ab\"",
            "solo uno: true 0",
            "corta y larga: \"b\"",
            "cerrada: Some(0)",
            "Reiniciando.",
            "tras reiniciar: 00000407 [\"04070407\", \"040A0C0A\"]",
            "se repite: 3 0",
            "ayudas: 182 3 2",
            "en la consola: \"zyé\"",
            "Apagando.",
        ],
    },
    // The mouse, also from the settings window. It restarts in the middle.
    Scenario {
        name: SETTINGS_MOUSE,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\settings_mouse.exe",
        disk: true,
        network: false,
        keys: &[
            (
                "pulsa la casilla.",
                "<foto settings-mouse-start><ir 460,166><clic>",
            ),
            ("pulsa con el izquierdo.", "<clic>"),
            ("pulsa con el derecho.", "<derecho>"),
            ("foto del ratón.", "<foto settings-mouse>"),
            ("foto de la red.", "<foto settings-mouse-no-network>"),
        ],
        expected: &[
            "al empezar: velocidad 10, aceleración [0, 0, 0], rueda 3 y 3, doble clic 500, cambiados false",
            "una muesca: 3",
            "cambiar: [0, 0, 1, 1] [0, 1] [1, 1, 1]",
            "doble clic: 1 5000",
            "otro: 1",
            "cambiado: velocidad 1, aceleración [6, 10, 1], rueda 7 y 5, doble clic 300, cambiados true",
            "otra muesca: 7",
            "una página: 1",
            "y otra: true",
            "ya estaban: 1",
            "ya no: 0",
            "como al principio: velocidad 10, aceleración [0, 0, 0], rueda 3 y 3, doble clic 500, cambiados false",
            "se ve: [\"10\", \"3 líneas\", \"500 ms\"]",
            "sin panel: true",
            "casilla: true",
            "arrastrado: [\"20\", \"Una página\", \"200 ms\"] velocidad 20, aceleración [6, 10, 1], rueda -1 y 3, doble clic 200, cambiados false",
            "botón: true",
            "con el izquierdo: true",
            "con el derecho: true",
            "desde fuera: true",
            "Reiniciando.",
            "tras reiniciar: velocidad 4, aceleración [6, 10, 1], rueda -1 y 3, doble clic 200, cambiados true",
            "Apagando.",
        ],
    },
    // The page file, which is applied on restarting.
    Scenario {
        name: SETTINGS_MEMORY,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\settings_memory.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            r#"tamaños ["", ""], se pueden cambiar: false"#,
            r"personalizado: true C:\pagefile.sys 100 300",
            r#"arranque 1: C:\pagefile.sys, 100 MB, 0 MB en uso; tamaños ["100", "300"], se pueden cambiar: true"#,
            "ninguno: true «»",
            r#"arranque 2: No hay; tamaños ["", ""], se pueden cambiar: false"#,
            "existe: false",
            r"automático: true ?:\pagefile.sys",
            r"arranque 3: C:\pagefile.sys, ",
            "Apagando.",
        ],
    },
    // What programs copy from the screen, and the screenshots of RustShell: with Windows+Shift+S, and
    // with Print Screen and the first button of its panel.
    Scenario {
        name: SCREEN_CAPTURE,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\screen_capture.exe recording;C:\Pruebas\screen_capture.exe",
        disk: true,
        network: false,
        keys: &[
            (
                "teclas: ahora.",
                "<códigos e0 5b 2a 1f 9f aa e0 db><esperar 2000><ir 250,250><esperar 500><arrastrar 300,200>",
            ),
            (
                "teclas: hecho.",
                "<esperar 1000><foto screen-capture-notice>",
            ),
            (
                "panel: ahora.",
                "<códigos e0 37 e0 b7><esperar 1500><foto screen-capture-panel><ir 309,102><clic><esperar 2000><ir 250,250><esperar 500><arrastrar 300,200>",
            ),
            ("panel: hecho.", "<esperar 1000><foto screen-capture-done>"),
        ],
        expected: &[
            "grabando, atrasadas: 0",
            "grabando, seguido: true",
            "entera: true true true",
            "sin el puntero: true",
            "con un trozo fuera: true true 0",
            "reducida: true true",
            "un punto: true true",
            "quitada: true",
            "teclas, portapapeles: 300 x 200",
            "teclas, colores: true",
            "teclas, archivo: true true",
            "panel, portapapeles: 300 x 200",
            "panel, colores: true",
            "panel, archivo: true true",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: SCREEN_CAPTURE_LARGE,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\screen_capture.exe large",
        disk: true,
        network: false,
        keys: &[("grande: ahora.", "<ventana 3840,2160>")],
        expected: &[
            "4K: true",
            "entera: true true true",
            "sin el puntero: true",
            "con un trozo fuera: true true 0",
            "reducida: true true",
            "un punto: true true",
            "quitada: true",
            "dejada en el portapapeles: true true",
            "la misma: true",
            PROGRAMS_DONE,
        ],
    },
    // The options of the taskbar, that it follows at once.
    Scenario {
        name: SETTINGS_TASKBAR,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\settings_taskbar.exe",
        disk: true,
        network: false,
        keys: &[
            ("foto arriba.", "<foto settings-taskbar-top>"),
            ("foto izquierda.", "<foto settings-taskbar-left>"),
            ("foto derecha.", "<foto settings-taskbar-right>"),
            ("foto etiquetas.", "<foto settings-taskbar-labels>"),
            ("foto pequeña.", "<foto settings-taskbar-small>"),
            (
                "foto escondida.",
                "<esperar 1500><foto settings-taskbar-hidden>",
            ),
            (
                "foto asomada.",
                "<ir 500,767><esperar 1500><foto settings-taskbar-shown>",
            ),
            (
                "pulsa el menú.",
                "<ir 500,767><esperar 1500><derecho><esperar 1000><foto settings-taskbar-menu><arriba><intro>",
            ),
        ],
        expected: &[
            "antes: - - - - - - - - - - -",
            "de antes: 1 1 0 2 0 2 0 1 0 1 1 true",
            "se ve: Arriba, En el centro, Normal, Cuadro de búsqueda, Siempre, sin etiquetas, Cuando se llene la barra | [false, true, false, true, true]",
            "izquierda: true",
            "al principio: true true",
            "derecha: true",
            "abajo: true",
            "a la izquierda: true",
            "cambiado: true",
            "pequeña: true",
            "sin red: true",
            "escondida: true",
            "se ve: Abajo, A la izquierda, Pequeño, Oculta, Nunca, Siempre | [true, false, true, false, false]",
            "queda: 3 0 1 0 2 0 1 0 1 0 0",
            "otra vez: 3 0 1 0 2 0 1 0 1 0 0 true",
            "desde el menú: true",
            PROGRAMS_DONE,
        ],
    },
    // The background, the colors, the desktop, Start, the pointer and the themes.
    Scenario {
        name: SETTINGS_PERSONALIZATION,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\settings_personalization.exe",
        disk: true,
        network: false,
        keys: &[
            ("foto fondo.", "<foto settings-personalization-background>"),
            (
                "foto presentación.",
                "<foto settings-personalization-slides>",
            ),
            ("foto colores.", "<foto settings-personalization-colors>"),
            (
                "foto iconos grandes.",
                "<foto settings-personalization-large-icons>",
            ),
            (
                "foto sin iconos.",
                "<foto settings-personalization-no-icons>",
            ),
            ("foto puntero.", "<foto settings-personalization-pointer>"),
            ("foto tema.", "<foto settings-personalization-theme>"),
            ("foto archivo.", "<foto settings-personalization-file>"),
            (
                "foto sin archivo.",
                "<foto settings-personalization-no-file>",
            ),
        ],
        expected: &[
            "fondo: «» Color liso",
            "imagen: true",
            "está: true",
            "otra imagen: true",
            "color liso: true",
            "verde: true",
            "presentación: true",
            "vuelve: true",
            "énfasis: 0078d7",
            "barra oscura: true",
            "aplicaciones oscuras: true",
            "oro: true",
            "títulos: true",
            "según el fondo: true",
            "escritorio: [true, false]",
            "sin iconos: true",
            "con iconos: true",
            "sin lo que suena: true",
            "puntero: (1, 16777215, 0)",
            "grande: true",
            "amarillo: (6, 16776960, 0)",
            "guardado: true",
            "el de siempre: true",
            "el guardado: true",
            "archivo: true",
            "borrado: true",
            "de archivo: true",
            "predeterminados: true",
            PROGRAMS_DONE,
        ],
    },
    // The layout in use, in the taskbar.
    Scenario {
        name: TASKBAR_KEYBOARD,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\settings_keyboard.exe taskbar",
        disk: true,
        network: false,
        keys: &[
            (
                "pulsa la barra.",
                "<foto taskbar-keyboard><ir 856,744><clic>",
            ),
            ("otra vez.", "<foto taskbar-keyboard-changed><clic>"),
        ],
        expected: &["con un clic: true true", "con otro: true", PROGRAMS_DONE],
    },
    // The Bluetooth icon of the taskbar and its menu, with the made-up radio.
    Scenario {
        name: TASKBAR_BLUETOOTH,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\bluetooth.exe taskbar",
        disk: true,
        network: false,
        keys: &[
            (
                "pulsa el altavoz.",
                "<foto taskbar-bluetooth-icon><ir 859,744><clic><esperar 1000><foto taskbar-bluetooth-menu><abajo><abajo><intro>",
            ),
            (
                "otra vez.",
                "<foto taskbar-bluetooth-apart><clic><esperar 1000><abajo><abajo><intro>",
            ),
            ("apágalo.", "<clic><esperar 1000><abajo><intro>"),
            (
                "enciéndelo.",
                "<clic><esperar 1000><foto taskbar-bluetooth-off><abajo><intro>",
            ),
            ("abre la página.", "<clic><esperar 1000><arriba><intro>"),
            ("foto de la página.", "<foto taskbar-bluetooth-page>"),
        ],
        expected: &[
            "desconectado: true",
            "conectado: true",
            "apagado: true",
            "encendido: true",
            "página: true",
            PROGRAMS_DONE,
        ],
    },
    // The language of the programs: the texts of each one and those that are apart, also chosen from
    // the settings window. It restarts at the end.
    Scenario {
        name: SETTINGS_LANGUAGE,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\settings_language.exe",
        disk: true,
        network: false,
        keys: &[
            ("foto del idioma.", "<foto settings-language>"),
            ("cierra la ventana.", "<alt+f4>"),
        ],
        expected: &[
            "del usuario: 11 2 es-ES.en-US..",
            "con números: 11 2 0C0A.0409..",
            "del hilo: 11 4 es-ES.es.en-US.en..",
            "del programa: 11 0 ..",
            "números: c0a c0a c0a",
            "textos: árbol, house, Wort, aparte, alone",
            "el programa, en francés: 2 arbre",
            "el hilo, en alemán: 1 Baum",
            "todos: 11 8 de.fr-CA.fr.de-DE.es-ES.es.en-US.en..",
            "otro hilo: arbre",
            "de otra manera: 40c arbre",
            "como antes: árbol",
            "los que hay: [0, 0, 0, 1815, 1815, 0]",
            "al principio: [\"Español (España)\", \"Inglés (Estados Unidos)\"]",
            "    11 2 es-ES.en-US.. | árbol, house, Wort, aparte, alone",
            "preferido: true [\"Francés (Francia)\", \"Español (España)\", \"Inglés (Estados Unidos)\"]",
            "    11 3 fr-FR.es-ES.en-US.. | arbre, house, Wort, à part, alone",
            "quitado: true [\"Francés (Francia)\", \"Inglés (Estados Unidos)\"]",
            "alemán: true",
            "    11 3 de-DE.fr-FR.en-US.. | Baum, Haus, Wort, à part, alone",
            "cerrada: Some(0)",
            "Reiniciando.",
            "tras reiniciar:",
            "Apagando.",
        ],
    },
    // The screen, also from the settings window and with the desktop open. It restarts at the end.
    Scenario {
        name: SETTINGS_DISPLAY,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\settings_display.exe",
        disk: true,
        network: false,
        keys: &[
            ("foto: pequeña.", "<foto display-small>"),
            ("foto: rampa.", "<foto display-ramp>"),
            ("foto: pantalla.", "<foto display-page>"),
            ("foto: elegida.", "<foto display-chosen>"),
            ("foto: de lado.", "<foto display-turned>"),
            ("foto: brillo.", "<foto display-dark>"),
            ("foto: cálida.", "<foto display-warm>"),
            ("foto: tono.", "<foto display-tint>"),
            ("cierra la ventana.", "<alt+f4>"),
            ("foto: reinicio.", "<foto display-kept>"),
        ],
        expected: &[
            "modo: 1024x768, 32 bits, giro 0, (1024, 768)",
            "modos: true, true, true",
            "uno que no hay: -2",
            "solo probar: 0, 1024x768, 32 bits, giro 0, (1024, 768)",
            "cambiar: 0, 800x600, 32 bits, giro 0, (800, 600)",
            "volver: 0, 1024x768, 32 bits, giro 0, (1024, 768)",
            "juego: 0, 640x480, 32 bits, giro 0, (640, 480)",
            "al acabar el juego: true, 1024x768, 32 bits, giro 0, (1024, 768)",
            "rampa: [0, 32896, 65535]",
            "otra: true, true",
            "la barra: true",
            "resoluciones: true",
            "orientaciones: 4",
            "frecuencia: 60 Hz",
            "escala: 100 %",
            "elegida: true",
            "pregunta: true",
            "deshecha: true",
            "sin pregunta: true",
            "otra: true",
            "a los 8 s: (800, 600)",
            "sola: true",
            "de lado: true",
            "giro: 768x1024, 32 bits, giro 1, (768, 1024)",
            "derecha: true",
            "otra vez: true",
            "conservada: true",
            "brillo: true",
            "escrito: true",
            "todo el brillo: 100",
            "horas: 48",
            "cálida: [1, 100]",
            "con horario: 1",
            "a su hora: true, 1",
            "a mano se queda: true",
            "se hace de día: true",
            "se hace de noche: true",
            "sin horario: [0, 0]",
            "tonos: 7",
            "menta: true",
            "activado: true",
            "intensidad: 100",
            "cerrada: Some(0)",
            "Reiniciando.",
            "tras reiniciar: 1280x800, 32 bits, giro 0, (1280, 800)",
            "colores: 100, 100, 1, bde8cf, 100",
            "Apagando.",
        ],
    },
    // The network, from the settings window and with the keyboard.
    Scenario {
        name: SETTINGS_NETWORK,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\settings_network.exe",
        disk: true,
        network: true,
        keys: &[
            (
                "escribe en red",
                "<foto settings-network><tab><tab><tab>Casa<esperar 300><foto settings-network-name><tab> ",
            ),
            // After changing the name, the focus is in the field.
            (
                "apagar la tarjeta",
                "<mayús+tab> <esperar 3000><foto settings-network-off>",
            ),
            ("encender la tarjeta", " "),
            // The button that changes the name is off, and is skipped.
            (
                "elegir la red privada",
                "<tab><tab><abajo><esperar 1500><foto settings-network-private>",
            ),
            (
                "escribe en ipv4",
                "<foto settings-ipv4><tab><tab><abajo><tab>10.0.2.77<tab><tab><tab><tab>9.9.9.9<esperar 300><foto settings-ipv4-manual><tab> ",
            ),
            // Now it is in the last field.
            (
                "volver a la automática",
                "<esperar 2000><foto settings-ipv4-saved><mayús+tab><mayús+tab><mayús+tab><mayús+tab><mayús+tab><arriba><tab><arriba><esperar 300><foto settings-ipv4-automatic><tab> ",
            ),
            (
                "escribe en ipv6",
                "<foto settings-ipv6><tab><tab><abajo><tab>2001:db8::5<tab><tab><tab><tab><esperar 300><foto settings-ipv6-manual> ",
            ),
            (
                "escribe en proxy",
                "<foto settings-proxy><tab> <tab>proxy.casa<tab>8080<tab>*.casa<tab> <esperar 300><foto settings-proxy-on><tab> <esperar 1500><foto settings-proxy-saved>",
            ),
            ("cerrar", "<alt+f4>"),
        ],
        expected: &[
            "Estado: Conectado a 1 Gbps",
            "Dirección IPv4: 10.0.2.15/24, automática",
            "Puerta de enlace: 10.0.2.2",
            "cambia de nombre: true",
            "se apaga: true",
            "se enciende: true",
            "otra vez con dirección: true",
            "es privada: true",
            "IPv4 a mano: true",
            "IPv4 automática: true",
            "IPv6 a mano: true",
            "proxy: true",
            "servidor: true",
            "excepciones: true",
            "cerrada: true",
            PROGRAMS_DONE,
        ],
    },
    // What is chosen is still there after restarting.
    Scenario {
        name: NETWORK_STARTUP,
        firmware: Firmware::Bios,
        command_line: "",
        disk: true,
        network: true,
        keys: &[
            (
                r"> C:\Windows\RustShell\rust-shell.exe",
                "<esperar 8000><win><esperar 1500>terminal<esperar 1000><intro>",
            ),
            (
                r"C:\>",
                r#"sudo cmd /c "netsh interface ipv4 set address Ethernet static 10.0.2.88 255.255.255.0 10.0.2.2 & netsh interface set interface Ethernet newname=Casa category=private"<intro><esperar 5000><izquierda><intro><esperar 5000>reboot<intro>"#,
            ),
            ("Reiniciando.", "<esperar 100>"),
            (
                r"> C:\Windows\RustShell\rust-shell.exe",
                // What it waits for is already there from the first time.
                "<esperar 20000><win><esperar 1500>terminal<esperar 1000><intro><esperar 5000>ipconfig /all<intro><esperar 2000>netsh interface show category<intro>",
            ),
        ],
        expected: &[
            "Reiniciando.",
            "Adaptador de Ethernet Casa:",
            ".: 10.0.2.88",
            "Casa: red privada",
        ],
    },
    Scenario {
        name: "network",
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\red.exe;C:\Pruebas\completas.exe internet;C:\Windows\System32\w32tm.exe /resync",
        disk: true,
        network: true,
        keys: &[],
        expected: &[
            "[ok] red",
            "descarga cifrada: 200 true",
            "En hora. Se ha movido ",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "manager",
        firmware: Firmware::Bios,
        command_line: r#"run=C:\Windows\System32\gestor.exe run ripgrep -n licencia "C:\Program Files\Gestor\ripgrep";"C:\Program Files\Gestor\bin\rg.exe" --color never --files "C:\Program Files\Gestor\bin";C:\Windows\System32\gestor.exe outdated;C:\Windows\System32\gestor.exe remove ripgrep;"C:\Program Files\Gestor\bin\rg.exe""#,
        disk: true,
        network: true,
        keys: &[],
        expected: &[
            "Comprobada con su SHA-256",
            // ripgrep itself finds it in its folder.
            "=Unlicense OR MIT",
            // The command the manager adds, and removes with the app.
            "\nC:\\Program Files\\Gestor\\bin\\rg.exe\n",
            "[no se puede ejecutar: error 0xc0000034]",
            "al día",
            "ripgrep: quitada",
            PROGRAMS_DONE,
        ],
    },
];

/// Tests that only run programs and look at what they write: those of each group go one after another
/// in the same machine. Each one must leave things so that the next ones do not notice. None may
/// restart, type, look at the sound or need a machine, files or a disk of its own.
const TOGETHER: [(&str, &[&str]); 3] = [
    (
        "together-programs",
        &[
            "avx",
            CPP_LIBRARY,
            TYPES,
            CONFINED,
            "reg",
            "packages",
            "msi-library",
            "extras",
            "tab-key",
            "modern",
            "folder-dates",
        ],
    ),
    (
        "together-system",
        &[
            JOBS,
            "operations",
            "signed-messages",
            "services",
            "remote-calls",
            "drivers",
            "event-log",
            "event-schemas",
            "tasks",
            "old-tasks",
            "permissions",
            "object-permissions",
            "audit",
        ],
    ),
    (
        "together-drawing",
        &[
            MODEL,
            "languages",
            "huge-window",
            GDIPLUS,
            DIRECTWRITE,
            LETTERS,
        ],
    ),
];

/// Runs several tests in one machine, and says what has come of each. The ones that it could not get to
/// have nothing.
fn test_together(
    name: &str,
    scenarios: &[&Scenario],
    build: &Build,
    folder: &Path,
) -> Vec<Option<Result>> {
    let programs = scenarios.iter().map(|one| one.command_line);
    let lines: Vec<&str> = programs
        .map(|line| line.strip_prefix("run=").unwrap_or(line))
        .collect();
    let whole = Scenario {
        name,
        firmware: Firmware::Bios,
        command_line: &format!("run={}", lines.join(";")),
        disk: true,
        network: false,
        keys: &[],
        expected: &[PROGRAMS_DONE],
    };
    let result = run_temporary(
        &whole,
        build,
        folder,
        TEST_MEMORY_MEGABYTES,
        None,
        None,
        |vm| wait_output(vm, &whole, None),
    );
    if let Err(error) = result {
        println!("[{name}] {error}");
    }
    let log = fs::read(folder.join(format!("{name}.log"))).unwrap_or_default();
    let parts = split_output(&String::from_utf8_lossy(&log), &lines);
    let mut parts = parts.into_iter();
    let check = |scenario: &&Scenario| {
        let part = parts.next()??;
        Some(check_part(scenario, &part, folder))
    };
    scenarios.iter().map(check).collect()
}

/// What each of them wrote, if it got to the end. `lines` are the programs of each one.
fn split_output(log: &str, lines: &[&str]) -> Vec<Option<String>> {
    let log = log.replace('\r', "");
    let mut rest = log.as_str();
    let mut parts = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let start = |line: &str| format!("> {}\n", line.split(';').next().unwrap_or(line));
        let end = match lines.get(index + 1) {
            Some(next) => start(next),
            None => PROGRAMS_DONE.into(),
        };
        let part = rest
            .find(&start(line))
            .and_then(|from| Some((from, from + rest[from..].find(&end)?)));
        parts.push(part.map(|(from, to)| {
            let part = format!("{}{PROGRAMS_DONE}\n", &rest[from..to]);
            rest = &rest[to..];
            part
        }));
    }
    parts
}

fn check_part(scenario: &Scenario, part: &str, folder: &Path) -> Result {
    fs::write(folder.join(format!("{}.log", scenario.name)), part)?;
    if let Some(missing) = scenario.expected.iter().find(|text| !part.contains(**text)) {
        return Err(format!("«{missing}» does not appear. Serial port:\n{part}").into());
    }
    check_saved(scenario, folder)
}

/// What is asked of a machine: a test, or several with the name of their group.
type Round<'a> = (Option<&'static str>, Vec<&'a Scenario<'static>>);

/// The chosen tests, each group first.
fn rounds<'a>(selected: &[&'a Scenario<'static>]) -> Vec<Round<'a>> {
    let mut alone = selected.to_vec();
    let mut rounds = Vec::new();
    for (name, members) in TOGETHER {
        let chosen = |scenario: &&Scenario| members.contains(&scenario.name);
        // One by itself has nothing to gain.
        if alone.iter().filter(|one| chosen(one)).count() > 1 {
            let (group, others) = alone.into_iter().partition(chosen);
            rounds.push((Some(name), group));
            alone = others;
        }
    }
    rounds.extend(alone.into_iter().map(|one| (None, vec![one])));
    rounds
}

/// Whether it runs programs, or uses the clipboard, of the system that the tests start from.
fn needs_windows(scenario: &Scenario) -> bool {
    scenario.command_line == COMPARE
        || scenario.command_line.contains(SERVER)
        || [SHARED_CLIPBOARD, SAVED_STATE[0]].contains(&scenario.name)
}

/// How many test machines are on at the same time. Each one has up to four processors, and a computer
/// that is not for this, such as a server, has to go on doing the rest.
fn parallel_machines() -> usize {
    match cfg!(windows) {
        true => PARALLEL_VMS,
        false => thread::available_parallelism()
            .map_or(1, |all| all.get() / 4)
            .clamp(1, PARALLEL_VMS),
    }
}

fn test(names: &[&str]) -> Result {
    // To test everything, as they go in the ISO.
    PROFILE.get_or_init(|| if names.is_empty() { "usuario" } else { "quick" });
    let selected = SCENARIOS
        .iter()
        .filter(|s| names.is_empty() || names.contains(&s.name));
    let (only_there, selected): (Vec<&Scenario>, Vec<&Scenario>) =
        selected.partition(|scenario| !cfg!(windows) && needs_windows(scenario));
    for scenario in only_there {
        println!("[left out] {}: it needs Windows", scenario.name);
    }
    let is_unknown = |name: &&&str| SCENARIOS.iter().all(|s| s.name != **name);
    if let Some(name) = names.iter().find(is_unknown) {
        let all = SCENARIOS.map(|s| s.name).join(", ");
        return Err(format!("no such test: {name}; there is: {all}").into());
    }
    if names.is_empty() {
        components::check()?;
    }
    let build = build_all()?;
    let folder = root().join("target/test-vm");
    fs::create_dir_all(&folder)?;
    let rounds = rounds(&selected);
    let next = AtomicUsize::new(0);
    let failures = AtomicUsize::new(0);
    thread::scope(|s| {
        for _ in 0..parallel_machines() {
            s.spawn(|| {
                let alone = |scenario: &Scenario, note: &str| {
                    let start = Instant::now();
                    match test_scenario(scenario, &build, &folder) {
                        Ok(()) => {
                            let time = start.elapsed().as_secs_f32();
                            println!("[ok] {} ({time:.0} s{note})", scenario.name);
                        }
                        Err(e) => {
                            failures.fetch_add(1, Ordering::Relaxed);
                            println!("[FAIL] {}: {e}", scenario.name);
                        }
                    }
                };
                while let Some((group, scenarios)) =
                    rounds.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    let Some(name) = group else {
                        scenarios.iter().for_each(|scenario| alone(scenario, ""));
                        continue;
                    };
                    let start = Instant::now();
                    let results = test_together(name, scenarios, &build, &folder);
                    let time = start.elapsed().as_secs_f32();
                    println!("[{name}] {} tests in {time:.0} s", scenarios.len());
                    for (scenario, result) in scenarios.iter().zip(results) {
                        match result {
                            Some(Ok(())) => println!("[ok] {} ({name})", scenario.name),
                            // Whether it is its fault or that of one before it is seen on its own.
                            Some(Err(e)) => {
                                println!("[again] {}, which fails in {name}: {e}", scenario.name);
                                alone(scenario, &format!(", but it fails in {name}"));
                            }
                            None => alone(scenario, &format!(", {name} did not get to it")),
                        }
                    }
                }
            });
        }
    });
    println!("Output and screenshots: {}", folder.display());
    match failures.into_inner() {
        0 => Ok(()),
        n => Err(format!("{n} of {} tests fail", selected.len()).into()),
    }
}

/// Who `w32tm.exe` asks the time: it answers that it is 14 March 2031, at 9:26:53.
struct TimeServer {
    port: u16,
    is_over: Arc<AtomicBool>,
}

impl TimeServer {
    /// With port zero, any that is free.
    fn start(port: u16) -> Result<Self> {
        /// In seconds since 1900.
        const TIME: u64 = 4_140_235_613;
        let socket = UdpSocket::bind(("127.0.0.1", port))?;
        socket.set_read_timeout(Some(Duration::from_millis(500)))?;
        let port = socket.local_addr()?.port();
        let is_over = Arc::new(AtomicBool::new(false));
        let end = is_over.clone();
        thread::spawn(move || {
            let mut request = [0; 48];
            while !end.load(Ordering::Relaxed) {
                let Ok((48, from)) = socket.recv_from(&mut request) else {
                    continue;
                };
                let mut answer = [0; 48];
                // Version 4, a server, of the second level.
                (answer[0], answer[1]) = (4 << 3 | 4, 2);
                // Its question, when it arrived and when it is answered.
                answer[24..32].copy_from_slice(&request[40..]);
                answer[32..40].copy_from_slice(&(TIME << 32).to_be_bytes());
                answer[40..].copy_from_slice(&(TIME << 32).to_be_bytes());
                // If it is lost, it asks again.
                _ = socket.send_to(&answer, from);
            }
        });
        Ok(Self { port, is_over })
    }
}

impl Drop for TimeServer {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Relaxed);
    }
}

/// Who `sockets.exe` talks to: itself on this Windows, while the tests last.
struct LocalServer {
    process: Child,
    port: u16,
}

impl LocalServer {
    fn start() -> Result<Self> {
        let mut process = Command::new(programs_dir().join("sockets.exe"))
            .arg("server")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let output = process.stdout.take().ok_or("no output")?;
        let mut line = String::new();
        BufReader::new(output).read_line(&mut line)?;
        let port = line.trim().parse();
        // Even if what it says is not understood, it must be closed.
        let mut server = Self { process, port: 0 };
        server.port = port.map_err(|_| "the sockets.exe server does not start")?;
        Ok(server)
    }

    /// The line with the address it is called by from somewhere.
    fn fill(&self, line: &str, address: &str) -> String {
        line.replace(SERVER, &format!("{address}:{}", self.port))
    }
}

impl Drop for LocalServer {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// Cuts the power at various moments and turns it back on. The machine is already
/// writing.
fn cut_power(vm: &Vm, scenario: &Scenario) -> Result {
    let last = |what: &str| -> Result<Option<u64>> {
        let log = read(vm.serial_log)?;
        let log = String::from_utf8_lossy(&log);
        // The cut may have left the last line half-done: the previous one counts.
        let mut numbers = log.rsplit(what).filter_map(|rest| rest.split_once('.'));
        Ok(numbers.find_map(|(number, _)| number.trim().parse().ok()))
    };
    for cut in 0..CUTS {
        thread::sleep(Duration::from_millis(cut * 397 % 1500));
        vm.power_off()?;
        wait_off(vm)?;
        let saved = last("asegurada: ")?;
        fs::remove_file(vm.serial_log)?;
        vm.start("headless")?;
        wait_output(vm, scenario, None)?;
        let found = last("recuperada: ")?;
        if saved.is_none() || found < saved {
            return Err(
                format!("{saved:?} had been secured and after the cut there is {found:?}").into(),
            );
        }
    }
    Ok(())
}

fn test_scenario(scenario: &Scenario, build: &Build, folder: &Path) -> Result {
    if scenario.name == POWER_CUTS[0] {
        // First on this Windows, with many more cuts and also inside the disk.
        let output = Command::new(env!("CARGO"))
            .current_dir(root())
            .args(["run", "--quiet", "--release", "--package", "cortes"])
            .output()?;
        if !output.status.success() {
            let text = [output.stdout, output.stderr].concat();
            return Err(format!("simulated:\n{}", String::from_utf8_lossy(&text)).into());
        }
    }
    if scenario.command_line == COMPARE {
        return test_compared(scenario, build, folder);
    }
    if FOREIGN_DISKS.contains(&scenario.name) {
        return test_foreign_disks(scenario, build, folder);
    }
    if scenario.name == MEMORY_UNTOUCHED {
        return test_untouched(scenario, build, folder);
    }
    if [REPORT, REPORT_UNPLUGGED].contains(&scenario.name) {
        return test_report(scenario, build, folder);
    }
    let server = match scenario.command_line.contains(SERVER) {
        true => Some(LocalServer::start()?),
        false => None,
    };
    let command_line = match &server {
        Some(server) => server.fill(scenario.command_line, HOST_FROM_VM),
        None => scenario.command_line.into(),
    };
    let time_server = match scenario.name {
        TIME_STARTUP => Some(TimeServer::start(TIME_STARTUP_PORT)?),
        _ if command_line.contains(TIME_SERVER) => Some(TimeServer::start(0)?),
        _ => None,
    };
    let command_line = match &time_server {
        Some(server) => {
            command_line.replace(TIME_SERVER, &format!("{HOST_FROM_VM}:{}", server.port))
        }
        None => command_line,
    };
    let scenario = &Scenario {
        command_line: &command_line,
        ..*scenario
    };
    let mut build = build.clone();
    if scenario.name == WITH_COREUTILS {
        build.files.extend(coreutils()?);
    }
    if scenario.name == FONTS {
        build.files.extend(font_pack()?);
    }
    if scenario.name == WITH_BASH {
        build.files.extend(coreutils()?);
        build.files.extend(unix()?);
        build.files.extend(bash_and_git()?);
    }
    // In the other one, to see its icons.
    if [WITH_COREUTILS, WATCHING].contains(&scenario.name) {
        build.files.extend(separate()?);
    }
    if [
        DESKTOP,
        SIGN_OUT,
        SIGN_IN_SCREEN,
        ATTENTION,
        SIGN_IN_RESTART,
        DESKTOP_SETTINGS,
        SETTINGS_DISPLAY,
        TASKBAR_KEYBOARD,
        TASKBAR_BLUETOOTH,
        SETTINGS_TASKBAR,
        SETTINGS_PERSONALIZATION,
        TIME_STARTUP,
        NETWORK_STARTUP,
        TASKBAR,
        TRAY,
        VOLUME_SLIDER,
        SCREEN_CAPTURE,
        DESKTOP_BIN,
        DESKTOP_DRAG,
    ]
    .contains(&scenario.name)
    {
        build.files.extend(desktop()?);
        build.files.extend(wallpapers()?);
        build.files.extend(separate()?);
    }
    if [
        SETTINGS,
        SETTINGS_NETWORK,
        SETTINGS_TREE,
        SETTINGS_MANAGER,
        SETTINGS_BLUETOOTH,
        SETTINGS_WIFI,
        SETTINGS_SOUND,
        SETTINGS_DISPLAY,
        SETTINGS_KEYBOARD,
        SETTINGS_MOUSE,
        SETTINGS_MEMORY,
        SETTINGS_LANGUAGE,
        TASKBAR_KEYBOARD,
        TASKBAR_BLUETOOTH,
        SETTINGS_TASKBAR,
        SETTINGS_PERSONALIZATION,
        DESKTOP_SETTINGS,
        VOLUME_SLIDER,
    ]
    .contains(&scenario.name)
    {
        build.files.extend(settings()?);
    }
    let draws = [DIRECT3D, DIRECT3D12, VULKAN, OPENGL, VIDEO_TEXTURES].contains(&scenario.name);
    if draws {
        build.add_graphics(scenario.name)?;
    }
    let plays = [PLAYFORGE, PLAYFORGE_FILE].contains(&scenario.name);
    if plays {
        build.files.extend(playforge()?);
        build.files.push(Installed {
            destination: CLIP.into(),
            data: read(&root().join("ejemplos/videos/h264.mp4"))?,
        });
        build.add_graphics(DIRECT3D)?;
        build.add_graphics(OPENGL)?;
    }
    if scenario.name == DESKTOP_DRAG {
        build.files.extend(arke()?);
        build.add_graphics(DIRECT3D)?;
    }
    if scenario.name == OLD_DISK {
        build.files.extend(separate()?);
        build.files.extend(playforge()?);
        build.files.push(retired());
    }
    if scenario.name == STARTUP {
        build.files.push(Installed {
            destination: SHELL.into(),
            data: read(&programs_dir().join("arranque.exe"))?,
        });
    }
    if scenario.name == SESSION_PROCESSES {
        build.files.push(Installed {
            destination: SHELL.into(),
            data: read(&programs_dir().join("session_processes.exe"))?,
        });
    }
    let is_large = plays || [OLD_DISK, DESKTOP_DRAG].contains(&scenario.name);
    let memory = match (is_large, draws) {
        (true, _) => MEMORY_MEGABYTES,
        _ if matches!(scenario.firmware, Firmware::Efi) => EFI_MEMORY_MEGABYTES,
        (false, true) => DRAWING_MEMORY_MEGABYTES,
        (false, false) => TEST_MEMORY_MEGABYTES,
    };
    let has_radio = [BLUETOOTH, SETTINGS_BLUETOOTH, TASKBAR_BLUETOOTH].contains(&scenario.name);
    let radio = match scenario.name {
        _ if has_radio => Some(Radio::bluetooth()?),
        WIFI | SETTINGS_WIFI => Some(Radio::start(air::Air::new())?),
        _ => None,
    };
    let radio = radio.as_ref();
    let result = run_temporary(scenario, &build, folder, memory, None, radio, |vm| {
        wait_output(vm, scenario, radio)?;
        if POWER_CUTS.contains(&scenario.name) {
            return cut_power(vm, scenario);
        }
        if SHUTDOWN.contains(&scenario.name) {
            wait_off(vm)?;
        }
        if scenario.name == VOLUME_SLIDER {
            watch_slider(vm)?;
            // The gear opens the sound page, with the volume of the last press.
            vm.type_keys("<ir 982,491><clic><esperar 4000><foto volume-settings>")?;
        }
        Ok(())
    });
    if let Some(radio) = radio {
        fs::write(
            folder.join(format!("{}.radio.txt", scenario.name)),
            radio.log().join("\n"),
        )?;
    }
    result?;
    if let (Some(radio), BLUETOOTH) = (radio, scenario.name) {
        sound::check_pitch(&radio.heard(), 1000.0)?;
    }
    check_saved(scenario, folder)?;
    if let Some((name, tones, limits)) = HEARD.iter().find(|heard| heard.0 == scenario.name) {
        sound::check(&sound_folder(folder, name), tones, limits)?;
    }
    if scenario.name == DIRECT3D {
        compare_saved(folder, DIRECT3D, "direct3d.exe surface", SURFACE_OUTPUT)?;
    }
    if scenario.name == COMPLETED {
        let programs = windows_programs(&folder.join(scenario.name))?;
        compare_with_windows(
            scenario,
            folder,
            &programs,
            &[COMPLETED_LINE],
            server.as_ref(),
        )?;
    }
    if scenario.name == DIRECT3D12 {
        for line in [
            "direct3d12.exe",
            "direct3d12.exe model51",
            "direct3d12.exe model6",
        ] {
            compare_saved(folder, DIRECT3D12, line, DIRECT3D12_OUTPUT)?;
        }
    } else if draws && scenario.name != VIDEO_TEXTURES {
        // Windows has its own, but prefers ones next to the program. Each test
        // uses its own folder: a DLL another test is using cannot be replaced.
        let programs = windows_programs(&folder.join(scenario.name))?;
        for library in graphics_sources(scenario.name)?
            .iter()
            .flat_map(|source| &source.libraries)
        {
            fs::copy(library, programs.join(&*file_name(library)))?;
        }
        let (built, name) = VULKAN_LIBRARY;
        fs::copy(programs_dir().join(built), programs.join(name))?;
        let line = format!("{}.exe compare", scenario.name);
        compare_with_windows(scenario, folder, &programs, &[&line], None)?;
    }
    Ok(())
}

/// Compares what some tests wrote with what Windows answered.
fn check_saved(scenario: &Scenario, folder: &Path) -> Result {
    if scenario.name == REGISTRY {
        compare_saved(folder, REGISTRY, "registro.exe", REGISTRY_OUTPUT)?;
    }
    if scenario.name == TYPES {
        compare_saved(folder, TYPES, "tipos.exe all", TYPES_OUTPUT)?;
    }
    if scenario.name == CPP_LIBRARY {
        compare_saved(folder, CPP_LIBRARY, "msvcp.exe", CPP_LIBRARY_OUTPUT)?;
    }
    if scenario.name == JOBS {
        compare_saved(folder, JOBS, "trabajos.exe", JOBS_OUTPUT)?;
    }
    if scenario.name == CONFINED {
        compare_saved(folder, CONFINED, "confinado.exe", CONFINED_OUTPUT)?;
    }
    if scenario.name == REVOKED {
        compare_saved(folder, REVOKED, "revocacion.exe", REVOKED_OUTPUT)?;
    }
    if scenario.name == MODEL {
        compare_saved(
            folder,
            MODEL,
            "enriquecido.exe compare modelo",
            MODEL_OUTPUT,
        )?;
        for (line, saved) in [
            ("enriquecido.exe compare modelo2", MODEL_2_OUTPUT),
            ("enriquecido.exe compare servicios", SERVICES_OUTPUT),
        ] {
            compare_saved(folder, MODEL, line, saved)?;
        }
    }
    let letters: &[(&str, &str)] = match scenario.name {
        DIRECTWRITE => &[
            ("layout", DIRECTWRITE_LAID),
            ("analyze", DIRECTWRITE_ANALYZED),
        ],
        LETTERS => &[
            ("vertical", DIRECTWRITE_VERTICAL),
            ("colors", DIRECTWRITE_COLORS),
            ("woff2", DIRECTWRITE_WOFF2),
            ("sets", DIRECTWRITE_SETS),
            ("remote", DIRECTWRITE_REMOTE),
        ],
        _ => &[],
    };
    for (mode, output) in letters {
        let line = format!(r"directwrite.exe {mode} C:\Windows\Fonts");
        compare_saved(folder, scenario.name, &line, output)?;
    }
    if scenario.name == DIRECT2D {
        let end = "fábrica: quedan 0\n";
        let (shapes, colors) = DIRECT2D_OUTPUT
            .split_once(end)
            .ok_or("Direct2D's saved output is missing its ending")?;
        let shapes = format!("{shapes}{end}");
        compare_saved(folder, DIRECT2D, "direct2d.exe counts", &shapes)?;
        compare_saved(folder, DIRECT2D, "direct2d.exe paint", colors)?;
        compare_saved(folder, DIRECT2D, "direct2d.exe contexts", DIRECT2D_CONTEXTS)?;
        compare_saved(folder, DIRECT2D, "direct2d.exe drawings", DIRECT2D_EFFECTS)?;
        compare_saved(folder, DIRECT2D, "direct2d.exe svg", DIRECT2D_SVG)?;
        compare_saved(folder, DIRECT2D, "direct2d.exe newer", DIRECT2D_NEWER)?;
    }
    if scenario.name == GDIPLUS {
        compare_drawings(
            folder,
            GDIPLUS,
            "gdiplus.exe more",
            GDIPLUS_MORE,
            GDIPLUS_EDGES,
        )?;
    }
    if scenario.name == SIGN_IN_TEST {
        compare_saved(folder, SIGN_IN_TEST, "sign_in.exe", SIGN_IN_OUTPUT)?;
    }
    Ok(())
}

const fn foreign_disks(name: &'static str) -> Scenario<'static> {
    Scenario {
        name,
        firmware: Firmware::Bios,
        command_line: "",
        disk: true,
        network: false,
        keys: &[],
        // What comes after starting everything that might touch the disk.
        expected: &[
            "Disco: no es de windrost ni trae permiso para darle formato: no se toca",
            "Disco: ninguno vale para C:",
            "USB: ",
        ],
    }
}

/// Starts with each disk of someone else, and looks from here at whether a single sector of it has
/// changed.
fn test_foreign_disks(scenario: &Scenario, build: &Build, folder: &Path) -> Result {
    /// Several times what it takes to save what is pending.
    const MARGIN: Duration = Duration::from_secs(4);
    let controller = match scenario.name.rsplit_once('-') {
        Some((_, "sata")) => "Disco: SATA",
        Some((_, "nvme")) => "Disco: NVMe",
        _ => "Disco: IDE",
    };
    for (kind, _) in foreign::KINDS {
        let name = format!("{}-{kind}", scenario.name);
        let scenario = &Scenario {
            name: &name,
            ..*scenario
        };
        let disk = folder.join(format!("{name}.vhd"));
        let watch = |vm: &Vm| {
            // Until it is on, nothing touches it.
            let before = folder.join(format!("{name}.before"));
            wait_output(vm, scenario, None)?;
            if !String::from_utf8_lossy(&vm.output()).contains(controller) {
                return Err(format!("{kind}: the disk has not been seen").into());
            }
            std::thread::sleep(MARGIN);
            vm.power_off()?;
            wait_off(vm)?;
            let changed = foreign::changed(&read(&before)?, &foreign::contents(&disk)?);
            fs::remove_file(&before)?;
            match changed[..] {
                [] => Ok(()),
                [first, ..] => {
                    let count = changed.len();
                    Err(format!("{kind}: {count} sectors changed, from {first}").into())
                }
            }
        };
        run_temporary(
            scenario,
            build,
            folder,
            TEST_MEMORY_MEGABYTES,
            None,
            None,
            watch,
        )?;
    }
    Ok(())
}

/// With `C:` in memory, neither the disk nor the stick that there are is used, not even to read them.
fn test_untouched(scenario: &Scenario, build: &Build, folder: &Path) -> Result {
    /// What it takes to notice a stick, and several times what it takes to save what is pending.
    const MARGIN: Duration = Duration::from_secs(6);
    let stick = stick::ALONE.path(folder);
    stick::make(
        &stick::ALONE,
        folder,
        &[("suyo.txt", b"no se toca".to_vec())],
    )?;
    let before = read(&stick)?;
    // The files are also in it.
    let memory = 2 * TEST_MEMORY_MEGABYTES;
    let disk = folder.join(format!("{}.vhd", scenario.name));
    run_temporary(scenario, build, folder, memory, None, None, |vm| {
        wait_output(vm, scenario, None)?;
        std::thread::sleep(MARGIN);
        let output = vm.output();
        let output = String::from_utf8_lossy(&output);
        for used in ["Disco: NVMe", "USB: D:"] {
            if output.contains(used) {
                return Err(format!("it has used what it must not: «{used}»").into());
            }
        }
        vm.power_off()?;
        wait_off(vm)?;
        if !disk::is_unused(&disk)? {
            return Err("the disk has changed".into());
        }
        match read(&stick)? == before {
            true => Ok(()),
            false => Err("the stick has changed".into()),
        }
    })
}

/// Starts from a stick with the image and looks from here at what it has left written. There is also a
/// disk that windrost would format and, in one of them, another stick: it must not touch either.
fn test_report(scenario: &Scenario, build: &Build, folder: &Path) -> Result {
    /// Several times what it takes to save what is pending.
    const MARGIN: Duration = Duration::from_secs(4);
    let is_unplugged = scenario.name == REPORT_UNPLUGGED;
    let other = stick::BESIDE.path(folder);
    let mut before = Vec::new();
    if !is_unplugged {
        let files = [("suyo.txt", b"no se toca".to_vec())];
        stick::make(&stick::BESIDE, folder, &files)?;
        before = read(&other)?;
    }
    let memory = 2 * TEST_MEMORY_MEGABYTES;
    let file = |end: &str| folder.join(format!("{}{end}", scenario.name));
    let (iso, stick) = (file(".iso"), file("-stick.vhd"));
    run_temporary(scenario, build, folder, memory, None, None, |vm| {
        wait_output(vm, scenario, None)?;
        // The other one turns itself off.
        if !is_unplugged {
            std::thread::sleep(MARGIN);
            vm.power_off()?;
        }
        wait_off(vm)?;
        if !is_unplugged && read(&other)? != before {
            return Err("the other stick has changed".into());
        }
        if !disk::is_unused(&file(".vhd"))? {
            return Err("the disk has changed".into());
        }
        let shape = stick::shape_of(&read(&iso)?);
        // From the first thing it says to the last one.
        let kept: &[(&str, &[&str])] = match is_unplugged {
            false => &[(
                "registro-1.txt",
                &[
                    "Pantalla: ",
                    "windrost probando",
                    "PCI: ",
                    "Teclado PS/2: funciona",
                ],
            )],
            true => &[
                ("registro-1.txt", &["Pantalla: ", "PCI: "]),
                (
                    "registro-2.txt",
                    &[
                        "Pantalla: ",
                        "ya no está",
                        "Se apaga porque has pulsado Esc",
                    ],
                ),
            ],
        };
        for (name, texts) in kept {
            let kept = String::from_utf8(stick::look_at(&shape, &stick, name)?)?;
            fs::write(file(&format!("-{name}")), &kept)?;
            if let Some(text) = texts.iter().find(|&&text| !kept.contains(text)) {
                return Err(format!("{name} does not have «{text}»").into());
            }
        }
        // Nothing but the volume for records has changed in the stick.
        let (image, stick) = (read(&iso)?, read(&stick)?);
        let end = shape.start as usize * 512;
        match image[..end] == stick[..end] {
            true => Ok(()),
            false => Err("the image has changed in the stick".into()),
        }
    })
}

/// Runs `COMPARED` in windrost and afterwards here.
fn test_compared(scenario: &Scenario, build: &Build, folder: &Path) -> Result {
    let server = LocalServer::start()?;
    let lines = COMPARED.map(|line| format!("{TESTS}\\{} <nul", server.fill(line, HOST_FROM_VM)));
    let command_line = format!("run={}", lines.join(";"));
    let scenario = &Scenario {
        command_line: &command_line,
        ..*scenario
    };
    run_temporary(
        scenario,
        build,
        folder,
        TEST_MEMORY_MEGABYTES,
        None,
        None,
        |vm| wait_output(vm, scenario, None),
    )?;
    let programs = windows_programs(folder)?;
    compare_with_windows(scenario, folder, &programs, &COMPARED, Some(&server))
}

/// Starts in a temporary machine, deleted when done. `watch` waits for the
/// result with it on, and a screenshot is saved afterwards. The disk is also
/// temporary, unless one to keep is given.
/// Presses the volume slider, once towards each side, and looks at the screen after each one. If it
/// is as it was before the last change, the slider has gone back. Nothing else moves there, except
/// the clock, which never goes back.
fn watch_slider(vm: &Vm) -> Result {
    /// More than the taskbar takes between two looks at the volume.
    const WATCHED: Duration = Duration::from_millis(2500);
    const PRESSES: usize = 10;
    const PLACES: [&str; 2] = ["<ir 703,620>", "<ir 894,620>"];
    let picture = vm.folder.join("volume-now.png");
    let look = || -> Result<Vec<u8>> {
        vm.screenshot(&picture)?;
        read(&picture)
    };
    let (mut failures, mut total) = (0, 0);
    for press in 0..PRESSES {
        vm.type_keys(PLACES[press % 2])?;
        std::thread::sleep(Duration::from_millis(400));
        let mut seen = vec![look()?];
        // At another moment of the taskbar's each time.
        std::thread::sleep(Duration::from_millis(70) * press as u32);
        vm.type_keys("<clic>")?;
        let start = Instant::now();
        let mut goes_back = false;
        while start.elapsed() < WATCHED {
            let now = look()?;
            total += 1;
            if seen.last() == Some(&now) {
                continue;
            }
            goes_back |= seen.contains(&now);
            seen.push(now);
        }
        if goes_back || seen.len() < 2 {
            failures += 1;
            println!(
                "  press {press}: goes back: {goes_back}, {} pictures",
                seen.len()
            );
        }
    }
    println!("  volume slider: {PRESSES} presses, {total} looks, {failures} wrong");
    match failures {
        0 => Ok(()),
        _ => Err("the volume slider does not stay where it is put".into()),
    }
}

fn run_temporary(
    scenario: &Scenario,
    build: &Build,
    folder: &Path,
    megabytes: u32,
    kept_disk: Option<&Path>,
    radio: Option<&Radio>,
    watch: impl FnOnce(&Vm) -> Result,
) -> Result {
    let file = |extension: &str| folder.join(format!("{}.{extension}", scenario.name));
    let (serial_log, png) = (file("log"), file("png"));
    let temporary = file("vhd");
    let disk = kept_disk.unwrap_or(&temporary);
    let name = format!("{}-test-{}", vm_name(), scenario.name);
    let vm = Vm {
        is_temporary: kept_disk.is_none(),
        name: &name,
        folder,
        serial_log: &serial_log,
        megabytes,
        processors: processors(scenario.firmware),
    };

    // Leftovers of an interrupted test.
    if vm.exists()? {
        if vm.is_on()? {
            vm.power_off()?;
            wait_off(&vm)?;
        }
        if kept_disk.is_some() {
            vm.remove_disk()?;
        }
        vm.delete()?;
    }
    for old in [&serial_log, &vm.earlier_log(), &png, &temporary] {
        if old.exists() {
            fs::remove_file(old)?;
        }
    }

    // It is not let go until the machine is deleted.
    let mut shared;
    let iso = if [REPORT, REPORT_UNPLUGGED].contains(&scenario.name) {
        // They write in theirs, and look at it afterwards.
        write_iso(&file("iso"), build, scenario.command_line)?;
        file("iso")
    } else {
        shared = Image::take(folder)?;
        shared.prepare(build, scenario.command_line)?;
        shared.path.clone()
    };
    vm.create()?;
    let result = (|| {
        if kept_disk.is_some() {
            enlarge_disk(None, disk)?;
        }
        let foreign = foreign::KINDS.iter().find(|(kind, _)| {
            let base = scenario.name.strip_suffix(kind);
            base.is_some_and(|base| base.starts_with(FOREIGN_DISKS[0]))
        });
        if let Some((_, kind)) = foreign {
            foreign::make(disk, *kind)?;
            fs::write(file("before"), foreign::contents(disk)?)?;
        } else if scenario.disk && !disk.exists() {
            let megabytes = match scenario.name {
                "bios-disk" => SMALL_DISK_MEGABYTES,
                _ if kept_disk.is_some() => DISK_MEGABYTES,
                name if name.starts_with("survey-") => DISK_MEGABYTES,
                _ => TEST_DISK_MEGABYTES,
            };
            match kept_disk {
                Some(_) => vbox::create_disk(disk, megabytes)?,
                None => vbox::create_test_disk(disk, megabytes)?,
            }
            disk::allow_format(disk)?;
        }
        let disk = scenario.disk.then_some(disk);
        vm.configure(&iso, disk, scenario.firmware, scenario.network)?;
        if scenario.name == WIFI_DRIVERS_TEST {
            vm.add_spare_controller()?;
        }
        let is_heard = HEARD.iter().any(|heard| heard.0 == scenario.name);
        let plays = [VOLUME_SLIDER, SETTINGS_SOUND, BLUETOOTH].contains(&scenario.name);
        if is_heard || plays || SAVED_STATE.contains(&scenario.name) {
            let sounds = sound_folder(folder, scenario.name);
            sound::prepare(&sounds)?;
            vm.plug_sound(Some(&sounds))?;
        }
        if [
            USB_INPUT,
            TOUCH,
            USB_KERNEL,
            USB_STICK,
            USB_EJECT,
            DEVICE_NOTICES,
            USB_FORMAT,
            USB_UNIX,
            SAVED_STATE[1],
            adapter::NAME,
        ]
        .contains(&scenario.name)
        {
            vm.plug_usb()?;
            match scenario.name {
                adapter::NAME => {}
                TOUCH => vm.use_touch_screen()?,
                USB_KERNEL => vm.plug_usb_disc(&iso)?,
                USB_STICK => {
                    let program = read(&programs_dir().join("shared_folders.exe"))?;
                    let files = [
                        (r"Una carpeta\año 😀 €.txt", b"con nombre raro".to_vec()),
                        ("grande.bin", shared::large()),
                        ("hola.txt", b"hola desde work".to_vec()),
                        ("programa.exe", program),
                    ];
                    stick::make(&stick::USUAL, folder, &files)?;
                    let files = [("hola.txt", b"hola desde la primera".to_vec())];
                    stick::make(&stick::PLAIN, folder, &files)?;
                    vm.add_sticks()?;
                    vm.plug_stick("0", Some(&stick::PLAIN.path(folder)))?;
                }
                USB_EJECT => {
                    let files = [("hola.txt", b"hola".to_vec())];
                    stick::make(&stick::EJECTED, folder, &files)?;
                    vm.add_sticks()?;
                }
                DEVICE_NOTICES => {
                    let files = [("hola.txt", b"hola".to_vec())];
                    stick::make(&stick::NOTICED, folder, &files)?;
                    vm.add_sticks()?;
                }
                USB_UNIX => {
                    const IMAGES: [(&str, &[u8]); 2] = [
                        ("0", include_bytes!("../../cow/tests/images/btrfs.gz")),
                        ("1", include_bytes!("../../cow/tests/images/zfs.gz")),
                    ];
                    vm.add_sticks()?;
                    for (port, packed) in IMAGES {
                        let path = folder.join(format!("stick-unix-{port}.vhd"));
                        stick::from_sectors(packed, &path)?;
                        vm.plug_stick(port, Some(&path))?;
                    }
                }
                USB_FORMAT => {
                    let files = [("hola.txt", b"hola".to_vec())];
                    stick::make(&stick::FORMATTED, folder, &files)?;
                    // So that the first time it does not take longer than the program waits.
                    stick::check(&stick::FORMATTED.path(folder))?;
                    vm.add_sticks()?;
                    vm.plug_stick("0", Some(&stick::FORMATTED.path(folder)))?;
                }
                _ => vm.use_usb_input()?,
            }
        }
        if scenario.name == MEMORY_UNTOUCHED {
            vm.plug_usb()?;
            vm.add_sticks()?;
            vm.plug_stick("0", Some(&stick::ALONE.path(folder)))?;
        }
        if [REPORT, REPORT_UNPLUGGED].contains(&scenario.name) {
            vm.plug_usb()?;
            vm.add_sticks()?;
            let stick = folder.join(format!("{}-stick.vhd", scenario.name));
            stick::from_image(&iso, &stick)?;
            vm.plug_stick("0", Some(&stick))?;
            if scenario.name == REPORT {
                vm.plug_stick("1", Some(&stick::BESIDE.path(folder)))?;
            }
            vm.take_disc_out()?;
        }
        if let Some(radio) = radio {
            vm.plug_radio(radio.port)?;
        }
        if let Some(app) = survey::shared_folder(scenario.name, folder) {
            vm.share(survey::FOLDER, &app, "E:", false)?;
        }
        if [SHARED_FOLDERS, SAVED_STATE[0]].contains(&scenario.name) {
            let all = vm.shared();
            shared::prepare(&all, &programs_dir().join("shared_folders.exe"))?;
            vm.share("trabajo", &shared::folder(&all, shared::WORK), "E:", false)?;
            let only_read = shared::folder(&all, shared::ONLY_READ);
            vm.share(shared::ONLY_READ, &only_read, "", false)?;
        }
        // Those of the disks of someone else have the kind of disk behind.
        let is_it = |name: &str| match name.starts_with(FOREIGN_DISKS[0]) {
            true => scenario.name.starts_with(name),
            false => scenario.name == name,
        };
        for (_, parts) in PARTS.iter().filter(|(name, _)| is_it(name)) {
            parts.iter().try_for_each(|&part| vm.fit(part))?;
        }
        let asks_here = [COMPARE, WATCHING, COMPLETED, TIME_SYNC, TIME_STARTUP];
        if asks_here.contains(&scenario.name) || SAVED_STATE.contains(&scenario.name) {
            vm.reach_localhost()?;
        }
        // On Linux, the gateway only answers a ping if it can be this computer.
        if !cfg!(windows) && scenario.name == "windows-commands" {
            vm.reach_localhost()?;
        }
        let has_clipboard = [SHARED_CLIPBOARD, SAVED_STATE[0]].contains(&scenario.name);
        let started = match scenario.name {
            _ if has_clipboard => clipboard::start(vm.name).and_then(|()| vm.turn_clipboard_on()),
            _ => vm.start("headless"),
        };
        let output = started.and_then(|()| watch(&vm));
        if output.is_err() {
            // In case it is a VirtualBox thing. They would be deleted with the machine.
            for (log, copy) in vm.logs().iter().zip(["vbox.log", "encendido.log"]) {
                let _ = fs::copy(log, file(copy));
            }
        }
        let (mut shot, mut cut) = (Ok(()), Ok(()));
        // While it closes, VirtualBox may reject the query. Then it is only waited for.
        if vm.is_on().unwrap_or(false) {
            shot = vm.screenshot(&png);
            cut = vm.power_off();
        }
        clipboard::stop();
        // What it refuses does not matter if it was already turning itself off.
        if let Err(error) = wait_off(&vm) {
            return cut.and(Err(error));
        }
        if cut.is_err() {
            shot = Ok(());
        }
        output.and(shot)
    })();
    // Deleting the machine also deletes the attached disk.
    let kept = match kept_disk {
        Some(disk) => vm.remove_disk().and_then(|()| vbox::forget_disk(disk)),
        None => Ok(()),
    };
    kept?;
    let deleted = vm.delete();
    result.and(deleted)
}

/// Copies the test programs to a folder without windrost's DLLs. Where they are built,
/// Windows would use some of them, such as `version.dll`, instead of its own.
fn windows_programs(folder: &Path) -> Result<PathBuf> {
    let folder = folder.join("programas");
    fs::create_dir_all(&folder)?;
    for (name, _) in PROGRAMS.iter().filter(|(_, place)| *place == TESTS) {
        fs::copy(programs_dir().join(name), folder.join(name))?;
    }
    fs::write(folder.join("comunes.exe.manifest"), MODERN_CONTROLS)?;
    Ok(folder)
}

/// Runs the same programs on this Windows and compares what they write and the
/// exit code.
fn compare_with_windows(
    scenario: &Scenario,
    folder: &Path,
    programs: &Path,
    lines: &[&str],
    server: Option<&LocalServer>,
) -> Result {
    if !cfg!(windows) {
        println!("  {}: not compared, this is not Windows", scenario.name);
        return Ok(());
    }
    let bytes = read(&folder.join(format!("{}.log", scenario.name)))?;
    let log = String::from_utf8_lossy(&bytes).replace('\r', "");
    let folder = &folder.join("windows");
    let fill = |line: &str, address| match server {
        Some(server) => server.fill(line, address),
        None => line.to_owned(),
    };
    fs::create_dir_all(folder)?;
    let mut differences = String::new();
    for line in lines {
        let (name, arguments) = line.split_once(' ').unwrap_or((line, ""));
        let mut command = Command::new(programs.join(name));
        #[cfg(windows)]
        command.raw_arg(fill(arguments, "127.0.0.1"));
        #[cfg(not(windows))]
        let _ = arguments;
        let output = command.current_dir(folder).stdin(Stdio::null()).output()?;
        let expected = String::from_utf8_lossy(&output.stdout).replace('\r', "");
        let code = output.status.code().unwrap_or_default() as u32;

        let start = format!("> {TESTS}\\{} <nul\n", fill(line, HOST_FROM_VM));
        differences += &differences_in(&log, &start, line, &expected, code);
    }
    no_differences(&differences)
}

/// Compares what a program wrote in windrost with what it wrote on Windows.
fn compare_saved(folder: &Path, scenario: &str, line: &str, expected: &str) -> Result {
    let bytes = read(&folder.join(format!("{scenario}.log")))?;
    let log = String::from_utf8_lossy(&bytes).replace('\r', "");
    let expected = expected.replace('\r', "");
    let start = format!("> {TESTS}\\{line}\n");
    no_differences(&differences_in(&log, &start, line, &expected, 0))
}

/// The same, when a few colours may be others: at most `allowed` in the whole output.
fn compare_drawings(
    folder: &Path,
    scenario: &str,
    line: &str,
    expected: &str,
    allowed: usize,
) -> Result {
    let bytes = read(&folder.join(format!("{scenario}.log")))?;
    let log = String::from_utf8_lossy(&bytes).replace('\r', "");
    let expected = expected.replace('\r', "");
    let start = format!("> {TESTS}\\{line}\n");
    let output = log.split_once(&start).map_or("", |(_, rest)| rest);
    let is_color = |word: &str| word == "-" || (word.contains('/') && word.contains('.'));
    let mut others = 0;
    let mut actual = String::new();
    // Where only colours change, they are counted and taken as equal.
    let mut lines = output.lines();
    for expected in expected.lines() {
        let own = lines.next().unwrap_or("(nothing)");
        let pairs = || own.split(' ').zip(expected.split(' '));
        let different = pairs().filter(|(one, other)| !is_same(one, other));
        let is_drawing = own.split(' ').count() == expected.split(' ').count()
            && different
                .clone()
                .all(|(one, other)| is_color(one) && is_color(other));
        if is_drawing {
            others += different.count();
        }
        actual += if is_drawing { expected } else { own };
        actual.push('\n');
    }
    let rest: Vec<&str> = lines.collect();
    let log = format!("{start}{actual}{}", rest.join("\n"));
    no_differences(&differences_in(&log, &start, line, &expected, 0))?;
    if others > allowed {
        return Err(format!("{line}: {others} colours are not those of Windows").into());
    }
    Ok(())
}

/// Do two lines say the same thing? Direct2D colours (`red.green.blue/alpha`, 8 at a time)
/// may change a little, because the graphics card rounds its own way.
fn is_same(actual: &str, expected: &str) -> bool {
    const LITTLE: i32 = 2;
    let color = |word: &str| -> Option<Vec<i32>> {
        let (parts, alpha) = word.split_once('/')?;
        let parts = parts
            .split('.')
            .chain([alpha])
            .map(|part| part.parse().ok());
        parts
            .collect::<Option<Vec<_>>>()
            .filter(|all| all.len() == 4)
    };
    let is_near = |(one, other): (&str, &str)| {
        let near = |(one, other): (&i32, &i32)| (one - other).abs() <= LITTLE;
        one == other
            || matches!((color(one), color(other)), (Some(one), Some(other))
                if one.iter().zip(&other).all(near))
    };
    let words = |line: &str| line.split(' ').count();
    words(actual) == words(expected) && actual.split(' ').zip(expected.split(' ')).all(is_near)
}

/// How what a program wrote in windrost differs from Windows. Starts
/// after `start`.
fn differences_in(log: &str, start: &str, line: &str, expected: &str, code: u32) -> String {
    let result = log
        .split_once(start)
        .and_then(|(_, rest)| rest.split_once("[código de salida: "))
        .and_then(|(output, rest)| Some((output, rest.split_once(']')?.0)));
    let Some((actual, actual_code)) = result else {
        return format!("{line}: did not finish in windrost\n");
    };
    let mut differences = String::new();
    // When a program fails, windrost's kernel adds an explanation.
    let failed = code >= 0x8000_0000;
    let mut actual_lines = actual.lines();
    for expected in expected.lines() {
        let actual = actual_lines.next().unwrap_or("(nothing)");
        if !is_same(actual, expected) {
            differences += &format!("{line}:\n  Windows: {expected}\n  windrost:   {actual}\n");
        }
    }
    if let (Some(extra), false) = (actual_lines.next(), failed) {
        differences += &format!("{line}: windrost has extra «{extra}»\n");
    }
    if actual_code != format!("{code:#x}") {
        differences +=
            &format!("{line}: code {code:#x} on Windows and {actual_code} on windrost\n");
    }
    differences
}

fn no_differences(differences: &str) -> Result {
    if differences.is_empty() {
        Ok(())
    } else {
        Err(format!("does not match Windows:\n{differences}").into())
    }
}

fn wait_output(vm: &Vm, scenario: &Scenario, radio: Option<&Radio>) -> Result {
    let expected = scenario.expected;
    let timeout = if TOGETHER.iter().any(|(name, _)| *name == scenario.name) {
        // As long as all of them need in a row.
        6 * BOOT_TIMEOUT
    } else if scenario.name == COMPARE {
        // Many programs in a row, and at the same time as other machines.
        2 * NETWORK_TIMEOUT
    } else if scenario.network {
        NETWORK_TIMEOUT
    } else if scenario.name == WIFI {
        // It starts twice, and it also waits without writing to see that nothing happens.
        2 * NETWORK_TIMEOUT
    } else if scenario.name == benchmark::NAME {
        // Here slowness is not a failure.
        5 * BOOT_TIMEOUT
    } else if [LETTERS, GDIPLUS].contains(&scenario.name) {
        // Writes thousands of lines and downloads fonts.
        3 * BOOT_TIMEOUT
    } else if scenario.name == REGISTRY {
        // Writes thousands of values.
        3 * BOOT_TIMEOUT
    } else if scenario.name == JOBS {
        // Measures for a few seconds what a program spends.
        2 * BOOT_TIMEOUT
    } else if STRESS.contains(&scenario.name) {
        4 * BOOT_TIMEOUT
    } else if scenario.name == FILE_CACHE_RESTART {
        // The service looks at what is used every so often, and the program waits for it each time.
        6 * BOOT_TIMEOUT
    } else if SHUTDOWN.contains(&scenario.name) {
        // Boots three times.
        3 * BOOT_TIMEOUT
    } else if !scenario.keys.is_empty() {
        // It types and takes photos along the way, and with other machines on it is slow.
        3 * BOOT_TIMEOUT
    } else if matches!(scenario.firmware, Firmware::Efi) {
        // Its firmware reads the whole image from the IDE drive, which is slow.
        5 * BOOT_TIMEOUT
    } else {
        BOOT_TIMEOUT
    };
    let mut keys = scenario.keys.iter().peekable();
    let start = Instant::now();
    let mut failed_at = None;
    // With other machines on it can be slow. While it keeps writing, it has not hung.
    let (mut written, mut last_change) = (0, Instant::now());
    loop {
        // Before reading: if it just shut down, everything is already written. While it closes,
        // VirtualBox may reject the query.
        let crashed = vm.crash().unwrap_or(None);
        let bytes = vm.output();
        if bytes.len() != written {
            (written, last_change) = (bytes.len(), Instant::now());
        }
        // Deleting a folder with many files is silent for some 14 s, and with several machines
        // starting at once, the first line takes even longer.
        let silence = if written == 0 {
            2 * BOOT_TIMEOUT
        } else {
            BOOT_TIMEOUT
        };
        let is_late = start.elapsed() > timeout && last_change.elapsed() > silence;
        let output = String::from_utf8_lossy(&bytes);
        if let Some((_, typed)) = keys.next_if(|(after, _)| output.contains(after)) {
            match (radio, typed.strip_prefix("radio: ")) {
                (Some(radio), Some(actions)) => radio.act(actions)?,
                _ => vm.type_keys(typed)?,
            }
            // It may have taken a long time, and what it causes has yet to come.
            last_change = Instant::now();
            continue;
        }
        let missing = expected.iter().find(|text| !output.contains(**text));
        let Some(missing) = missing else {
            return Ok(());
        };
        // After a panic, wait a moment for the message to finish coming out.
        if failed_at.is_none() && (output.contains("PÁNICO") || output.contains("EXCEPCIÓN")) {
            failed_at = Some(Instant::now());
        }
        if crashed.is_some()
            || failed_at.is_some_and(|at| at.elapsed() > Duration::from_secs(1))
            || is_late
            || start.elapsed() > 4 * timeout
        {
            let cause = crashed.map_or(String::new(), |state| {
                format!("the virtual machine has stopped («{state}»); ")
            });
            return Err(
                format!("{cause}«{missing}» does not appear. Serial port:\n{output}").into(),
            );
        }
        thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tests_together_only_run_programs() {
        for name in TOGETHER.iter().flat_map(|(_, members)| *members) {
            let scenario = SCENARIOS.iter().find(|one| one.name == *name);
            let scenario = scenario.unwrap_or_else(|| panic!("{name} does not exist"));
            assert!(scenario.command_line.starts_with("run="), "{name}");
            assert!(matches!(scenario.firmware, Firmware::Bios), "{name}");
            assert!(scenario.disk && !scenario.network, "{name}");
            assert!(scenario.keys.is_empty(), "{name}");
            assert_eq!(scenario.expected.last(), Some(&PROGRAMS_DONE), "{name}");
            assert!(PARTS.iter().all(|(part, _)| part != name), "{name}");
        }
    }

    #[test]
    fn the_output_is_split_by_test() {
        let lines = ["a.exe;b.exe", "c.exe x", "d.exe"];
        let log = "boot\r\n> a.exe\r\n1\r\n> b.exe\r\n2\r\n> c.exe x\r\n3\r\n> d.exe\r\n4\r\n";
        let first = Some(format!("> a.exe\n1\n> b.exe\n2\n{PROGRAMS_DONE}\n"));
        let second = Some(format!("> c.exe x\n3\n{PROGRAMS_DONE}\n"));
        // The last one did not finish.
        let parts = split_output(log, &lines);
        assert_eq!(parts, [first.clone(), second.clone(), None]);
        let third = Some(format!("> d.exe\n4\n{PROGRAMS_DONE}\n"));
        let parts = split_output(&format!("{log}{PROGRAMS_DONE}"), &lines);
        assert_eq!(parts, [first, second, third]);
        // Nor did it start.
        assert_eq!(split_output("boot\n", &lines), [None, None, None]);
    }
}
