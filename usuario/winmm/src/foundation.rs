//! Vídeo (`mfplat.dll`). Media Foundation no está: no hay con qué descodificar ni dónde
//! sonar. Contesta como las ediciones de Windows sin ella, donde `MFStartup` y lo demás dan
//! `E_NOTIMPL` y los programas usan lo suyo. Las cuentas sí se hacen.

use core::ptr;

const S_OK: i32 = 0;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn QueryPerformanceCounter(count: *mut i64) -> i32;
    fn QueryPerformanceFrequency(frequency: *mut i64) -> i32;
}

/// Lo que no da ningún objeto.
macro_rules! absent {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            E_NOTIMPL
        }
    )* };
}

absent! { MFStartup MFLockDXGIDeviceManager MFInitMediaTypeFromWaveFormatEx
MFInitMediaTypeFromAMMediaType MFSerializeAttributesToStream MFInvokeCallback MFPutWorkItem
MFPutWorkItem2 MFPutWaitingWorkItem MFCancelWorkItem MFLockSharedWorkQueue MFTRegisterLocal
MFTUnregisterLocal }

/// Soltar o cerrar lo que nunca se ha dado.
macro_rules! nothing_to_undo {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            S_OK
        }
    )* };
}

nothing_to_undo! { MFShutdown MFUnlockDXGIDeviceManager MFUnlockWorkQueue }

/// Lo que da un objeto: se deja un nulo donde iría, que en cada función está en un sitio.
macro_rules! no_objects {
    ($($name:ident($($argument:ident),*))*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($argument: u64,)* target: *mut u64) -> i32 {
            if !target.is_null() {
                // SAFETY: lo garantiza quien llama.
                unsafe { *target = 0 };
            }
            E_NOTIMPL
        }
    )* };
}

no_objects! {
    MFCreateMediaType()
    MFCreateSample()
    MFCreateEventQueue()
    MFCreateCollection()
    MFCreateSourceResolver()
    MFCreateSystemTimeSource()
    MFCreateMemoryBuffer(_size)
    MFCreateAlignedMemoryBuffer(_size, _alignment)
    MFCreateLegacyMediaBufferOnMFMediaBuffer(_sample, _buffer, _start)
    MFCreateMediaBufferWrapper(_buffer, _start, _size)
    MFCreateMediaBufferFromMediaType(_kind, _duration, _size, _alignment)
    MFCreateAsyncResult(_object, _callback, _state)
    MFCreateDXGISurfaceBuffer(_id, _surface, _index, _bottom_up)
    MFCreateMediaEvent(_kind, _extended, _status, _value)
    MFCreatePresentationDescriptor(_count, _streams)
    MFCreateStreamDescriptor(_id, _count, _kinds)
    MFCreateVideoSampleAllocatorEx(_id)
    MFCreateMFByteStreamOnStream(_stream)
    MFCreateMFByteStreamOnStreamEx(_stream)
    MFCreateFile(_access, _how, _flags, _name)
    MFCreateAMMediaTypeFromMFMediaType(_kind, _format)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateAttributes(target: *mut u64, _count: u32) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    E_NOTIMPL
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateDXGIDeviceManager(token: *mut u32, target: *mut u64) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { (*token, *target) = (0, 0) };
    E_NOTIMPL
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFAllocateWorkQueue(target: *mut u32) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    E_NOTIMPL
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateWaveFormatExFromMFMediaType(
    _kind: u64,
    target: *mut u64,
    size: *mut u32,
    _flags: u32,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *target = 0;
        if !size.is_null() {
            *size = 0;
        }
    }
    E_NOTIMPL
}

/// Qué descodificadores hay de una clase.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFTEnumEx(
    _category: u64,
    _flags: u32,
    _input: u64,
    _output: u64,
    target: *mut u64,
    count: *mut u32,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { (*target, *count) = (0, 0) };
    E_NOTIMPL
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFTEnum(
    _category: u64,
    _flags: u32,
    _input: u64,
    _output: u64,
    _attributes: u64,
    target: *mut u64,
    count: *mut u32,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { (*target, *count) = (0, 0) };
    E_NOTIMPL
}

// --- Cuentas ---

/// En cienmilésimas de milisegundo.
const SECOND: u64 = 10_000_000;

