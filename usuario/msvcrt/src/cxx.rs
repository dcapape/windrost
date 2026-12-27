//! Excepciones de C++, que son también los pánicos de los programas de Rust hechos
//! con el compilador de Microsoft.
//!
//! El compilador deja una tabla por función: divide su código en estados, dice qué
//! hay que destruir al salir de cada uno y qué estados cubre cada `try`. El cuerpo de
//! cada `catch` y cada destrucción es una función aparte, que recibe el marco de la
//! suya.

use crate::errno::thread_data;
use crate::memory::{free, malloc};
use crate::sys::RtlUnwindEx;
use comun::nt::{Context, Dispatcher, ExceptionRecord};
use core::ffi::CStr;
use core::mem::{MaybeUninit, transmute};
use core::sync::atomic::{AtomicU64, Ordering};
use core::{ptr, slice};

/// Código de las excepciones de C++: «msc» con un bit de error.
const CXX: u32 = 0xE06D_7363;
const VERSION: u64 = 0x1993_0520;
const LAST_VERSION: u64 = 0x1993_0522;
/// Ejecutar algo una vez desmontada la pila, y continuar donde eso diga.
const CONSOLIDATE: u32 = 0x8000_0029;
const CONTINUE_SEARCH: i32 = 1;
/// Fuera de cualquier `try` y sin nada que destruir.
const NO_STATE: i32 = -1;

// --- Tablas del compilador. Las direcciones son relativas a la imagen ---

/// Tabla principal de una función.
#[repr(C)]
struct FunctionInfo {
    version: u32,
    states: u32,
    unwind: u32,
    try_count: u32,
    tries: u32,
    range_count: u32,
    ranges: u32,
    help: i32,
    declared: u32,
    flags: u32,
}

/// Sus excepciones solo salen de `throw`: no atiende las de la CPU.
const ONLY_CXX: u32 = 1;
const NOEXCEPT: u32 = 4;

/// Al salir de un estado: qué ejecutar y a cuál se pasa.
#[repr(C)]
struct Unwind {
    to: i32,
    action: u32,
}

#[repr(C)]
struct Try {
    low: i32,
    high: i32,
    /// Los `catch` ocupan los estados desde `high` hasta este.
    catch_high: i32,
    catch_count: u32,
    catches: u32,
}

#[repr(C)]
struct Catch {
    flags: u32,
    /// Cero en `catch (...)`.
    kind: u32,
    /// Dónde va el objeto en el marco de la función, o cero.
    object: i32,
    code: u32,
    /// Dónde guarda su propio marco el de la función.
    parent: i32,
}

const BY_REFERENCE: u32 = 8;
/// En un `catch (...)`: solo para excepciones de C++.
const STANDARD: u32 = 0x40;

/// Estado desde una dirección hasta la de la entrada siguiente.
#[repr(C)]
struct Range {
    start: u32,
    state: i32,
}

/// Lo que se sabe de lo lanzado.
#[repr(C)]
pub struct ThrowInfo {
    flags: u32,
    destructor: u32,
    compatible: u32,
    kinds: u32,
}

/// Uno de los tipos con los que se puede capturar.
#[repr(C)]
struct Kind {
    flags: u32,
    kind: u32,
    /// Dónde está la parte de ese tipo dentro del objeto.
    base: Base,
    size: u32,
    copy: u32,
}

const SIMPLE: u32 = 1;
const ONLY_BY_REFERENCE: u32 = 2;
const VIRTUAL_BASE: u32 = 4;

#[repr(C)]
struct Base {
    offset: i32,
    table: i32,
    entry: i32,
}

impl Base {
    unsafe fn of(&self, object: u64) -> u64 {
        let mut address = object.wrapping_add_signed(self.offset as i64);
        if self.table >= 0 {
            unsafe {
                let table = *((object + self.table as u64) as *const u64);
                let entry = *(table.wrapping_add_signed(self.entry as i64) as *const i32);
                address = address.wrapping_add_signed(self.table as i64 + entry as i64);
            }
        }
        address
    }
}

/// Tabla de una imagen. Vive tanto como ella.
unsafe fn table<T>(image: u64, offset: u32, count: u32) -> &'static [T] {
    if count == 0 || offset == 0 {
        return &[];
    }
    unsafe { slice::from_raw_parts((image + offset as u64) as *const T, count as usize) }
}

