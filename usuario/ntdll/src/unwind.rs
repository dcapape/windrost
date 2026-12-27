//! Desenrollado de la pila de x64, con las tablas `.pdata` y `.xdata` que describe
//! la documentación de Microsoft («x64 exception handling»).

use crate::loader;
use crate::sync::Lock;
use alloc::vec::Vec;
use comun::nt::{Context, RuntimeFunction, Status};

pub const EXCEPTION_HANDLER: u8 = 1;
pub const TERMINATION_HANDLER: u8 = 2;
const CHAINED: u8 = 4;

/// Tablas que registra un programa para el código que genera.
struct DynamicTable {
    functions: *const RuntimeFunction,
    count: usize,
    base: u64,
}

static DYNAMIC: Lock<Vec<DynamicTable>> = Lock::new(Vec::new());

/// Da la función a la que pertenece una dirección, o nulo.
type FindFunction = extern "system" fn(u64, u64) -> *const RuntimeFunction;

/// Un trozo de código cuyas funciones dice el programa cuando se le pregunta.
#[derive(Clone, Copy)]
struct Asked {
    identifier: u64,
    base: u64,
    size: u32,
    find: FindFunction,
    context: u64,
}

static ASKED: Lock<Vec<Asked>> = Lock::new(Vec::new());

