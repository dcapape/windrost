//! Lo que los programas de C++ preguntan de los tipos: `dynamic_cast`, `typeid` y los
//! nombres. También las excepciones y las funciones de `new` y `delete` del `msvcrt.dll`
//! antiguo, que las lleva con los nombres que les pone el compilador.

use crate::cxx::{ExceptionText, ThrowInfo, terminate};
use crate::memory::malloc;
use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::CStr;
use core::mem::offset_of;
use core::ptr;

/// `type_info`. El nombre, tal como lo escribe el compilador, sigue detrás.
#[repr(C)]
pub struct TypeInfo {
    functions: u64,
    /// El nombre ya leído, si alguien lo ha pedido.
    readable: *mut u8,
    name: [u8; 1],
}

impl TypeInfo {
    unsafe fn name<'a>(&self) -> &'a CStr {
        let start = ptr::from_ref(self).cast::<u8>();
        unsafe { CStr::from_ptr(start.add(offset_of!(TypeInfo, name)).cast()) }
    }

    unsafe fn is(&self, other: &TypeInfo) -> bool {
        ptr::eq(self, other) || unsafe { self.name() == other.name() }
    }
}

/// Lo que hay delante de la tabla de funciones de un objeto. Las direcciones son relativas a
/// la imagen, y también su propio sitio, que dice dónde empieza esta.
#[repr(C)]
struct Locator {
    signature: u32,
    /// Dónde está esta tabla dentro del objeto entero.
    offset: u32,
    /// Dónde se guarda, antes de ella, un desplazamiento más, si no es cero.
    extra: u32,
    kind: u32,
    hierarchy: u32,
    own: u32,
}

#[repr(C)]
struct Hierarchy {
    signature: u32,
    flags: u32,
    count: u32,
    bases: u32,
}

/// Una clase base, o la propia clase, que es la primera. Detrás de cada una van las suyas.
#[repr(C)]
struct Base {
    kind: u32,
    contained: u32,
    /// Dónde está: directamente, o a través de una tabla de bases virtuales.
    offset: i32,
    table: i32,
    entry: i32,
    flags: u32,
}

/// No se ve desde la clase entera, o hay más de una igual.
const HIDDEN: u32 = 1;
const AMBIGUOUS: u32 = 2;
/// Se hereda en privado, desde la clase entera o desde la que la contiene.
const PRIVATE: u32 = 4;

impl Base {
    unsafe fn place(&self, object: u64) -> u64 {
        let mut place = object.wrapping_add_signed(self.offset as i64);
        if self.table >= 0 {
            unsafe {
                let at = object + self.table as u64;
                let table = *(at as *const u64);
                let entry = *(table.wrapping_add_signed(self.entry as i64) as *const i32);
                place = place.wrapping_add_signed(self.table as i64 + entry as i64);
            }
        }
        place
    }
}

unsafe fn locator<'a>(object: u64) -> &'a Locator {
    unsafe {
        let functions = *(object as *const *const *const Locator);
        &**functions.sub(1)
    }
}

/// Dónde empieza el objeto entero.
unsafe fn whole(object: u64, locator: &Locator) -> u64 {
    let mut start = object - locator.offset as u64;
    if locator.extra != 0 {
        let extra = unsafe { *((object - locator.extra as u64) as *const i32) };
        start = start.wrapping_add_signed(-(extra as i64));
    }
    start
}

