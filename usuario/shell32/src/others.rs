//! Lo que quedaba de `shell32` y de las asociaciones: formas en bytes, la configuración de una
//! carpeta (`desktop.ini`), claves de una clase y nombres que no estén cogidos.

use crate::narrow::{given, in_place, pointer, sized, write};
use crate::object::method;
use crate::text::*;
use crate::{E_FAIL, E_INVALIDARG, E_NOTIMPL, S_FALSE, S_OK};
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

type Bool = i32;

const FILE_NOT_FOUND: i32 = 0x8007_0002_u32 as i32;
const NO_ASSOCIATION: i32 = 0x8007_0483_u32 as i32;

macro_rules! answers {
    ($($answer:expr => $result:ty { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            $answer
        }
    )*)* };
}

answers! {
    // Los programas de MS-DOS, que no corren, y el control de direcciones de red.
    0 => u64 {
        PifMgr_OpenProperties PifMgr_GetProperties PifMgr_SetProperties PifMgr_CloseProperties
        InitNetworkAddressControl SignalFileOpen
    }
    E_NOTIMPL => i32 {
        SHCreateDefaultExtractIcon SHCreateDefaultPropertiesOp SHCreateQueryCancelAutoPlayMoniker
    }
    // Ningún programa se ha apuntado para abrir direcciones de Internet.
    NO_ASSOCIATION => i32 { SHAssocEnumHandlersForProtocolByApplication }
    // Los archivos no guardan más propiedades que las suyas.
    S_OK => i32 { SHAddDefaultPropertiesByExt }
}

// --- Formas en bytes ---

#[unsafe(no_mangle)]
pub extern "system" fn Shell_NotifyIconA(message: u32, data: u64) -> Bool {
    crate::desktop::Shell_NotifyIconW(message, data)
}

#[unsafe(no_mangle)]
pub extern "system" fn SHGetIconOverlayIndexA(path: u64, index: i32) -> i32 {
    crate::desktop::SHGetIconOverlayIndexW(path, index)
}