fn search(functions: *const RuntimeFunction, count: usize, offset: u32) -> *const RuntimeFunction {
    // SAFETY: es la tabla de una imagen, ordenada, con ese número de entradas.
    let functions = unsafe { core::slice::from_raw_parts(functions, count) };
    let next = functions.partition_point(|function| function.begin <= offset);
    match next.checked_sub(1).map(|index| &functions[index]) {
        Some(function) if offset < function.end => function,
        _ => core::ptr::null(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlLookupFunctionEntry(
    pc: u64,
    image_base: *mut u64,
    _history: u64,
) -> *const RuntimeFunction {
    if let Some((base, functions, count)) = loader::function_table(pc) {
        unsafe { *image_base = base };
        return search(functions.cast(), count, (pc - base) as u32);
    }
    for table in DYNAMIC.lock().iter() {
        if let Ok(offset) = u32::try_from(pc.wrapping_sub(table.base)) {
            let found = search(table.functions, table.count, offset);
            if !found.is_null() {
                unsafe { *image_base = table.base };
                return found;
            }
        }
    }
    let holds = |asked: &&Asked| pc.wrapping_sub(asked.base) < asked.size as u64;
    let asked = ASKED.lock().iter().find(holds).copied();
    if let Some(asked) = asked {
        // Sin el cerrojo: es código del programa.
        let found = (asked.find)(pc, asked.context);
        if !found.is_null() {
            unsafe { *image_base = asked.base };
            return found;
        }
    }
    unsafe { *image_base = 0 };
    core::ptr::null()
}

/// El identificador lleva puestos los dos bits bajos, para distinguirlo de una tabla.
#[unsafe(no_mangle)]
pub extern "system" fn RtlInstallFunctionTableCallback(
    identifier: u64,
    base: u64,
    size: u32,
    find: FindFunction,
    context: u64,
    _debugger_library: *const u16,
) -> u8 {
    if identifier & 3 != 3 {
        return 0;
    }
    ASKED.lock().push(Asked {
        identifier,
        base,
        size,
        find,
        context,
    });
    1
}

/// Una tabla con sitio para más funciones, que se van contando con `RtlGrowFunctionTable`.
/// El identificador es la dirección de la tabla.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAddGrowableFunctionTable(
    target: *mut u64,
    functions: *const RuntimeFunction,
    count: u32,
    _maximum: u32,
    start: u64,
    _end: u64,
) -> Status {
    RtlAddFunctionTable(functions, count, start);
    unsafe { *target = functions as u64 };
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlGrowFunctionTable(table: u64, count: u32) {
    let mut tables = DYNAMIC.lock();
    if let Some(table) = tables.iter_mut().find(|one| one.functions as u64 == table) {
        table.count = count as usize;
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlDeleteGrowableFunctionTable(table: u64) {
    RtlDeleteFunctionTable(table as *const RuntimeFunction);
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlAddFunctionTable(
    functions: *const RuntimeFunction,
    count: u32,
    base: u64,
) -> u8 {
    DYNAMIC.lock().push(DynamicTable {
        functions,
        count: count as usize,
        base,
    });
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlDeleteFunctionTable(functions: *const RuntimeFunction) -> u8 {
    if functions as u64 & 3 == 3 {
        let mut asked = ASKED.lock();
        let before = asked.len();
        asked.retain(|one| one.identifier != functions as u64);
        return (asked.len() < before) as u8;
    }
    let mut tables = DYNAMIC.lock();
    let before = tables.len();
    tables.retain(|table| table.functions != functions);
    (tables.len() < before) as u8
}

unsafe fn load<T: Copy>(address: u64) -> T {
    unsafe { (address as *const T).read_unaligned() }
}

fn pop(context: &mut Context) -> u64 {
    let rsp = &mut context.registers[Context::RSP];
    // SAFETY: es la pila del hilo; si está dañada, falla como en Windows.
    let value = unsafe { load(*rsp) };
    *rsp += 8;
    value
}

/// Si `pc` está en el epílogo de una función, lo ejecuta. El compilador solo usa
/// estas formas: `add rsp` o `lea rsp`, varios `pop` y un `ret` o un salto.
unsafe fn run_epilogue(
    pc: u64,
    function: (u64, u64),
    frame_register: usize,
    context: &mut Context,
) -> bool {
    let mut at = pc;
    let mut trial = context.registers;
    let byte = |address: u64| -> u8 { unsafe { load(address) } };
    let rsp = Context::RSP;

    // Solo puede ir al principio, y solo una vez.
    match [byte(at), byte(at + 1), byte(at + 2)] {
        [0x48, 0x83, 0xC4] => {
            trial[rsp] = trial[rsp].wrapping_add_signed(byte(at + 3) as i8 as i64);
            at += 4;
        }
        [0x48, 0x81, 0xC4] => {
            let amount: i32 = unsafe { load(at + 3) };
            trial[rsp] = trial[rsp].wrapping_add_signed(amount as i64);
            at += 7;
        }
        [prefix @ (0x48 | 0x49), 0x8D, modrm] if frame_register != 0 => {
            // lea rsp, [registro + desplazamiento]
            let register = (modrm & 7) as usize | ((prefix & 1) as usize) << 3;
            if modrm >> 3 & 7 != 4 || register != frame_register || modrm & 7 == 4 {
                return false;
            }
            let (amount, length): (i64, u64) = match modrm >> 6 {
                0 => (0, 3),
                1 => (byte(at + 3) as i8 as i64, 4),
                2 => (unsafe { load::<i32>(at + 3) } as i64, 7),
                _ => return false,
            };
            trial[rsp] = trial[register].wrapping_add_signed(amount);
            at += length;
        }
        _ => {}
    }

    loop {
        let (register, length) = match [byte(at), byte(at + 1)] {
            [op @ 0x58..=0x5F, _] => ((op & 7) as usize, 1),
            [0x41, op @ 0x58..=0x5F] => ((op & 7) as usize | 8, 2),
            _ => break,
        };
        trial[register] = unsafe { load(trial[rsp]) };
        trial[rsp] += 8;
        at += length;
    }

    let leaves = |target: u64| !(function.0..function.1).contains(&target);
    let ends = match [byte(at), byte(at + 1)] {
        [0xC3, _] | [0xF3, 0xC3] | [0xC2, _] => true,
        [0xEB, offset] => leaves((at + 2).wrapping_add_signed(offset as i8 as i64)),
        [0xE9, _] => {
            let offset: i32 = unsafe { load(at + 1) };
            leaves((at + 5).wrapping_add_signed(offset as i64))
        }
        [0xFF, 0x25] => true,
        [0x48, 0xFF] => byte(at + 2) >> 3 & 7 == 4, // jmp por registro o memoria
        _ => false,
    };
    if ends {
        context.registers = trial;
        context.rip = pop(context);
    }
    ends
}

/// Deja en `context` los registros que tenía quien llamó a la función. Devuelve el
/// manejador de la función, si tiene uno del tipo pedido.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlVirtualUnwind(
    handler_type: u32,
    image_base: u64,
    pc: u64,
    function: *const RuntimeFunction,
    context: *mut Context,
    handler_data: *mut u64,
    establisher_frame: *mut u64,
    _pointers: u64,
) -> u64 {
    let context = unsafe { &mut *context };
    let mut function = unsafe { *function };
    let mut offset = Some((pc - image_base) as u32 - function.begin);
    let mut frame = None;
    loop {
        // Una entrada puede remitir a otra.
        while function.unwind & 1 != 0 {
            function = unsafe { load(image_base + (function.unwind & !1) as u64) };
        }
        let info = image_base + function.unwind as u64;
        let [first, prolog_size, count, frame_info]: [u8; 4] = unsafe { load(info) };
        let (version, flags) = (first & 7, first >> 3);
        let (frame_register, frame_offset) =
            ((frame_info & 15) as usize, (frame_info >> 4) as u64 * 16);
        let codes = info + 4;
        let code = |index: u64| -> u16 { unsafe { load(codes + 2 * index) } };
        let in_prolog = offset.is_some_and(|offset| offset < prolog_size as u32);

        // Referencia de las posiciones guardadas: la cima de la parte fija.
        let base = if frame_register == 0 {
            context.registers[Context::RSP]
        } else {
            let established = !in_prolog
                || (0..count as u64).any(|index| {
                    let code = code(index);
                    code >> 8 & 15 == 3 && (code & 0xFF) as u32 <= offset.unwrap_or(0)
                });
            if established {
                context.registers[frame_register] - frame_offset
            } else {
                context.registers[Context::RSP]
            }
        };
        let is_first = frame.is_none();
        unsafe { *establisher_frame = *frame.get_or_insert(base) };

        if is_first && !in_prolog && version == 1 {
            let limits = (
                image_base + function.begin as u64,
                image_base + function.end as u64,
            );
            if unsafe { run_epilogue(pc, limits, frame_register, context) } {
                return 0;
            }
        }

        let mut machine_frame = false;
        let mut index = 0;
        while index < count as u64 {
            let current = code(index);
            let (at, operation, operand) = (current & 0xFF, current >> 8 & 15, current >> 12);
            let short = || code(index + 1) as u64;
            let long = || code(index + 1) as u64 | (code(index + 2) as u64) << 16;
            // Dentro del prólogo solo se deshace lo que ya se haya ejecutado.
            let apply = !in_prolog || at as u32 <= offset.unwrap_or(0);
            let register = operand as usize;
            let mut used = 1;
            match operation {
                0 if apply => context.registers[register] = pop(context),
                1 => {
                    let size = match operand {
                        0 => {
                            used = 2;
                            short() * 8
                        }
                        _ => {
                            used = 3;
                            long()
                        }
                    };
                    if apply {
                        context.registers[Context::RSP] += size;
                    }
                }
                2 if apply => context.registers[Context::RSP] += operand as u64 * 8 + 8,
                3 if apply => context.registers[Context::RSP] = base,
                4 | 5 => {
                    let place = if operation == 4 { short() * 8 } else { long() };
                    used = if operation == 4 { 2 } else { 3 };
                    if apply {
                        context.registers[register] = unsafe { load(base + place) };
                    }
                }
                8 | 9 => {
                    let place = if operation == 8 { short() * 16 } else { long() };
                    used = if operation == 8 { 2 } else { 3 };
                    if apply {
                        let value: [u8; 16] = unsafe { load(base + place) };
                        // Los registros XMM empiezan en el byte 160 de `fxsave`.
                        context.float[160 + 16 * register..][..16].copy_from_slice(&value);
                    }
                }
                10 if apply => {
                    // Marco de una interrupción, con o sin código de error.
                    let rsp = context.registers[Context::RSP] + operand as u64 * 8;
                    context.rip = unsafe { load(rsp) };
                    context.registers[Context::RSP] = unsafe { load(rsp + 24) };
                    machine_frame = true;
                }
                _ => {}
            }
            index += used;
        }

        let after = codes + 2 * (count as u64).next_multiple_of(2);
        if flags & CHAINED != 0 {
            function = unsafe { load(after) };
            offset = None;
            continue;
        }
        if !machine_frame {
            context.rip = pop(context);
        }
        if in_prolog || flags as u32 & handler_type == 0 {
            return 0;
        }
        unsafe { *handler_data = after + 4 };
        return image_base + unsafe { load::<u32>(after) } as u64;
    }
}