unsafe fn find(object: u64, delta: i32, source: &TypeInfo, target: &TypeInfo) -> Option<u64> {
    unsafe {
        let locator = locator(object);
        let image = ptr::from_ref(locator) as u64 - locator.own as u64;
        let start = whole(object, locator);
        let from = object.wrapping_add_signed(-(delta as i64));
        let hierarchy = &*((image + locator.hierarchy as u64) as *const Hierarchy);
        let bases = (image + hierarchy.bases as u64) as *const u32;
        let bases = core::slice::from_raw_parts(bases, hierarchy.count as usize);
        let base = |index: usize| &*((image + bases[index] as u64) as *const Base);
        let is = |index: usize, kind: &TypeInfo| {
            kind.is(&*((image + base(index).kind as u64) as *const TypeInfo))
        };
        // La parte de la que se viene, dentro de la que se busca.
        let is_source = |index: usize| is(index, source) && base(index).place(start) == from;
        for outer in (0..bases.len()).filter(|&index| is(index, target)) {
            let inner = outer..=outer + base(outer).contained as usize;
            let reaches = |index| is_source(index) && base(index).flags & PRIVATE == 0;
            if inner
                .into_iter()
                .any(|index| index == outer && is_source(index) || reaches(index))
            {
                return Some(base(outer).place(start));
            }
        }
        // De un lado a otro del objeto: las dos tienen que verse desde la clase entera.
        let is_public = |index: &usize| base(*index).flags & (HIDDEN | PRIVATE) == 0;
        let mut sources = (0..bases.len()).filter(is_public);
        if !sources.any(is_source) {
            return None;
        }
        let is_clear = |index: &usize| is_public(index) && base(*index).flags & AMBIGUOUS == 0;
        let mut targets = (0..bases.len()).filter(is_clear);
        let found = targets.find(|&index| is(index, target))?;
        Some(base(found).place(start))
    }
}

/// `dynamic_cast` a otra clase. Con un puntero, si no se puede da nulo; con una referencia,
/// lanza `std::bad_cast`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __RTDynamicCast(
    object: u64,
    delta: i32,
    source: *const TypeInfo,
    target: *const TypeInfo,
    is_reference: i32,
) -> u64 {
    if object == 0 {
        return 0;
    }
    match unsafe { find(object, delta, &*source, &*target) } {
        Some(found) => found,
        None if is_reference != 0 => throw(b".?AVbad_cast@std@@", c"Bad dynamic_cast!"),
        None => 0,
    }
}