/// Nombre de un tipo, que va detrás de dos punteros.
unsafe fn type_name(image: u64, kind: u32) -> &'static CStr {
    unsafe { CStr::from_ptr((image + kind as u64 + 16) as *const _) }
}

// --- Lo lanzado ---

/// Un objeto lanzado, tal como viaja en la excepción.
#[derive(Clone, Copy, PartialEq)]
pub struct Thrown {
    object: u64,
    info: u64,
    image: u64,
}

impl Thrown {
    fn of(record: &ExceptionRecord) -> Option<Self> {
        let [version, object, info, image, ..] = record.parameters;
        let known = record.code == CXX
            && record.parameter_count >= 4
            && (VERSION..=LAST_VERSION).contains(&version)
            && info != 0;
        known.then_some(Self {
            object,
            info,
            image,
        })
    }

    unsafe fn info(&self) -> &ThrowInfo {
        unsafe { &*(self.info as *const ThrowInfo) }
    }

    /// Cómo captura lo lanzado un `catch` con tipo, si puede.
    unsafe fn kind_for(&self, catch: &Catch, image: u64) -> Option<&'static Kind> {
        unsafe {
            let info = self.info();
            // Lo constante o volátil solo lo captura quien también lo sea.
            if info.flags & 7 & !catch.flags != 0 {
                return None;
            }
            let count = *((self.image + info.kinds as u64) as *const u32);
            let name = type_name(image, catch.kind);
            table::<u32>(self.image, info.kinds + 4, count)
                .iter()
                .map(|&offset| &*((self.image + offset as u64) as *const Kind))
                .find(|kind| {
                    type_name(self.image, kind.kind) == name
                        && (kind.flags & ONLY_BY_REFERENCE == 0 || catch.flags & BY_REFERENCE != 0)
                })
        }
    }

    /// Deja en `target` el objeto que verá el `catch`.
    unsafe fn give(&self, catch: &Catch, kind: &Kind, target: u64) {
        unsafe {
            let part = kind.base.of(self.object);
            if catch.flags & BY_REFERENCE != 0 {
                *(target as *mut u64) = part;
            } else if kind.flags & SIMPLE != 0 || kind.copy == 0 {
                let from = if kind.flags & SIMPLE != 0 {
                    self.object
                } else {
                    part
                };
                ptr::copy_nonoverlapping(from as *const u8, target as *mut u8, kind.size as usize);
                // Lo lanzado puede ser un puntero a un objeto.
                let pointer = target as *mut u64;
                if kind.flags & SIMPLE != 0 && kind.size == 8 && *pointer != 0 {
                    *pointer = kind.base.of(*pointer);
                }
            } else {
                let copy = self.image + kind.copy as u64;
                if kind.flags & VIRTUAL_BASE != 0 {
                    let copy: extern "system" fn(u64, u64, u32) = transmute(copy);
                    copy(target, part, 1);
                } else {
                    let copy: extern "system" fn(u64, u64) = transmute(copy);
                    copy(target, part);
                }
            }
        }
    }

    unsafe fn destroy(&self) {
        unsafe {
            let destructor = self.info().destructor;
            if destructor != 0 {
                let destructor: extern "system" fn(u64) = transmute(self.image + destructor as u64);
                destructor(self.object);
            }
        }
    }
}

// --- Los `catch` en marcha ---

/// Un `catch` que se está ejecutando. Mientras tanto, la función sigue en la pila
/// parada donde se lanzó la excepción, pero ya ha salido de ese `try`.
pub struct Catching {
    /// Marco de la función, o del `catch` que contiene a este.
    frame: u64,
    /// Estado en el que está de verdad.
    state: i32,
    /// Nada si no era de C++.
    thrown: Option<Thrown>,
}

/// Da por acabado el `catch` de un marco, si lo hay. `flying` es lo que se está
/// lanzando, que no hay que destruir aunque saliera de él.
unsafe fn finish_catch(frame: u64, flying: Option<Thrown>) {
    let catches = &mut thread_data().catches;
    let Some(index) = catches.iter().rposition(|catch| catch.frame == frame) else {
        return;
    };
    let thrown = catches.remove(index).thrown;
    let used = thrown == flying || catches.iter().any(|catch| catch.thrown == thrown);
    if let Some(thrown) = thrown
        && !used
    {
        unsafe { thrown.destroy() };
    }
}

