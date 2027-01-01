//! System information and error texts.

use crate::processes::{ask_process, ask_system};
use crate::text::{copy_text, wide};
use crate::thread::teb;
use crate::{Bool, TRUE, error, fail};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{
    CURRENT_PROCESS, ExtendedRegisters, Peb, SystemBasicInformation, SystemPerformanceInformation,
    VmCounters, WINDOWS_VERSION as VERSION, process, system,
};
use core::arch::asm;
use core::arch::x86_64::{__cpuid, __cpuid_count};

/// `SYSTEM_INFO`.
#[repr(C)]
pub struct SystemInfo {
    architecture: u32,
    page_size: u32,
    minimum_address: u64,
    maximum_address: u64,
    processor_mask: u64,
    processors: u32,
    processor_type: u32,
    granularity: u32,
    level: u16,
    revision: u16,
}

/// How many processors there are.
pub fn processors() -> u32 {
    // SAFETY: the process block is always valid.
    unsafe { *(((*teb()).peb + Peb::PROCESSORS) as *const u32) }
}

/// One bit for each one.
pub fn processor_mask() -> u64 {
    u64::MAX >> (64 - processors())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemInfo(target: *mut SystemInfo) {
    let info = SystemInfo {
        architecture: 9, // AMD64
        page_size: 4096,
        minimum_address: 0x1_0000,
        maximum_address: 0x7FFF_FFFE_FFFF,
        processor_mask: processor_mask(),
        processors: processors(),
        processor_type: 8664,
        granularity: 0x1_0000,
        level: 6,
        revision: 0,
    };
    unsafe { *target = info };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNativeSystemInfo(target: *mut SystemInfo) {
    unsafe { GetSystemInfo(target) }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetActiveProcessorCount(_group: u16) -> u32 {
    processors()
}

#[unsafe(no_mangle)]
pub extern "system" fn GetVersion() -> u32 {
    VERSION[0] | VERSION[1] << 8 | VERSION[2] << 16
}

/// `OSVERSIONINFO`; after the numeric fields comes a text, which is left empty.
unsafe fn version(target: *mut u32) -> Bool {
    unsafe {
        let size = *target as usize;
        target.cast::<u8>().add(4).write_bytes(0, size - 4);
        target.add(1).copy_from_nonoverlapping(VERSION.as_ptr(), 3);
        *target.add(4) = 2; // Windows NT
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVersionExW(target: *mut u32) -> Bool {
    unsafe { version(target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVersionExA(target: *mut u32) -> Bool {
    unsafe { version(target) }
}

#[unsafe(no_mangle)]
pub extern "system" fn IsProcessorFeaturePresent(feature: u32) -> Bool {
    let basic = __cpuid(1);
    let present = match feature {
        2 | 3 | 6 | 8 | 9 | 10 | 12 | 23 => true, // CX8, MMX, SSE, RDTSC, PAE, SSE2, NX, fastfail
        13 => basic.ecx & 1 != 0,                 // SSE3
        14 => basic.ecx & 1 << 13 != 0,           // CX16
        28 => basic.ecx & 1 << 30 != 0,           // RDRAND
        36 => basic.ecx & 1 << 9 != 0,            // SSSE3
        37 => basic.ecx & 1 << 19 != 0,           // SSE4.1
        38 => basic.ecx & 1 << 20 != 0,           // SSE4.2
        17 => basic.ecx & USED_XSAVE != 0,
        39 => has_avx(),
        40 => has_avx() && __cpuid(0).eax >= 7 && __cpuid_count(7, 0).ebx & 1 << 5 != 0, // AVX2
        // Nor AVX-512: the kernel does not save its registers.
        _ => false,
    };
    present as Bool
}

/// The bit of `cpuid` with which the kernel says that it saves the registers with `xsave`.
const USED_XSAVE: u32 = 1 << 27;

/// The registers that the kernel saves: x87, SSE and, if the processor has them, AVX.
#[unsafe(no_mangle)]
pub extern "system" fn GetEnabledXStateFeatures() -> u64 {
    if __cpuid(1).ecx & USED_XSAVE == 0 {
        return 3;
    }
    let (low, high): (u32, u32);
    // SAFETY: that bit says that the instruction exists.
    unsafe {
        asm!("xgetbv", in("ecx") 0, out("eax") low, out("edx") high, options(nomem, nostack));
    }
    (high as u64) << 32 | low as u64
}

pub fn has_avx() -> bool {
    GetEnabledXStateFeatures() & ExtendedRegisters::AVX != 0
}

/// Random bytes from the CPU or, if it cannot provide them, derived from the clock.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SystemFunction036(buffer: *mut u8, length: u32) -> u8 {
    unsafe { comun::random::fill(core::slice::from_raw_parts_mut(buffer, length as usize)) };
    1
}

/// Copies a fixed text in both variants of a function.
macro_rules! fixed_paths {
    ($($wide:ident $ansi:ident = $text:literal;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $wide(buffer: *mut u16, size: u32) -> u32 {
            let text: Vec<u16> = $text.encode_utf16().collect();
            unsafe { copy_text(&text, buffer, size) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $ansi(buffer: *mut u8, size: u32) -> u32 {
            unsafe { copy_text($text.as_bytes(), buffer, size) }
        }
    )* };
}

fixed_paths! {
    GetSystemDirectoryW GetSystemDirectoryA = "C:\\Windows\\System32";
    GetWindowsDirectoryW GetWindowsDirectoryA = "C:\\Windows";
    GetSystemWindowsDirectoryW GetSystemWindowsDirectoryA = "C:\\Windows";
}

pub use comun::COMPUTER;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetComputerNameW(buffer: *mut u16, size: *mut u32) -> Bool {
    let text: Vec<u16> = COMPUTER.encode_utf16().collect();
    unsafe {
        let length = copy_text(&text, buffer, *size);
        let fits = length < *size;
        *size = length;
        if fits {
            TRUE
        } else {
            fail(error::BUFFER_OVERFLOW)
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetComputerNameA(buffer: *mut u8, size: *mut u32) -> Bool {
    unsafe {
        let length = copy_text(COMPUTER.as_bytes(), buffer, *size);
        let fits = length < *size;
        *size = length;
        if fits {
            TRUE
        } else {
            fail(error::BUFFER_OVERFLOW)
        }
    }
}

/// `kind` chooses between the name, the domain and the full name. There is no domain.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetComputerNameExW(
    kind: u32,
    buffer: *mut u16,
    size: *mut u32,
) -> Bool {
    const DNS_DOMAIN: u32 = 2;
    const PHYSICAL_DNS_DOMAIN: u32 = 6;
    const COUNT: u32 = 8;
    if kind >= COUNT || size.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let name = match kind {
        DNS_DOMAIN | PHYSICAL_DNS_DOMAIN => "",
        _ => COMPUTER,
    };
    let text: Vec<u16> = name.encode_utf16().collect();
    // SAFETY: the caller guarantees it.
    unsafe {
        let length = copy_text(&text, buffer, *size);
        let fits = length < *size;
        *size = length;
        if fits { TRUE } else { fail(error::MORE_DATA) }
    }
}

/// The version of windrost, for whoever wants to say it. Windows does not have this function.
#[unsafe(no_mangle)]
pub extern "system" fn MiosVersion() -> *const u8 {
    concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr()
}

/// Spanish from Spain.
#[unsafe(no_mangle)]
pub extern "system" fn GetUserDefaultLangID() -> u16 {
    0x0C0A
}

#[unsafe(no_mangle)]
pub extern "system" fn GetUserDefaultLCID() -> u32 {
    crate::locale::user_language().number()
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSystemDefaultLangID() -> u16 {
    crate::locale_numbers::system_language().number() as u16
}

/// `MEMORYSTATUSEX`. There is no page file: where Windows counts it goes what can be requested,
/// which is more than the memory.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GlobalMemoryStatusEx(status: *mut u64) -> Bool {
    const SPACE: u64 = 0x7FFF_FFFE_0000;
    let answers = ask_system::<SystemPerformanceInformation>(system::PERFORMANCE)
        .and_then(|memory| Ok((memory, ask_system::<SystemBasicInformation>(system::BASIC)?)));
    let (memory, basic) = match answers {
        Ok(answers) => answers,
        Err(error) => return crate::finish(Err(error)),
    };
    let own = ask_process::<VmCounters>(CURRENT_PROCESS, process::MEMORY).unwrap_or_default();
    let [total, free, limit, committed] = [
        basic.physical_pages,
        memory.available_pages,
        memory.commit_limit,
        memory.committed_pages,
    ]
    .map(|pages| pages as u64 * 4096);
    let left = limit.saturating_sub(committed);
    let used = (total - free) * 100 / total.max(1);
    unsafe {
        // After the size and the usage percentage come seven amounts.
        *status = *status & 0xFFFF_FFFF | used << 32;
        let amounts = [total, free, limit, left, SPACE, SPACE - own.virtual_size, 0];
        status.add(1).copy_from_nonoverlapping(amounts.as_ptr(), 7);
    }
    TRUE
}

fn message(code: u32) -> Option<&'static str> {
    /// The COM errors that are one of these.
    const FROM_WINDOWS: u32 = 0x8007_0000;
    let code = match code & 0xFFFF_0000 {
        FROM_WINDOWS => code & 0xFFFF,
        _ => code,
    };
    Some(match code {
        0 => "La operación se completó correctamente.",
        1 => "Función incorrecta.",
        2 => "El sistema no puede encontrar el archivo especificado.",
        3 => "El sistema no puede encontrar la ruta especificada.",
        5 => "Acceso denegado.",
        6 => "Controlador no válido.",
        8 => "No hay suficiente memoria para completar la operación.",
        18 => "No hay más archivos.",
        32 => "Otro proceso está usando el archivo.",
        38 => "Se ha llegado al final del archivo.",
        50 => "Solicitud no compatible.",
        80 => "El archivo ya existe.",
        87 => "El parámetro no es correcto.",
        109 => "La canalización ha terminado.",
        112 => "No hay espacio suficiente en el disco.",
        120 => "Esta función no está disponible en windrost.",
        122 => "La zona de datos es demasiado pequeña.",
        123 => "El nombre de archivo, carpeta o volumen no es correcto.",
        126 => "No se encuentra el módulo especificado.",
        127 => "No se encuentra la función especificada.",
        145 => "La carpeta no está vacía.",
        183 => "No se puede crear un archivo que ya existe.",
        193 => "No es una aplicación Win32 válida.",
        203 => "No se encuentra la variable de entorno.",
        230 => "El estado de la canalización no es válido.",
        231 => "Todas las instancias de la canalización están en uso.",
        232 => "Se está cerrando la canalización.",
        233 => "No hay ningún proceso en el otro lado de la canalización.",
        234 => "Hay más datos disponibles.",
        267 => "El nombre de la carpeta no es válido.",
        487 => "Intento de acceso a una dirección no válida.",
        998 => "Acceso no válido a una posición de memoria.",
        1155 => "Ninguna aplicación está asociada a este tipo de archivo.",
        1223 => "El usuario ha cancelado la operación.",
        1300 => "El programa no tiene todos los privilegios pedidos.",
        1314 => "El programa no tiene un privilegio necesario.",
        1460 => "Se agotó el tiempo de espera de la operación.",
        // The socket ones.
        10014 => "La dirección de los datos no es válida.",
        10022 => "Se ha dado un argumento que no es válido.",
        10035 => "La operación del socket no puede acabar en este momento.",
        10038 => "Se ha intentado usar como socket algo que no lo es.",
        10040 => "El mensaje no cabe en la zona de datos.",
        10042 => "El socket no tiene esa opción.",
        10043 => "No está disponible el protocolo pedido.",
        10045 => "El socket no admite esa operación.",
        10047 => "El protocolo no admite esa clase de direcciones.",
        10048 => "La dirección o el puerto ya están en uso.",
        10051 => "No hay forma de llegar a esa red.",
        10053 => "Este equipo ha cortado la conexión.",
        10054 => "El otro equipo ha cortado la conexión.",
        10055 => "No hay sitio para los datos del socket.",
        10056 => "El socket ya está conectado.",
        10057 => "El socket no está conectado.",
        10058 => "El socket ya está cerrado en ese sentido.",
        10060 => "El otro equipo no ha contestado a tiempo.",
        10061 => "El otro equipo ha rechazado la conexión.",
        10109 => "No se encuentra esa clase de servicio.",
        11001 => "No se conoce ningún equipo con ese nombre.",
        11002 => "El servidor de nombres no ha contestado.",
        11003 => "La consulta del nombre ha fallado sin remedio.",
        11004 => "El nombre existe, pero no tiene ninguna dirección.",
        _ => return None,
    })
}

const FROM_STRING: u32 = 0x400;
const ALLOCATE_BUFFER: u32 = 0x100;
const IGNORE_INSERTS: u32 = 0x200;
const ARGUMENT_ARRAY: u32 = 0x2000;

/// One argument, with the format that goes between the exclamation marks: a few of those of
/// `printf`, without decimals. Without a format it is a text.
unsafe fn argument(value: u64, format: &str, narrow: bool) -> Vec<u16> {
    let kind = format.chars().last().unwrap_or('s');
    let rest = format.strip_suffix(kind).unwrap_or(format);
    let digits = rest.trim_start_matches(['-', '0', '#', '+', ' ']);
    let marks = &rest[..rest.len() - digits.len()];
    let size = digits.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    let (width, precision) = match digits[..digits.len() - size.len()].split_once('.') {
        Some((width, precision)) => (width, Some(precision.parse().unwrap_or(0))),
        None => (&digits[..digits.len() - size.len()], None),
    };
    let width: usize = width.parse().unwrap_or(0);
    let is_long = matches!(size, "I64" | "ll" | "I");
    let mut sign = "";
    let mut text: Vec<u16> = match kind {
        's' | 'S' | 'c' | 'C' => {
            let narrow = match size {
                "h" => true,
                "l" | "w" => false,
                _ => narrow != kind.is_ascii_uppercase(),
            };
            let text = match (kind.to_ascii_lowercase(), narrow) {
                ('c', _) => alloc::vec![value as u16],
                _ if value == 0 => "(null)".encode_utf16().collect(),
                (_, true) => {
                    let text = unsafe { crate::text::to_wide(value as *const u8) };
                    text.strip_suffix(&[0]).unwrap_or(&text).to_vec()
                }
                (_, false) => unsafe { wide(value as *const u16) }.to_vec(),
            };
            text[..text.len().min(precision.unwrap_or(usize::MAX))].to_vec()
        }
        _ => {
            let value = match (size, kind) {
                ("h", 'd' | 'i') => value as i16 as u64,
                ("h", _) => value as u16 as u64,
                (_, 'p') => value,
                (_, 'd' | 'i') if !is_long => value as i32 as u64,
                _ if !is_long => value as u32 as u64,
                _ => value,
            };
            let has_mark = marks.contains('#') && value != 0;
            let digits = match kind {
                'd' | 'i' => {
                    let value = value as i64;
                    if value < 0 {
                        sign = "-";
                    } else if marks.contains('+') {
                        sign = "+";
                    } else if marks.contains(' ') {
                        sign = " ";
                    }
                    alloc::format!("{}", value.unsigned_abs())
                }
                'x' => alloc::format!("{value:x}"),
                'X' => alloc::format!("{value:X}"),
                'p' => alloc::format!("{value:016X}"),
                'o' => alloc::format!("{value:o}"),
                _ => alloc::format!("{value}"),
            };
            match kind {
                'x' if has_mark => sign = "0x",
                'X' if has_mark => sign = "0X",
                'o' if has_mark => sign = "0",
                _ => {}
            }
            let least = match precision {
                Some(least) => least,
                None if marks.contains('0') && !marks.contains('-') => {
                    width.saturating_sub(sign.len())
                }
                None => 0,
            };
            alloc::format!("{sign}{digits:0>least$}")
                .encode_utf16()
                .collect()
        }
    };
    let blanks = core::iter::repeat_n(b' ' as u16, width.saturating_sub(text.len()));
    match marks.contains('-') {
        true => text.extend(blanks),
        false => text = blanks.chain(text.iter().copied()).collect(),
    }
    text
}

/// Replaces `%1`…`%99` with what is in `arguments`, whose texts can be single-byte.
unsafe fn expand(text: &[u16], arguments: *const u64, inserts: bool, narrow: bool) -> Vec<u16> {
    let mut result = Vec::new();
    let mut rest = text.iter().copied().peekable();
    while let Some(unit) = rest.next() {
        if unit != b'%' as u16 || !inserts {
            result.push(unit);
            continue;
        }
        match rest.next().and_then(|c| char::from_u32(c as u32)) {
            Some('n') => result.extend("\r\n".encode_utf16()),
            Some('0') => break,
            Some(digit @ '1'..='9') if !arguments.is_null() => {
                let mut number = digit as usize - 48;
                if let Some(&next @ 0x30..=0x39) = rest.peek() {
                    number = number * 10 + next as usize - 48;
                    rest.next();
                }
                // It may be followed by the format, as in "%1!s!".
                let mut format = String::new();
                if rest.peek() == Some(&(b'!' as u16)) {
                    rest.next();
                    let units = rest.by_ref().take_while(|&c| c != b'!' as u16);
                    format.extend(units.map(|c| u8::try_from(c).map_or('?', char::from)));
                }
                // SAFETY: the caller guarantees that there are as many as the text asks for.
                unsafe {
                    let value = *arguments.add(number - 1);
                    result.extend(argument(value, &format, narrow));
                }
            }
            Some(other) => result.push(other as u16),
            None => {}
        }
    }
    result
}

/// `FORMAT_MESSAGE_MAX_WIDTH_MASK`: how much fits in a line, if the ones of the text do not count.
fn width_of(flags: u32) -> Option<usize> {
    const MASK: u32 = 0xFF;
    match flags & MASK {
        0 => None,
        MASK => Some(usize::MAX),
        width => Some(width as usize),
    }
}

/// The text in a single line. The breaks that are asked for with `%n` are not there yet.
fn without_breaks(text: &[u16]) -> Vec<u16> {
    let mut result = Vec::with_capacity(text.len());
    let mut rest = text.iter().copied().peekable();
    while let Some(unit) = rest.next() {
        match unit {
            13 | 10 => {
                if unit == 13 {
                    rest.next_if_eq(&10);
                }
                if rest.peek().is_some() {
                    result.push(b' ' as u16);
                }
            }
            unit => result.push(unit),
        }
    }
    result
}

/// Breaks the lines that are longer, at the last space that fits or, if there is none, anywhere.
fn in_lines(text: &[u16], width: usize) -> Vec<u16> {
    const SPACE: u16 = b' ' as u16;
    const BREAK: [u16; 2] = [13, 10];
    let mut result = Vec::with_capacity(text.len());
    for (index, line) in text.split(|&unit| unit == 10).enumerate() {
        if index > 0 {
            result.extend(BREAK);
        }
        let mut line = line.strip_suffix(&[13]).unwrap_or(line);
        while line.len() > width {
            let space = line[..=width].iter().rposition(|&unit| unit == SPACE);
            let (end, next) = match space {
                None | Some(0) => (width, width),
                Some(at) => (at, at + 1),
            };
            result.extend_from_slice(&line[..end]);
            result.extend(BREAK);
            line = &line[next..];
        }
        result.extend_from_slice(line);
    }
    result
}

/// For `RtlFormatMessage`, whose width takes more and which can have letters of one byte in what is
/// inserted. Windows does not have it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosFormatText(
    flags: u32,
    source: *const u16,
    width: u32,
    is_narrow: u32,
    buffer: *mut u16,
    size: u32,
    arguments: *const u64,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let inserts = flags & IGNORE_INSERTS == 0;
        let arguments = argument_table(flags, arguments);
        let source = match width {
            0 => wide(source).to_vec(),
            _ => without_breaks(wide(source)),
        };
        let mut text = expand(&source, arguments, inserts, is_narrow != 0);
        if !matches!(width, 0 | u32::MAX) {
            text = in_lines(&text, width as usize);
        }
        give(&text, 0, buffer, size)
    }
}

unsafe fn format(
    flags: u32,
    source: Option<&[u16]>,
    code: u32,
    arguments: *const u64,
    narrow: bool,
) -> Option<Vec<u16>> {
    let inserts = flags & IGNORE_INSERTS == 0;
    if let Some(source) = source {
        let width = width_of(flags);
        let source = match width {
            None => source.to_vec(),
            Some(_) => without_breaks(source),
        };
        let text = unsafe { expand(&source, arguments, inserts, narrow) };
        return Some(match width {
            Some(width) if width != usize::MAX => in_lines(&text, width),
            _ => text,
        });
    }
    let Some(text) = message(code) else {
        fail(error::MESSAGE_NOT_FOUND);
        return None;
    };
    Some(text.encode_utf16().chain([13, 10]).collect())
}

/// Delivers the text in the given memory or in a new block, depending on `flags`.
unsafe fn give<T: Copy + Default>(text: &[T], flags: u32, buffer: *mut T, size: u32) -> u32 {
    unsafe {
        if flags & ALLOCATE_BUFFER != 0 {
            let bytes = (text.len() + 1).max(size as usize) * size_of::<T>();
            let block = crate::memory::LocalAlloc(0, bytes).cast::<T>();
            *buffer.cast::<*mut T>() = block;
            return copy_text(text, block, text.len() as u32 + 1);
        }
        if text.len() >= size as usize {
            return fail(error::INSUFFICIENT_BUFFER) as u32;
        }
        copy_text(text, buffer, size)
    }
}

/// Address of the arguments: a table or, otherwise, a `va_list` list, which on x64 points to
/// another table just like it.
unsafe fn argument_table(flags: u32, arguments: *const u64) -> *const u64 {
    if arguments.is_null() || flags & ARGUMENT_ARRAY != 0 {
        arguments
    } else {
        unsafe { *arguments as *const u64 }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FormatMessageW(
    flags: u32,
    source: *const u16,
    code: u32,
    _language: u32,
    buffer: *mut u16,
    size: u32,
    arguments: *const u64,
) -> u32 {
    unsafe {
        let source = (flags & FROM_STRING != 0).then(|| wide(source));
        let arguments = argument_table(flags, arguments);
        format(flags, source, code, arguments, false)
            .map_or(0, |text| give(&text, flags, buffer, size))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FormatMessageA(
    flags: u32,
    source: *const u8,
    code: u32,
    _language: u32,
    buffer: *mut u8,
    size: u32,
    arguments: *const u64,
) -> u32 {
    unsafe {
        let source = (flags & FROM_STRING != 0).then(|| crate::text::to_wide(source));
        let source = source
            .as_deref()
            .map(|text| text.strip_suffix(&[0]).unwrap_or(text));
        let arguments = argument_table(flags, arguments);
        format(flags, source, code, arguments, true).map_or(0, |text| {
            let text = String::from_utf16_lossy(&text);
            give(text.as_bytes(), flags, buffer, size)
        })
    }
}

/// Records in `mask` which operator each part of the version is to be compared with: three bits per
/// part.
#[unsafe(no_mangle)]
pub extern "system" fn VerSetConditionMask(mask: u64, parts: u32, condition: u8) -> u64 {
    let first = parts.isolate_lowest_one();
    if first == 0 || first > 0x80 {
        return mask;
    }
    mask | (condition as u64 & 7) << (first.trailing_zeros() * 3)
}

/// Compares the version with the one given by the program. `service_pack` is where its numbers go,
/// which come earlier in the narrow text version.
unsafe fn verify(wanted: *const u32, service_pack: usize, parts: u32, mask: u64) -> Bool {
    const EQUAL: u64 = 1;
    const GREATER: u64 = 2;
    const GREATER_OR_EQUAL: u64 = 3;
    const LESS: u64 = 4;
    const LESS_OR_EQUAL: u64 = 5;
    const OLD_VERSION: u32 = 1150;
    let field = |index| unsafe { *wanted.add(index) };
    let half = |index| unsafe {
        *wanted
            .cast::<u8>()
            .add(service_pack)
            .cast::<u16>()
            .add(index)
    };
    // Bit of the part, what there is and what is requested.
    let numbers = [
        (1, VERSION[0], field(1)),
        (0, VERSION[1], field(2)),
        (2, VERSION[2], field(3)),
        (5, 0, half(0) as u32),
        (4, 0, half(1) as u32),
    ];
    let condition = |bit: u32| mask >> (bit * 3) & 7;
    // The numbers are compared as a single one, from most to least significant. The first one that
    // is not equal decides.
    let mut answer = true;
    for (bit, have, want) in numbers {
        if parts & 1 << bit == 0 {
            continue;
        }
        let condition = condition(bit);
        answer = match condition {
            EQUAL => have == want,
            GREATER => have > want,
            GREATER_OR_EQUAL => have >= want,
            LESS => have < want,
            LESS_OR_EQUAL => have <= want,
            _ => return fail(error::INVALID_PARAMETER),
        };
        if have != want {
            break;
        }
    }
    const PLATFORM: u32 = 3;
    const PRODUCT: u32 = 7;
    if parts & 1 << PLATFORM != 0 {
        answer &= field(4) == 2;
    }
    if parts & 1 << PRODUCT != 0 {
        const WORKSTATION: u8 = 1;
        let product = unsafe { *wanted.cast::<u8>().add(service_pack + 6) };
        answer &= (product == WORKSTATION) == (condition(PRODUCT) == EQUAL);
    }
    if answer { TRUE } else { fail(OLD_VERSION) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VerifyVersionInfoW(
    wanted: *const u32,
    parts: u32,
    mask: u64,
) -> Bool {
    unsafe { verify(wanted, 20 + 256, parts, mask) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VerifyVersionInfoA(
    wanted: *const u32,
    parts: u32,
    mask: u64,
) -> Bool {
    unsafe { verify(wanted, 20 + 128, parts, mask) }
}

/// One `SYSTEM_LOGICAL_PROCESSOR_INFORMATION` per processor. Whether some belong to the same core
/// is not checked.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLogicalProcessorInformation(
    target: *mut [u64; 4],
    size: *mut u32,
) -> Bool {
    const ENTRY: u32 = 32;
    unsafe {
        let needed = processors() * ENTRY;
        let room = size.replace(needed);
        if target.is_null() || room < needed {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        for index in 0..processors() as usize {
            *target.add(index) = [1 << index, 0, 0, 0]; // which CPU they are, and that it is a core
        }
    }
    TRUE
}

/// A cache, as the processor describes it.
struct Cache {
    /// 0, for everything; 1, instructions; 2, data.
    kind: u32,
    level: u8,
    ways: u8,
    line: u16,
    size: u32,
}

/// Those of the processor, if it is one that lists them one by one.
fn caches() -> Vec<Cache> {
    const INTEL_LEAF: u32 = 4;
    const AMD_LEAF: u32 = 0x8000_001D;
    const MOST: u32 = 8;
    let basic = __cpuid(0);
    let is_amd = basic.ebx.to_le_bytes() == *b"Auth";
    let leaf = match is_amd {
        true if __cpuid(0x8000_0000).eax >= AMD_LEAF => AMD_LEAF,
        false if basic.eax >= INTEL_LEAF => INTEL_LEAF,
        _ => return Vec::new(),
    };
    let known = (0..MOST).map(|at| __cpuid_count(leaf, at));
    let known = known.take_while(|cache| cache.eax & 0x1F != 0);
    known
        .map(|cache| {
            let ways = (cache.ebx >> 22) + 1;
            let parts = (cache.ebx >> 12 & 0x3FF) + 1;
            let line = (cache.ebx & 0xFFF) + 1;
            Cache {
                kind: match cache.eax & 0x1F {
                    1 => 2,
                    2 => 1,
                    _ => 0,
                },
                level: (cache.eax >> 5 & 7) as u8,
                ways: u8::try_from(ways).unwrap_or(u8::MAX),
                line: line as u16,
                size: ways * parts * line * (cache.ecx + 1),
            }
        })
        .collect()
}

/// The same in more detail: the cores, the memory node, the caches, the whole processor and the
/// group. Of the caches, the last one is shared by all.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLogicalProcessorInformationEx(
    wanted: u32,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    const CORE: u32 = 0;
    const NODE: u32 = 1;
    const CACHE: u32 = 2;
    const PACKAGE: u32 = 3;
    const GROUP: u32 = 4;
    const ALL: u32 = 0xFFFF;
    if size.is_null() || wanted > GROUP && wanted != ALL {
        return fail(error::INVALID_PARAMETER);
    }
    let count = processors();
    let everyone = u64::MAX >> (64 - count.clamp(1, 64));
    let mut data = Vec::<u8>::new();
    // Each entry: what it is, how big it is, its own data and which processors it affects.
    let mut add = |kind: u32, own: &[u8], mask: u64| {
        if wanted != ALL && wanted != kind {
            return;
        }
        data.extend(kind.to_le_bytes());
        data.extend((8 + own.len() as u32 + 16).to_le_bytes());
        data.extend(own);
        data.extend(mask.to_le_bytes());
        data.extend([0; 8]); // group 0
    };
    // At the end of its own data goes how many groups there are.
    let mut plain = [0; 24];
    plain[22] = 1;
    for at in 0..count {
        add(CORE, &plain, 1 << at);
    }
    add(NODE, &plain, everyone);
    let caches = caches();
    let last = caches.iter().map(|cache| cache.level).max();
    for cache in caches {
        let mut own = [0; 32];
        own[0] = cache.level;
        own[1] = cache.ways;
        own[2..4].copy_from_slice(&cache.line.to_le_bytes());
        own[4..8].copy_from_slice(&cache.size.to_le_bytes());
        own[8..12].copy_from_slice(&cache.kind.to_le_bytes());
        own[30] = 1;
        match cache.level > 2 && Some(cache.level) == last {
            true => add(CACHE, &own, everyone),
            false => (0..count).for_each(|at| add(CACHE, &own, 1 << at)),
        }
    }
    add(PACKAGE, &plain, everyone);
    if wanted == GROUP || wanted == ALL {
        data.extend(GROUP.to_le_bytes());
        data.extend(80u32.to_le_bytes());
        // How many there can be and how many there are; for the only one, how many processors fit
        // and how many it has.
        data.extend([1, 0, 1, 0]);
        data.extend([0; 20]);
        data.extend([count as u8; 2]);
        data.extend([0; 38]);
        data.extend(everyone.to_le_bytes());
    }
    // SAFETY: the caller guarantees it, and it is checked that it fits.
    unsafe {
        let room = size.replace(data.len() as u32);
        if target.is_null() || (room as usize) < data.len() {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
    }
    TRUE
}