#[unsafe(no_mangle)]
pub extern "system" fn SHSetFolderPathA(which: i32, token: u64, flags: u32, path: u64) -> i32 {
    crate::places::SHSetFolderPathW(which, token, flags, path)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExtractAssociatedIconA(
    module: u64,
    path: *mut u8,
    index: *mut u16,
) -> u64 {
    if path.is_null() {
        return 0;
    }
    // SAFETY: lo garantiza quien llama, aquí y en las demás.
    unsafe {
        in_place(path, |path| {
            crate::places::ExtractAssociatedIconW(module, path, index)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExtractAssociatedIconExA(
    _module: u64,
    path: *mut u8,
    index: *mut u16,
    id: *mut u16,
) -> u64 {
    if path.is_null() {
        return 0;
    }
    // SAFETY: igual.
    unsafe {
        in_place(path, |path| {
            crate::places::ExtractAssociatedIconExW(path, index, id)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHDefExtractIconA(
    path: *const u8,
    index: i32,
    flags: u32,
    large: *mut u64,
    small: *mut u64,
    sizes: u32,
) -> i32 {
    // SAFETY: igual.
    unsafe {
        let path = given(path);
        crate::explorer::SHDefExtractIconW(pointer(&path), index, flags, large, small, sizes)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetDiskFreeSpaceExA(
    path: *const u8,
    available: *mut u64,
    total: *mut u64,
    free: *mut u64,
) -> Bool {
    // SAFETY: igual.
    unsafe {
        let path = given(path);
        crate::places::SHGetDiskFreeSpaceExW(pointer(&path), available, total, free)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetFolderPathAndSubDirA(
    window: u64,
    which: i32,
    token: u64,
    how: u32,
    inside: *const u8,
    target: *mut u8,
) -> i32 {
    let mut path = [0u16; MAX_PATH];
    // SAFETY: igual.
    unsafe {
        let inside = given(inside);
        let (inside, place) = (pointer(&inside), path.as_mut_ptr());
        let status =
            crate::places::SHGetFolderPathAndSubDirW(window, which, token, how, inside, place);
        if status >= 0 && !write(target, MAX_PATH, units(path.as_ptr())) {
            return E_FAIL;
        }
        status
    }
}

/// `WIN32_FIND_DATAA` es la otra con los nombres en bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetDataFromIDListA(
    folder: u64,
    child: *const u8,
    format: i32,
    target: *mut u8,
    size: i32,
) -> i32 {
    /// Lo de delante de los nombres, y lo que mide toda.
    const NAMES: usize = 44;
    const SIZE: i32 = 320;
    if target.is_null() || size < SIZE {
        return E_INVALIDARG;
    }
    let mut found = crate::items::Found::new();
    // SAFETY: igual.
    unsafe {
        let place = (&raw mut found).cast();
        let room = size_of_val(&found) as i32;
        let status = crate::folder::SHGetDataFromIDListW(folder, child, format, place, room);
        if status < 0 {
            return status;
        }
        target.copy_from((&raw const found).cast(), NAMES);
        write(target.add(NAMES), MAX_PATH, found.name());
        write(
            target.add(NAMES + MAX_PATH),
            14,
            units(found.short_name.as_ptr()),
        );
        status
    }
}

// --- Asociaciones ---

macro_rules! narrow_queries {
    ($($name:ident = $own:path, $first:ident: $kind:ty $(=> $convert:ident)?;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            flags: u32,
            what: u32,
            $first: $kind,
            extra: *const u8,
            target: *mut u8,
            size: *mut u32,
        ) -> i32 {
            // SAFETY: lo garantiza quien llama.
            unsafe {
                let extra = given(extra);
                $(let $first = $convert($first);
                let $first = pointer(&$first);)?
                if target.is_null() && !size.is_null() {
                    // Solo se pregunta cuánto mide: puede sobrar algo.
                    let none = ptr::null_mut();
                    let status = $own(flags, what, $first, pointer(&extra), none, size);
                    *size *= 3;
                    return status;
                }
                sized(target, size, |target, size| {
                    $own(flags, what, $first, pointer(&extra), target, size)
                })
            }
        }
    )* };
}

narrow_queries! {
    AssocQueryStringA = crate::associations::AssocQueryStringW, name: *const u8 => given;
    AssocQueryStringByKeyA = crate::places::AssocQueryStringByKeyW, key: u64;
}

/// Abre la clave de una clase de archivos.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AssocQueryKeyW(
    _flags: u32,
    which: u32,
    name: *const u16,
    extra: *const u16,
    target: *mut u64,
) -> i32 {
    const COMMAND: u32 = 1;
    const CLASS: u32 = 3;
    const CLASSES: u64 = 0xFFFF_FFFF_8000_0000;
    const READ: u32 = 0x20019;
    if name.is_null() || target.is_null() || !matches!(which, COMMAND | CLASS) {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *target = 0;
        let class = crate::associations::class_of(units(name));
        let verb = units(extra);
        let inside = match verb.is_empty() {
            true => Vec::new(),
            false => [&wide(r"\shell\")[..], verb].concat(),
        };
        let path = terminated(&[class, inside].concat());
        let Ok(key) = crate::settings::open(CLASSES, path.as_ptr(), READ) else {
            return NO_ASSOCIATION;
        };
        *target = key.0;
        // La cierra quien la ha pedido.
        core::mem::forget(key);
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AssocQueryKeyA(
    flags: u32,
    which: u32,
    name: *const u8,
    extra: *const u8,
    target: *mut u64,
) -> i32 {
    // SAFETY: igual.
    unsafe {
        let (name, extra) = (given(name), given(extra));
        AssocQueryKeyW(flags, which, pointer(&name), pointer(&extra), target)
    }
}

/// Qué clase de cosa es un archivo para el usuario: un texto, una imagen, un vídeo…
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AssocGetPerceivedType(
    extension: *const u16,
    kind: *mut i32,
    flag: *mut u32,
    name: *mut *mut u16,
) -> i32 {
    const NAMES: [(&str, i32); 10] = [
        ("text", 1),
        ("image", 2),
        ("audio", 3),
        ("video", 4),
        ("compressed", 5),
        ("document", 6),
        ("system", 7),
        ("application", 8),
        ("gamemedia", 9),
        ("contacts", 10),
    ];
    const OTHERS: [(&str, i32); 13] = [
        (".zip", 5),
        (".7z", 5),
        (".rar", 5),
        (".gz", 5),
        (".tar", 5),
        (".docx", 6),
        (".doc", 6),
        (".pdf", 6),
        (".rtf", 6),
        (".sys", 7),
        (".dll", 7),
        (".exe", 8),
        (".msi", 8),
    ];
    const FROM_REGISTRY: u32 = 8;
    const BUILT_IN: u32 = 2;
    const CUSTOM: i32 = -3;
    if extension.is_null() || kind.is_null() || flag.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let extension = units(extension);
        (*kind, *flag) = (0, 0);
        if !name.is_null() {
            *name = ptr::null_mut();
        }
        let is_it = |text: &[u16]| {
            let known = NAMES.iter().find(|(own, _)| same(text, &wide(own)));
            known.map(|known| known.1)
        };
        let saved = crate::associations::class_value(extension, "PerceivedType");
        let (found, how, text) = if let Some(text) = saved {
            (is_it(&text).unwrap_or(CUSTOM), FROM_REGISTRY, text)
        } else {
            let known = OTHERS.iter().find(|(own, _)| same(extension, &wide(own)));
            let by_kind = || {
                let kind = crate::mime::of_extension(extension)?;
                let end = kind.iter().position(|&c| c == b'/' as u16)?;
                is_it(&kind[..end]).filter(|kind| (1..=4).contains(kind))
            };
            let Some(found) = known.map(|known| known.1).or_else(by_kind) else {
                return FILE_NOT_FOUND;
            };
            (found, BUILT_IN, wide(NAMES[found as usize - 1].0))
        };
        (*kind, *flag) = (found, how);
        match name.is_null() {
            true => S_OK,
            false => crate::SHStrDupW(terminated(&text).as_ptr(), name),
        }
    }
}

// --- Rutas, iconos y unidades ---

/// Una ruta entera, en el mismo sitio.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathQualify(path: *mut u16) {
    let mut whole = [0u16; MAX_PATH];
    // SAFETY: lo garantiza quien llama: caben los de una ruta.
    unsafe {
        let size = whole.len() as u32;
        if crate::routes::PathSearchAndQualifyW(path, whole.as_mut_ptr(), size) != 0 {
            put(path, units(whole.as_ptr()));
        }
    }
}

/// El número de un icono en las listas del sistema, que se añade si no está.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Shell_GetCachedImageIndex(
    path: *const u16,
    index: i32,
    _flags: u32,
) -> i32 {
    // Solo se guarda el primero de cada archivo.
    if path.is_null() || index != 0 {
        return -1;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let mut info = crate::info::FileInfo::new();
        let size = size_of::<crate::info::FileInfo>() as u32;
        const INDEX: u32 = 0x4000;
        match crate::info::SHGetFileInfoW(path, 0, &mut info, size, INDEX) {
            0 => -1,
            _ => info.index,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Shell_GetCachedImageIndexA(
    path: *const u8,
    index: i32,
    flags: u32,
) -> i32 {
    // SAFETY: igual.
    unsafe {
        let path = given(path);
        Shell_GetCachedImageIndex(pointer(&path), index, flags)
    }
}

/// Qué lleva el disco de una unidad: ninguna tiene discos que se cambien.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetDriveMedia(_drive: *const u16, content: *mut u32) -> i32 {
    if content.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { *content = 0 };
    E_FAIL
}

// --- La configuración de una carpeta ---

/// `SHFOLDERCUSTOMSETTINGS`.
#[repr(C)]
pub struct Custom {
    size: u32,
    mask: u32,
    view: *mut [u8; 16],
    template: *mut u16,
    template_size: u32,
    version: *mut u16,
    tip: *mut u16,
    tip_size: u32,
    class: *mut [u8; 16],
    flags: u32,
    icon: *mut u16,
    icon_size: u32,
    icon_index: i32,
    logo: *mut u16,
    logo_size: u32,
}
const _: () = assert!(size_of::<Custom>() == 104);

/// Lo que se ha dicho de una carpeta va en su `desktop.ini`, y la carpeta queda marcada para
/// que se mire.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetSetFolderCustomSettings(
    settings: *mut Custom,
    path: *const u16,
    how: u32,
) -> i32 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetPrivateProfileStringW(
            section: *const u16,
            key: *const u16,
            default: *const u16,
            target: *mut u16,
            size: u32,
            file: *const u16,
        ) -> u32;
        fn SetFileAttributesW(path: *const u16, attributes: u32) -> i32;
        fn WritePrivateProfileStringW(
            section: *const u16,
            key: *const u16,
            value: *const u16,
            file: *const u16,
        ) -> i32;
    }
    const READ: u32 = 1;
    const WRITE: u32 = 2;
    const TIP: u32 = 4;
    const CLASS: u32 = 8;
    const ICON: u32 = 0x10;
    const LOGO: u32 = 0x20;
    const HIDDEN_AND_SYSTEM: u32 = 6;
    const FOLDER_READ_ONLY: u32 = 0x11;
    if settings.is_null() || path.is_null() || !matches!(how & 3, READ | WRITE) {
        return E_INVALIDARG;
    }
    let ended = |text: &str| terminated(&wide(text));
    // SAFETY: lo garantiza quien llama. Los demás textos acaban en nulo.
    unsafe {
        let settings = &mut *settings;
        let folder = units(path);
        let file = terminated(&[folder, &wide(r"\desktop.ini")].concat());
        let section = ended(".ShellClassInfo");
        if how & 3 == READ {
            let found = core::cell::Cell::new(0);
            let asked = settings.mask;
            let read = |mask: u32, key: &str, target: *mut u16, size: u32| {
                if asked & mask != 0 && !target.is_null() && size > 0 {
                    let (key, none) = (ended(key), [0u16]);
                    let (section, file) = (section.as_ptr(), file.as_ptr());
                    let none = none.as_ptr();
                    if GetPrivateProfileStringW(section, key.as_ptr(), none, target, size, file) > 0
                    {
                        found.set(found.get() | mask);
                    }
                }
            };
            read(TIP, "InfoTip", settings.tip, settings.tip_size);
            read(LOGO, "Logo", settings.logo, settings.logo_size);
            read(ICON, "IconFile", settings.icon, settings.icon_size);
            read(ICON, "IconResource", settings.icon, settings.icon_size);
            if found.get() & ICON != 0 {
                // `archivo,número`; si van aparte, el número tiene su línea.
                let mut number = [0u16; 16];
                read(ICON, "IconIndex", number.as_mut_ptr(), 16);
                let own = crate::routes::PathParseIconLocationW(settings.icon);
                settings.icon_index = match number[0] {
                    0 => own,
                    _ => crate::words::number(units(number.as_ptr())),
                };
            }
            settings.mask = found.get();
            return if found.get() == 0 { E_FAIL } else { S_OK };
        }
        let mut is_done = true;
        let mut save = |key: &str, value: Vec<u16>| {
            let (key, value) = (ended(key), terminated(&value));
            // Vacío es quitarlo.
            let value = if value.len() > 1 {
                value.as_ptr()
            } else {
                ptr::null()
            };
            let (section, file) = (section.as_ptr(), file.as_ptr());
            is_done &= WritePrivateProfileStringW(section, key.as_ptr(), value, file) != 0;
        };
        if settings.mask & TIP != 0 {
            save("InfoTip", units(settings.tip).to_vec());
        }
        if settings.mask & LOGO != 0 {
            save("Logo", units(settings.logo).to_vec());
        }
        if settings.mask & ICON != 0 {
            let icon = units(settings.icon);
            let number = wide(&alloc::format!(",{}", settings.icon_index));
            let whole = if icon.is_empty() {
                Vec::new()
            } else {
                [icon, &number].concat()
            };
            save("IconResource", whole);
        }
        if settings.mask & CLASS != 0
            && let Some(class) = settings.class.as_ref()
        {
            save("CLSID2", wide(&guid_text(class)));
        }
        if !is_done {
            return E_FAIL;
        }
        SetFileAttributesW(file.as_ptr(), HIDDEN_AND_SYSTEM);
        SetFileAttributesW(path, FOLDER_READ_ONLY);
    }
    S_OK
}

fn guid_text(id: &[u8; 16]) -> String {
    // SAFETY: son sus dieciséis bytes.
    let number = unsafe { crate::object::guid(id.as_ptr()) };
    let part = |shift: u32, digits: u32| number >> shift & ((1 << (digits * 4)) - 1);
    alloc::format!(
        "{{{:08X}-{:04X}-{:04X}-{:04X}-{:012X}}}",
        part(96, 8),
        part(80, 4),
        part(64, 4),
        part(48, 4),
        part(0, 12)
    )
}

// --- Nombres sin coger ---

/// Un flujo o un almacén nuevo dentro de otro, con un número detrás si el nombre está cogido.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StgMakeUniqueName(
    parent: u64,
    name: *const u16,
    mode: u32,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    type Create = unsafe extern "system" fn(u64, *const u16, u32, u32, u32, *mut u64) -> i32;
    const STREAM: u128 = 0x0000000C_0000_0000_C000_000000000046;
    const STORAGE: u128 = 0x0000000B_0000_0000_C000_000000000046;
    const ALREADY_THERE: i32 = 0x8003_0050_u32 as i32;
    /// Dónde están `CreateStream` y `CreateStorage`.
    const CREATE_STREAM: usize = 3;
    const CREATE_STORAGE: usize = 5;
    if parent == 0 || name.is_null() || id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *target = 0;
        let which = match crate::object::guid(id) {
            STREAM => CREATE_STREAM,
            STORAGE => CREATE_STORAGE,
            _ => return 0x8000_4002_u32 as i32,
        };
        let whole = units(name);
        let end = crate::paths::extension_start(whole);
        for number in 1..10_000 {
            let new = match number {
                1 => whole.to_vec(),
                _ => {
                    let number = wide(&alloc::format!(" ({number})"));
                    [&whole[..end], &number, &whole[end..]].concat()
                }
            };
            let new = terminated(&new);
            match method::<Create>(parent, which)(parent, new.as_ptr(), mode, 0, 0, target) {
                ALREADY_THERE => {}
                status => return status,
            }
        }
    }
    S_FALSE
}