/// `dynamic_cast<void*>`: el objeto entero.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __RTCastToVoid(object: u64) -> u64 {
    if object == 0 {
        return 0;
    }
    unsafe { whole(object, locator(object)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __RTtypeid(object: u64) -> u64 {
    if object == 0 {
        let message = c"Attempted a typeid of nullptr pointer!";
        throw(b".?AVbad_typeid@std@@", message);
    }
    unsafe {
        let locator = locator(object);
        ptr::from_ref(locator) as u64 - locator.own as u64 + locator.kind as u64
    }
}

// --- Lanzar las excepciones de la biblioteca ---

/// Un objeto como los de `std::exception`.
#[repr(C)]
pub struct Exception {
    functions: *const Functions,
    text: ExceptionText,
}

/// Su tabla: cómo se destruye y `what`. Delante va lo que se sabe del tipo, que no hace
/// falta para capturarla.
#[repr(C)]
struct Functions {
    destroy: unsafe extern "C" fn(*mut Exception, u32) -> *mut Exception,
    what: unsafe extern "C" fn(*const Exception) -> *const u8,
}

static FUNCTIONS: Functions = Functions { destroy, what };

unsafe extern "C" fn destroy(object: *mut Exception, flags: u32) -> *mut Exception {
    const RELEASE: u32 = 1;
    unsafe {
        crate::cxx::__std_exception_destroy(&raw mut (*object).text);
        if flags & RELEASE != 0 {
            crate::memory::free(object.cast());
        }
    }
    object
}

unsafe extern "C" fn what(object: *const Exception) -> *const u8 {
    let text = unsafe { (*object).text.text() };
    if text.is_null() {
        c"Unknown exception".as_ptr().cast()
    } else {
        text
    }
}

/// Lanza una de esas, que se puede capturar también como `std::exception`. Las tablas que
/// pondría el compilador se hacen aquí, con las direcciones relativas a su propio bloque.
fn throw(kind: &[u8], message: &'static CStr) -> ! {
    const BASE: &[u8] = b".?AVexception@std@@";
    const ONLY_THIS_CLASS: [u32; 4] = [0, u32::MAX, 0, size_of::<Exception>() as u32];
    let mut block: Vec<u32> = Vec::new();
    // Primero, los dos tipos: la tabla, el nombre leído y el nombre.
    let mut kinds = [0; 2];
    for (place, name) in kinds.iter_mut().zip([kind, BASE]) {
        *place = block.len() as u32 * 4;
        block.extend([0; 4]);
        let mut bytes = name.to_vec();
        bytes.resize((name.len() + 1).next_multiple_of(8), 0);
        let words = bytes
            .as_chunks()
            .0
            .iter()
            .map(|&word| u32::from_le_bytes(word));
        block.extend(words);
    }
    // Con qué se puede capturar cada uno, la lista de los dos y lo que se lanza.
    let entries = kinds.map(|kind| {
        let place = block.len() as u32 * 4;
        block.extend([0, kind]);
        block.extend(ONLY_THIS_CLASS);
        block.push(0);
        place
    });
    let list = block.len() as u32 * 4;
    block.extend([2, entries[0], entries[1]]);
    let info = block.len() * 4;
    block.extend([0, 0, 0, list]);
    // Tiene que durar tanto como la excepción, que no se sabe cuándo se suelta.
    let image = block.leak().as_ptr() as u64;
    let object = alloc::boxed::Box::new(Exception {
        functions: &FUNCTIONS,
        text: ExceptionText::fixed(message),
    });
    let object = alloc::boxed::Box::into_raw(object) as u64;
    unsafe { crate::cxx::throw_from(image, object, (image + info as u64) as *const ThrowInfo) }
}

// --- `type_info` ---
//
// Quien llama da la dirección del nombre leído, detrás de la tabla de funciones.

unsafe fn info<'a>(data: *const u8) -> &'a TypeInfo {
    unsafe { &*data.sub(offset_of!(TypeInfo, readable)).cast() }
}

/// Cero si son el mismo tipo.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_type_info_compare(a: *const u8, b: *const u8) -> i32 {
    if a == b {
        return 0;
    }
    // El punto con el que empiezan no cuenta.
    unsafe { info(a).name().to_bytes().cmp(info(b).name().to_bytes()) as i32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_type_info_hash(data: *const u8) -> usize {
    const START: u64 = 0xCBF2_9CE4_8422_2325;
    const PRIME: u64 = 0x100_0000_01B3;
    let name = unsafe { info(data).name() }.to_bytes();
    let mix = |hash: u64, &c: &u8| (hash ^ c as u64).wrapping_mul(PRIME);
    let hash = name.iter().skip(1).fold(START, mix);
    (hash ^ hash >> 32) as usize
}

/// El nombre como se escribe en C++. Se lee la primera vez y se queda guardado.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_type_info_name(data: *mut u8, _list: u64) -> *const u8 {
    use core::sync::atomic::{AtomicPtr, Ordering};
    unsafe {
        let readable = AtomicPtr::from_ptr(data.cast::<*mut u8>());
        let known = readable.load(Ordering::Acquire);
        if !known.is_null() {
            return known;
        }
        let name = info(data).name().to_string_lossy();
        let text = readable_name(&name).unwrap_or_else(|| String::from(&name[1..]));
        let block = malloc(text.len() + 1);
        if block.is_null() {
            return ptr::null();
        }
        block.copy_from_nonoverlapping(text.as_ptr(), text.len());
        *block.add(text.len()) = 0;
        let (first, last) = (Ordering::AcqRel, Ordering::Acquire);
        match readable.compare_exchange(ptr::null_mut(), block, first, last) {
            Ok(_) => block,
            Err(other) => {
                crate::memory::free(block);
                other
            }
        }
    }
}

/// Los nombres leídos duran lo que el programa.
#[unsafe(no_mangle)]
pub extern "C" fn __std_type_info_destroy_list(_list: u64) {}

type Allocate = unsafe extern "C" fn(usize) -> *mut u8;

/// Como se escribiría en C++ un nombre del compilador. Solo se leen los de tipos; los demás se
/// quedan como están.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __unDName(
    target: *mut u8,
    name: *const u8,
    size: i32,
    allocate: Option<Allocate>,
    _release: u64,
    _flags: u16,
) -> *mut u8 {
    if name.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let name = core::ffi::CStr::from_ptr(name.cast()).to_string_lossy();
        let dotted = alloc::format!(".{}", name.trim_start_matches('.'));
        let text = readable_name(&dotted).unwrap_or_else(|| name.into());
        let (target, room) = match (target.is_null(), allocate) {
            (true, Some(allocate)) => (allocate(text.len() + 1), text.len() + 1),
            _ => (target, size.max(0) as usize),
        };
        if target.is_null() || room == 0 {
            return ptr::null_mut();
        }
        let count = text.len().min(room - 1);
        target.copy_from_nonoverlapping(text.as_ptr(), count);
        *target.add(count) = 0;
        target
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __unDNameEx(
    target: *mut u8,
    name: *const u8,
    size: i32,
    allocate: Option<Allocate>,
    release: u64,
    _parameters: u64,
    flags: u32,
) -> *mut u8 {
    unsafe { __unDName(target, name, size, allocate, release, flags as u16) }
}

/// Lee un nombre de tipo: los básicos, los punteros y referencias a otros, y las clases con
/// sus espacios de nombres. Las plantillas se quedan sin leer.
fn readable_name(name: &str) -> Option<String> {
    let mut reader = Reader {
        rest: name.strip_prefix('.')?,
        seen: Vec::new(),
    };
    let text = reader.kind()?;
    reader.rest.is_empty().then_some(text)
}

struct Reader<'a> {
    rest: &'a str,
    /// Los nombres que ya han salido, a los que se puede volver con un número.
    seen: Vec<&'a str>,
}

impl<'a> Reader<'a> {
    fn take(&mut self, prefix: &str) -> bool {
        let rest = self.rest.strip_prefix(prefix);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    fn kind(&mut self) -> Option<String> {
        // Los tipos de los objetos que se lanzan llevan delante cómo se devuelven.
        if self.take("?A") {
            return self.kind();
        }
        for (code, text) in [
            ("_N", "bool"),
            ("_J", "__int64"),
            ("_K", "unsigned __int64"),
            ("_W", "wchar_t"),
            ("_Q", "char8_t"),
            ("_S", "char16_t"),
            ("_U", "char32_t"),
            ("C", "signed char"),
            ("D", "char"),
            ("E", "unsigned char"),
            ("F", "short"),
            ("G", "unsigned short"),
            ("H", "int"),
            ("I", "unsigned int"),
            ("J", "long"),
            ("K", "unsigned long"),
            ("M", "float"),
            ("N", "double"),
            ("O", "long double"),
            ("X", "void"),
        ] {
            if self.take(code) {
                return Some(String::from(text));
            }
        }
        for (code, text) in [
            ("V", "class"),
            ("U", "struct"),
            ("T", "union"),
            ("W4", "enum"),
        ] {
            if self.take(code) {
                return Some(alloc::format!("{text} {}", self.name()?));
            }
        }
        for (code, mark) in [
            ("PE", "* __ptr64"),
            ("QE", "* const __ptr64"),
            ("AE", "& __ptr64"),
        ] {
            if self.take(code) {
                let is_constant = !self.take("A");
                if is_constant && !self.take("B") {
                    return None;
                }
                let constant = if is_constant { " const" } else { "" };
                return Some(alloc::format!("{}{constant} {mark}", self.kind()?));
            }
        }
        None
    }

    /// De dentro afuera, y acaba en `@`.
    fn name(&mut self) -> Option<String> {
        let mut parts = Vec::new();
        while !self.take("@") {
            let first = self.rest.chars().next()?;
            if let Some(index) = first.to_digit(10) {
                parts.push(*self.seen.get(index as usize)?);
                self.rest = &self.rest[1..];
                continue;
            }
            if self.take("?A0x") {
                let (_, rest) = self.rest.split_once('@')?;
                self.rest = rest;
                parts.push("`anonymous namespace'");
                continue;
            }
            let (part, rest) = self.rest.split_once('@')?;
            if part.starts_with('?') || part.is_empty() {
                return None;
            }
            self.rest = rest;
            self.seen.push(part);
            parts.push(part);
        }
        parts.reverse();
        Some(parts.join("::"))
    }
}

// --- Los nombres de `msvcrt.dll` ---

macro_rules! decorated {
    ($($name:literal = $own:literal;)*) => {
        core::arch::global_asm!(
            ".section .drectve,\"yn\"",
            $(concat!(".ascii \" -export:\\\"", $name, "\\\"=", $own, "\""),)*
            ".text",
        );
    };
}

decorated! {
    "??2@YAPEAX_K@Z" = "malloc";
    "??_U@YAPEAX_K@Z" = "malloc";
    "??3@YAXPEAX@Z" = "free";
    "??_V@YAXPEAX@Z" = "free";
    "??1type_info@@UEAA@XZ" = "mios_nothing";
    "?terminate@@YAXXZ" = "terminate";
    "??0exception@@QEAA@AEBQEBD@Z" = "mios_exception_new";
    "??0exception@@QEAA@AEBQEBDH@Z" = "mios_exception_borrow";
    "??0exception@@QEAA@AEBV0@@Z" = "mios_exception_copy";
    "??1exception@@UEAA@XZ" = "mios_exception_end";
    "?what@exception@@UEBAPEBDXZ" = "mios_exception_what";
}

#[unsafe(no_mangle)]
extern "C" fn mios_nothing() {}

/// Con una copia del texto.
#[unsafe(no_mangle)]
unsafe extern "C" fn mios_exception_new(
    object: *mut Exception,
    text: *const *const u8,
) -> *mut Exception {
    unsafe {
        let source = ExceptionText::owned(*text);
        (&raw mut (*object).functions).write(&FUNCTIONS);
        crate::cxx::__std_exception_copy(&source, &raw mut (*object).text);
    }
    object
}

/// Sin copiarlo.
#[unsafe(no_mangle)]
unsafe extern "C" fn mios_exception_borrow(
    object: *mut Exception,
    text: *const *const u8,
    _marker: i32,
) -> *mut Exception {
    unsafe {
        let text = ExceptionText::borrowed(*text);
        object.write(Exception {
            functions: &FUNCTIONS,
            text,
        });
    }
    object
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mios_exception_copy(
    object: *mut Exception,
    source: *const Exception,
) -> *mut Exception {
    unsafe {
        (&raw mut (*object).functions).write(&FUNCTIONS);
        crate::cxx::__std_exception_copy(&raw const (*source).text, &raw mut (*object).text);
    }
    object
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mios_exception_end(object: *mut Exception) {
    unsafe { destroy(object, 0) };
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mios_exception_what(object: *const Exception) -> *const u8 {
    unsafe { what(object) }
}

// --- Lo que queda pendiente ---

/// Las excepciones lanzadas que aún nadie ha capturado.
#[unsafe(no_mangle)]
pub extern "C" fn __uncaught_exceptions() -> i32 {
    crate::errno::thread_data().flying
}

#[unsafe(no_mangle)]
pub extern "C" fn __uncaught_exception() -> bool {
    __uncaught_exceptions() > 0
}

#[unsafe(no_mangle)]
pub extern "C" fn __processing_throw() -> *mut i32 {
    &raw mut crate::errno::thread_data().flying
}

/// Lo que haría una función que no puede lanzar lo que ha lanzado.
#[unsafe(no_mangle)]
pub extern "C" fn unexpected() -> ! {
    terminate()
}

#[unsafe(no_mangle)]
pub extern "C" fn set_unexpected(_handler: u64) -> u64 {
    0
}
