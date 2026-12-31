//! Why something has not worked, in writing.

use crate::error;

fn describe(reason: u32) -> &'static str {
    match reason {
        0 => "La operación se ha realizado correctamente.",
        131_073 => "Esta red usa una protección que windrost no admite.",
        131_074 => "El perfil pide algo que windrost no admite.",
        163_851 => "La red no está al alcance.",
        229_377 => "La conexión se ha cancelado.",
        229_378 => "La red no ha dejado entrar.",
        229_379 => "La red no contesta.",
        229_383 => "La red no ha dado las claves a tiempo.",
        229_387 => "La red ha cortado la conexión.",
        262_148 => "La contraseña tiene que tener entre 8 y 63 caracteres.",
        262_153 => "La protección del perfil no es válida.",
        262_166 => "La contraseña tiene caracteres que no valen.",
        262_168 => "El tipo de clave del perfil no es válido.",
        294_922 => "La red no se protege como anunciaba. Puede que alguien se haga pasar por ella.",
        294_932 => "La contraseña no es correcta.",
        524_289 => "El perfil no es un XML válido.",
        524_290 => "No existe ese perfil.",
        524_291 => "El nombre del perfil no es válido.",
        524_292 => "Solo se admiten las redes con punto de acceso.",
        524_294 => "El perfil no dice cómo se protege la red.",
        524_307 => "El nombre de la red del perfil no es válido.",
        _ => "Motivo desconocido.",
    }
}

/// It is cut if it does not fit.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WlanReasonCodeToString(
    reason: u32,
    size: u32,
    target: *mut u16,
    reserved: *const u8,
) -> u32 {
    if target.is_null() || size == 0 || !reserved.is_null() {
        return error::INVALID_PARAMETER;
    }
    let units = describe(reason).encode_utf16().take(size as usize - 1);
    for (at, unit) in units.chain([0]).enumerate() {
        // SAFETY: the caller says how many fit.
        unsafe { target.add(at).write_unaligned(unit) };
    }
    0
}
