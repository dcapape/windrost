//! Variables de entorno. La biblioteca guarda su copia, que es la que ven los
//! programas en `_environ`; los cambios se hacen en las dos partes.

use crate::Global;
use crate::errno::{self, EINVAL, ERANGE};
use crate::strings::{duplicate, put, slice};
use crate::sys::*;
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr;

/// Una variable en los dos tipos de texto. Los programas guardan punteros a los
/// valores, así que los que se cambian no se liberan.
struct Variable {
    text: Vec<u16>,
    narrow: *mut u8,
    wide: *mut u16,
}

static VARIABLES: Lock<Vec<Variable>> = Lock::new(Vec::new());

#[unsafe(no_mangle)]
pub static _environ: Global<*mut *mut u8> = Global::new(ptr::null_mut());
#[unsafe(no_mangle)]
pub static _wenviron: Global<*mut *mut u16> = Global::new(ptr::null_mut());
#[unsafe(no_mangle)]
pub static __initenv: Global<*mut *mut u8> = Global::new(ptr::null_mut());
#[unsafe(no_mangle)]
pub static __winitenv: Global<*mut *mut u16> = Global::new(ptr::null_mut());

impl Variable {
    fn new(text: &[u16]) -> Self {
        Self {
            text: text.to_vec(),
            narrow: duplicate(&narrow(text)),
            wide: duplicate(text),
        }
    }

    fn name(&self) -> &[u16] {
        let end = self.text.iter().position(|&c| c == b'=' as u16);
        &self.text[..end.unwrap_or(self.text.len())]
    }
}

fn same(a: &[u16], b: &[u16]) -> bool {
    let upper = |c: &u16| crate::ctype::towupper(*c);
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| upper(a) == upper(b))
}

pub fn init() {
    // SAFETY: el bloque del entorno acaba en un texto vacío.
    unsafe {
        let mut at = GetEnvironmentStringsW().cast_const();
        let mut variables = VARIABLES.lock();
        loop {
            let text = slice(at);
            if text.is_empty() {
                break;
            }
            // Las que empiezan por «=» son las carpetas actuales de cada unidad.
            if text[0] != b'=' as u16 {
                variables.push(Variable::new(text));
            }
            at = at.add(text.len() + 1);
        }
    }
    publish();
    // SAFETY: aún no hay más hilos.
    unsafe {
        *__initenv.get() = *_environ.get();
        *__winitenv.get() = *_wenviron.get();
    }
}

/// Rehace las tablas de punteros.
fn publish() {
    let variables = VARIABLES.lock();
    let narrow = variables.iter().map(|variable| variable.narrow);
    let wide = variables.iter().map(|variable| variable.wide);
    let narrow: Box<[_]> = narrow.chain([ptr::null_mut()]).collect();
    let wide: Box<[_]> = wide.chain([ptr::null_mut()]).collect();
    // Las anteriores pueden seguir en uso.
    // SAFETY: son dos punteros; como mucho, otro hilo lee los anteriores.
    unsafe {
        *_environ.get() = Box::leak(narrow).as_mut_ptr();
        *_wenviron.get() = Box::leak(wide).as_mut_ptr();
    }
}

/// Valor de una variable, como texto de Windows.
pub fn variable(name: &[u16]) -> Option<Vec<u16>> {
    let variables = VARIABLES.lock();
    let found = variables.iter().find(|v| same(v.name(), name))?;
    Some(found.text[name.len() + 1..].to_vec())
}