// --- El recorrido de la pila ---

/// En qué punto de una función con tablas está un marco de la pila.
struct Place {
    image: u64,
    info: &'static FunctionInfo,
    /// Marco de la función, también si es el de uno de sus `catch`.
    function: u64,
    state: i32,
    /// Si es un `catch`, de qué `try`.
    inside: Option<&'static Try>,
}

impl Place {
    unsafe fn new(dispatcher: &Dispatcher, frame: u64) -> Self {
        unsafe {
            let image = dispatcher.image_base;
            let info = *(dispatcher.handler_data as *const u32);
            let info = &*((image + info as u64) as *const FunctionInfo);
            let pc = (dispatcher.control_pc - image) as u32;
            let ranges = table::<Range>(image, info.ranges, info.range_count);
            let range = ranges.iter().take_while(|range| range.start <= pc).last();
            let mut place = Self {
                image,
                info,
                function: frame,
                state: range.map_or(NO_STATE, |range| range.state),
                inside: None,
            };
            let begin = (*dispatcher.function).begin;
            for block in place.tries() {
                let catches = place.catches(block);
                if let Some(catch) = catches.iter().find(|catch| catch.code == begin) {
                    place.function =
                        *(frame.wrapping_add_signed(catch.parent as i64) as *const u64);
                    place.inside = Some(block);
                }
            }
            let catches = &thread_data().catches;
            if let Some(catch) = catches.iter().rfind(|catch| catch.frame == frame) {
                place.state = catch.state;
            }
            place
        }
    }

    unsafe fn tries(&self) -> &'static [Try] {
        unsafe { table(self.image, self.info.tries, self.info.try_count) }
    }

    unsafe fn catches(&self, block: &Try) -> &'static [Catch] {
        unsafe { table(self.image, block.catches, block.catch_count) }
    }

    fn flags(&self) -> u32 {
        // Las tablas de la primera versión acaban antes.
        if self.info.version as u64 & 0x1FFF_FFFF == LAST_VERSION {
            self.info.flags
        } else {
            0
        }
    }

    /// ¿Es un estado de este marco? Los de un `catch` no son los de su función, que
    /// también está en la pila, más arriba.
    fn owns(&self, state: i32) -> bool {
        match self.inside {
            Some(block) => state > block.high && state <= block.catch_high,
            None => state > NO_STATE,
        }
    }

    unsafe fn next(&self, state: i32) -> &'static Unwind {
        let states = unsafe { table::<Unwind>(self.image, self.info.unwind, self.info.states) };
        &states[state as usize]
    }

    /// Destruye lo que haya hasta llegar a `target` o salir del marco.
    unsafe fn unwind(&self, target: i32) {
        let mut state = self.state;
        while state != target && self.owns(state) {
            unsafe {
                let next = self.next(state);
                if next.action != 0 {
                    call(self.image + next.action as u64, self.function);
                }
                state = next.to;
            }
        }
    }

    /// El primer `catch` que quiera la excepción. Los `try` de dentro van antes que
    /// los de fuera.
    unsafe fn find(&self, thrown: Option<&Thrown>) -> Option<(&'static Try, &'static Catch)> {
        unsafe {
            for block in self.tries() {
                if !(block.low..=block.high).contains(&self.state) || !self.owns(block.low) {
                    continue;
                }
                for catch in self.catches(block) {
                    let any = catch.kind == 0 || type_name(self.image, catch.kind).is_empty();
                    if any && (thrown.is_some() || catch.flags & STANDARD == 0) {
                        return Some((block, catch));
                    }
                    let Some(thrown) = thrown else {
                        continue;
                    };
                    if let Some(kind) = thrown.kind_for(catch, self.image) {
                        if catch.object != 0 {
                            let target = self.function.wrapping_add_signed(catch.object as i64);
                            thrown.give(catch, kind, target);
                        }
                        return Some((block, catch));
                    }
                }
            }
        }
        None
    }
}

/// Llama a un trozo de una función, que recibe el marco de esta en el segundo
/// argumento. Los `catch` devuelven por dónde se sigue.
unsafe fn call(code: u64, function: u64) -> u64 {
    // SAFETY: el compilador los hace con esta forma.
    let code: extern "system" fn(u64, u64) -> u64 = unsafe { transmute(code) };
    code(function, function)
}