/// La hora del sistema, que solo sirve para medir.
#[unsafe(no_mangle)]
pub extern "system" fn MFGetSystemTime() -> i64 {
    let (mut count, mut frequency) = (0, 0);
    // SAFETY: escriben dos números.
    unsafe {
        QueryPerformanceCounter(&mut count);
        QueryPerformanceFrequency(&mut frequency);
    }
    (count as i128 * SECOND as i128 / (frequency as i128).max(1)) as i64
}

/// Lo que dura cada imagen, en unidades de 100 ns.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFFrameRateToAverageTimePerFrame(
    numerator: u32,
    denominator: u32,
    target: *mut u64,
) -> i32 {
    /// Las más corrientes van redondeadas a mano: imágenes por segundo, en milésimas.
    const COMMON: [(u64, u64); 8] = [
        (59_940, 166_833),
        (29_970, 333_667),
        (23_976, 417_188),
        (60_000, 166_667),
        (30_000, 333_333),
        (50_000, 200_000),
        (25_000, 400_000),
        (24_000, 416_667),
    ];
    if target.is_null() {
        return E_INVALIDARG;
    }
    let duration = match (numerator as u64, denominator as u64) {
        (0, _) | (_, 0) => 0,
        (numerator, denominator) => {
            // Las de televisión van partidas por 1001.
            let rate = numerator * 1000 / denominator;
            let known = COMMON.iter().find(|(known, _)| *known == rate);
            let rounded = (SECOND * denominator + numerator / 2) / numerator;
            known.map_or(rounded, |&(_, duration)| duration)
        }
    };
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = duration };
    S_OK
}

/// Los bits de cada punto de un formato de imagen, sin contar los que van en planos aparte.
fn bits(format: u32) -> Option<(u32, bool)> {
    const fn letters(name: &[u8; 4]) -> u32 {
        u32::from_le_bytes(*name)
    }
    const NV12: u32 = letters(b"NV12");
    const YV12: u32 = letters(b"YV12");
    const I420: u32 = letters(b"I420");
    const IYUV: u32 = letters(b"IYUV");
    const YUY2: u32 = letters(b"YUY2");
    const UYVY: u32 = letters(b"UYVY");
    const AYUV: u32 = letters(b"AYUV");
    const P010: u32 = letters(b"P010");
    const P016: u32 = letters(b"P016");
    // El segundo dice si lleva además el color, con la mitad de puntos.
    Some(match format {
        20 => (24, false),
        21 | 22 | 32 | 33 | 31 | 35 | AYUV => (32, false),
        23..=25 | YUY2 | UYVY => (16, false),
        41 | 50 => (8, false),
        113 => (64, false),
        NV12 | YV12 | I420 | IYUV => (8, true),
        P010 | P016 => (16, true),
        _ => return None,
    })
}

const BAD_FORMAT: i32 = 0xC00D_36B4_u32 as i32;

/// Los bytes de una línea. Las de Windows acaban en múltiplo de cuatro.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFGetStrideForBitmapInfoHeader(
    format: u32,
    width: u32,
    target: *mut i32,
) -> i32 {
    let Some((bits, has_color)) = bits(format) else {
        return BAD_FORMAT;
    };
    let line = width as u64 * bits as u64 / 8;
    let is_plain = format < 0x100;
    let line = if has_color {
        line
    } else {
        line.next_multiple_of(4)
    } as i32;
    // SAFETY: lo garantiza quien llama. Las de colores corrientes van de abajo arriba.
    unsafe { *target = if is_plain { -line } else { line } };
    S_OK
}

/// Lo que ocupa una imagen. El formato es un GUID que empieza por su número.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCalculateImageSize(
    format: *const u32,
    width: u32,
    height: u32,
    target: *mut u32,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let Some((bits, has_color)) = bits(*format) else {
            *target = 0;
            return E_INVALIDARG;
        };
        let line = width as u64 * bits as u64 / 8;
        let size = match has_color {
            true => line * height as u64 * 3 / 2,
            false => line.next_multiple_of(4) * height as u64,
        };
        match u32::try_from(size) {
            Ok(size) => *target = size,
            Err(_) => return E_INVALIDARG,
        }
    }
    S_OK
}

/// Copia una imagen línea a línea.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCopyImage(
    target: *mut u8,
    target_stride: i32,
    source: *const u8,
    source_stride: i32,
    width: u32,
    lines: u32,
) -> i32 {
    for line in 0..lines as isize {
        // SAFETY: lo garantiza quien llama.
        unsafe {
            ptr::copy_nonoverlapping(
                source.offset(source_stride as isize * line),
                target.offset(target_stride as isize * line),
                width as usize,
            );
        }
    }
    S_OK
}