/// Pone `nombre=valor`; con el valor vacío, borra la variable.
fn change(text: &[u16]) -> i32 {
    let Some(end) = text
        .iter()
        .position(|&c| c == b'=' as u16)
        .filter(|&at| at > 0)
    else {
        errno::set(EINVAL);
        return -1;
    };
    let (name, value) = (&text[..end], &text[end + 1..]);
    let mut variables = VARIABLES.lock();
    let place = variables.iter().position(|v| same(v.name(), name));
    match (place, value.is_empty()) {
        (Some(at), true) => drop(variables.remove(at)),
        (Some(at), false) => variables[at] = Variable::new(text),
        (None, true) => {}
        (None, false) => variables.push(Variable::new(text)),
    }
    drop(variables);
    publish();
    let name = [name, &[0]].concat();
    let value_text = [value, &[0]].concat();
    let value = if value.is_empty() {
        ptr::null()
    } else {
        value_text.as_ptr()
    };
    // SAFETY: los textos acaban en nulo.
    unsafe { SetEnvironmentVariableW(name.as_ptr(), value) };
    0
}

macro_rules! family {
    ($unit:ty, $field:ident, $getenv:ident $getenv_s:ident $dupenv_s:ident $putenv:ident
     $putenv_s:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $getenv(name: *const $unit) -> *mut $unit {
            let name = <$unit>::to_wide(unsafe { slice(name) });
            let variables = VARIABLES.lock();
            let found = variables.iter().find(|v| same(v.name(), &name));
            found.map_or(ptr::null_mut(), |found| {
                // El nombre puede ocupar distinto en cada tipo de texto.
                let size = <$unit>::from_wide(&found.text[..name.len() + 1]).len();
                found.$field.wrapping_add(size)
            })
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $getenv_s(
            needed: *mut usize,
            target: *mut $unit,
            size: usize,
            name: *const $unit,
        ) -> i32 {
            unsafe {
                let value = $getenv(name);
                *needed = 0;
                if !target.is_null() && size > 0 {
                    *target = 0;
                }
                if value.is_null() {
                    return 0;
                }
                let text = slice(value);
                *needed = text.len() + 1;
                if text.len() >= size {
                    return if size == 0 { 0 } else { ERANGE };
                }
                put(target, text);
            }
            0
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $dupenv_s(
            target: *mut *mut $unit,
            size: *mut usize,
            name: *const $unit,
        ) -> i32 {
            unsafe {
                let value = $getenv(name);
                let (copy, count) = if value.is_null() {
                    (ptr::null_mut(), 0)
                } else {
                    (duplicate(slice(value)), slice(value).len() + 1)
                };
                *target = copy;
                if !size.is_null() {
                    *size = count;
                }
            }
            0
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $putenv(text: *const $unit) -> i32 {
            change(&<$unit>::to_wide(unsafe { slice(text) }))
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $putenv_s(name: *const $unit, value: *const $unit) -> i32 {
            let (name, value) = unsafe { (slice(name), slice(value)) };
            let text = [name, &[b'=' as $unit], value].concat();
            if change(&<$unit>::to_wide(&text)) == 0 {
                0
            } else {
                EINVAL
            }
        }
    };
}

family!(u8, narrow, getenv getenv_s _dupenv_s _putenv _putenv_s);
family!(u16, wide, _wgetenv _wgetenv_s _wdupenv_s _wputenv _wputenv_s);

#[unsafe(no_mangle)]
pub extern "C" fn __p__environ() -> *mut *mut *mut u8 {
    _environ.get()
}

#[unsafe(no_mangle)]
pub extern "C" fn __p__wenviron() -> *mut *mut *mut u16 {
    _wenviron.get()
}

#[unsafe(no_mangle)]
pub extern "C" fn __p___initenv() -> *mut *mut *mut u8 {
    __initenv.get()
}

#[unsafe(no_mangle)]
pub extern "C" fn _get_initial_narrow_environment() -> *mut *mut u8 {
    // SAFETY: es un puntero.
    unsafe { *__initenv.get() }
}

#[unsafe(no_mangle)]
pub extern "C" fn _get_initial_wide_environment() -> *mut *mut u16 {
    // SAFETY: igual que arriba.
    unsafe { *__winitenv.get() }
}

#[unsafe(no_mangle)]
pub extern "C" fn _initialize_narrow_environment() -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _initialize_wide_environment() -> i32 {
    0
}