/// Lo que se guarda en la excepción con la que se desmonta la pila.
mod saved {
    pub const RUN: usize = 0;
    pub const FRAME: usize = 1;
    pub const CODE: usize = 2;
    pub const FUNCTION: usize = 3;
    pub const STATE: usize = 4;
    pub const THROWN: usize = 5; // y los dos siguientes
    pub const COUNT: u32 = 8;
}

/// Ya no queda nada por debajo del marco del destino: ejecuta el `catch`.
unsafe extern "system" fn run_catch(record: *const ExceptionRecord) -> u64 {
    unsafe {
        let saved = (*record).parameters;
        let next = call(saved[saved::CODE], saved[saved::FUNCTION]);
        finish_catch(saved[saved::FRAME], None);
        next
    }
}

/// La excepción que lleva a un `catch`, y qué lanzó quien la provocó.
fn is_ours(record: &ExceptionRecord) -> bool {
    record.code == CONSOLIDATE && record.parameters[saved::RUN] == run_catch as *const () as u64
}

fn flying(record: &ExceptionRecord) -> Option<Thrown> {
    let [object, info, image] = [0, 1, 2].map(|i| record.parameters[saved::THROWN + i]);
    (is_ours(record) && info != 0).then_some(Thrown {
        object,
        info,
        image,
    })
}

/// Manejador de las funciones de C++ con algo que capturar o destruir.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn __CxxFrameHandler3(
    record: *mut ExceptionRecord,
    frame: u64,
    _context: *mut Context,
    dispatcher: *mut Dispatcher,
) -> i32 {
    unsafe {
        let record = &mut *record;
        let place = Place::new(&*dispatcher, frame);
        if record.flags & (ExceptionRecord::UNWINDING | ExceptionRecord::EXIT_UNWIND) != 0 {
            unwind_frame(record, frame, &place);
            return CONTINUE_SEARCH;
        }

        let thrown = Thrown::of(record);
        if thrown.is_none() && place.flags() & ONLY_CXX != 0 {
            return CONTINUE_SEARCH;
        }
        let Some((block, catch)) = place.find(thrown.as_ref()) else {
            if thrown.is_some() && place.flags() & NOEXCEPT != 0 {
                terminate();
            }
            return CONTINUE_SEARCH;
        };
        let code = place.image + catch.code as u64;
        let mut unwinding = ExceptionRecord {
            code: CONSOLIDATE,
            flags: ExceptionRecord::NONCONTINUABLE,
            parameter_count: saved::COUNT,
            ..ExceptionRecord::default()
        };
        let parameters = &mut unwinding.parameters;
        parameters[saved::RUN] = run_catch as *const () as u64;
        parameters[saved::FRAME] = frame;
        parameters[saved::CODE] = code;
        parameters[saved::FUNCTION] = place.function;
        parameters[saved::STATE] = block.low as u64;
        if let Some(thrown) = thrown {
            let values = [thrown.object, thrown.info, thrown.image];
            parameters[saved::THROWN..][..3].copy_from_slice(&values);
        }
        let mut context = MaybeUninit::<Context>::uninit();
        RtlUnwindEx(
            frame,
            code,
            &mut unwinding,
            0,
            context.as_mut_ptr().cast(),
            0,
        );
    }
    CONTINUE_SEARCH
}

unsafe fn unwind_frame(record: &ExceptionRecord, frame: u64, place: &Place) {
    unsafe {
        if record.flags & ExceptionRecord::TARGET_UNWIND == 0 {
            finish_catch(frame, flying(record));
            place.unwind(NO_STATE);
        } else if is_ours(record) {
            let state = record.parameters[saved::STATE] as i32;
            let thrown = flying(record);
            finish_catch(frame, thrown);
            place.unwind(state);
            let data = thread_data();
            data.flying = (data.flying - thrown.is_some() as i32).max(0);
            data.catches.push(Catching {
                frame,
                state: place.next(state).to,
                thrown,
            });
        }
    }
}

// --- Lo que llama el programa ---

#[link(name = "kernel32")]
unsafe extern "system" {
    fn RaiseException(code: u32, flags: u32, count: u32, parameters: *const u64);
    fn RtlPcToFileHeader(address: u64, base: *mut u64) -> u64;
}

/// `throw`. Sin nada que lanzar es un `throw;`, que repite lo que se ha capturado.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn _CxxThrowException(object: u64, info: *const ThrowInfo) -> ! {
    let mut thrown = Thrown {
        object,
        info: info as u64,
        image: 0,
    };
    if info.is_null() {
        match thread_data().catches.last().and_then(|catch| catch.thrown) {
            Some(last) => thrown = last,
            None => terminate(),
        }
    } else {
        unsafe { RtlPcToFileHeader(info as u64, &mut thrown.image) };
    }
    raise(&thrown)
}

/// Lanza algo descrito con unas tablas que no son de ninguna imagen.
pub unsafe fn throw_from(image: u64, object: u64, info: *const ThrowInfo) -> ! {
    raise(&Thrown {
        object,
        info: info as u64,
        image,
    })
}

fn raise(thrown: &Thrown) -> ! {
    thread_data().flying += 1;
    let parameters = [VERSION, thrown.object, thrown.info, thrown.image];
    // SAFETY: los parámetros son los que espera el manejador.
    unsafe { RaiseException(CXX, ExceptionRecord::NONCONTINUABLE, 4, parameters.as_ptr()) };
    terminate()
}

/// Lo que quiere hacer el programa antes de terminar por una excepción sin atender.
static TERMINATE: AtomicU64 = AtomicU64::new(0);

#[unsafe(no_mangle)]
pub extern "C" fn terminate() -> ! {
    // Solo una vez, por si vuelve o por si él mismo acaba aquí.
    let handler = TERMINATE.swap(0, Ordering::AcqRel);
    if handler != 0 {
        // SAFETY: lo puso el programa con esta forma.
        let handler: extern "C" fn() = unsafe { transmute(handler) };
        handler();
    }
    crate::process::abort()
}

#[unsafe(no_mangle)]
pub extern "C" fn set_terminate(handler: u64) -> u64 {
    TERMINATE.swap(handler, Ordering::AcqRel)
}

#[unsafe(no_mangle)]
pub extern "C" fn _get_terminate() -> u64 {
    TERMINATE.load(Ordering::Acquire)
}

#[unsafe(no_mangle)]
pub extern "C" fn __std_terminate() -> ! {
    terminate()
}

/// Dónde guarda el arranque del programa la excepción que nadie ha atendido.
#[unsafe(no_mangle)]
pub extern "C" fn __current_exception() -> *mut u64 {
    &raw mut thread_data().exception[0]
}

#[unsafe(no_mangle)]
pub extern "C" fn __current_exception_context() -> *mut u64 {
    &raw mut thread_data().exception[1]
}

/// Lo que lleva `std::exception`: un texto y si hay que soltarlo.
#[repr(C)]
pub struct ExceptionText {
    text: *mut u8,
    owned: bool,
}

impl ExceptionText {
    pub fn fixed(text: &'static CStr) -> Self {
        Self::borrowed(text.as_ptr().cast())
    }

    pub fn borrowed(text: *const u8) -> Self {
        Self {
            text: text.cast_mut(),
            owned: false,
        }
    }

    pub fn owned(text: *const u8) -> Self {
        Self {
            text: text.cast_mut(),
            owned: true,
        }
    }

    pub fn text(&self) -> *const u8 {
        self.text
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_exception_copy(
    source: *const ExceptionText,
    target: *mut ExceptionText,
) {
    unsafe {
        let ExceptionText { mut text, owned } = source.read();
        if owned && !text.is_null() {
            let bytes = CStr::from_ptr(text.cast()).to_bytes_with_nul();
            text = malloc(bytes.len());
            if !text.is_null() {
                text.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            }
        }
        target.write(ExceptionText { text, owned });
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_exception_destroy(target: *mut ExceptionText) {
    unsafe {
        if (*target).owned {
            free((*target).text);
        }
        target.write(ExceptionText {
            text: ptr::null_mut(),
            owned: false,
        });
    }
}

/// La parte de un objeto que hay en `place`, la descripción que lleva un puntero a miembro.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __AdjustPointer(object: u64, place: *const [i32; 3]) -> u64 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let [offset, table, entry] = *place;
        let base = Base {
            offset,
            table,
            entry,
        };
        base.of(object)
    }
}

/// Destruye lo lanzado, si es de C++ y sabe destruirse.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __DestructExceptionObject(record: *const ExceptionRecord, _throws: u8) {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if let Some(thrown) = record.as_ref().and_then(Thrown::of) {
            thrown.destroy();
        }
    }
}
