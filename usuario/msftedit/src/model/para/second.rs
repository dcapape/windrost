//! Lo que `ITextPara2` añade al formato de los párrafos.

use super::*;

pub extern "system" fn absent(_: u64) -> i32 {
    E_NOTIMPL
}

/// La puntuación puede quedar fuera del margen; no se puede cambiar.
pub unsafe extern "system" fn hangs(_: u64, target: *mut i32) -> i32 {
    unsafe { *target = TRUE };
    S_OK
}

pub unsafe extern "system" fn off(_: u64, target: *mut i32) -> i32 {
    unsafe { *target = FALSE };
    S_OK
}

pub extern "system" fn ignore(_: u64, _: i32) -> i32 {
    S_OK
}

/// Cómo se ponen en su línea las letras de distinto alto.
pub struct Upright;
impl Number for Upright {
    const MASK: u32 = part::UPRIGHT;
    fn is_valid(value: i32) -> bool {
        const MOST: i32 = 4;
        (0..=MOST).contains(&value)
    }
    fn get(format: &Paragraph) -> i32 {
        format.upright as i32
    }
    fn set(format: &mut Paragraph, value: i32) {
        format.upright = value as u8;
    }
}

/// Se guarda para el programa: aquí no hay cuadrícula.
pub struct Grid;
impl Number for Grid {
    const MASK: u32 = part::GRID;
    fn is_valid(value: i32) -> bool {
        matches!(value, TRUE | FALSE)
    }
    fn get(format: &Paragraph) -> i32 {
        as_bool(format.has_grid)
    }
    fn set(format: &mut Paragraph, value: i32) {
        format.has_grid = value != FALSE;
    }
}

const KNOWN: u16 = 0xD0FF;

pub unsafe extern "system" fn effects(this: u64, value: *mut i32, given: *mut i32) -> i32 {
    /// Los que siempre son iguales, porque no están hechos.
    const REST: u16 = 0xD000;
    match para(this).read() {
        Ok(own) => unsafe {
            *value = (own.format.effects & KNOWN) as i32;
            *given = ((own.mask >> 16) as u16 & KNOWN | REST) as i32;
            S_OK
        },
        Err(error) => error,
    }
}

pub extern "system" fn set_effects(this: u64, value: i32, given: i32) -> i32 {
    let given = given as u16 & (part::EFFECTS >> 16) as u16;
    para(this).write((given as u32) << 16, |format| {
        format.effects = format.effects & !given | value as u16 & given;
    })
}

/// Solo hay una, y es de las fórmulas.
pub extern "system" fn no_property(_: u64, _: i32) -> i32 {
    E_INVALIDARG
}

/// El formato de fábrica de un documento, en una copia.
pub fn normal(model: &Rc<Model>, rich: &Rich) -> u64 {
    let own = Own {
        mask: u32::MAX,
        format: (*rich.normal_paragraph).clone(),
    };
    let para = Para {
        model: model.clone(),
        span: None,
        own: RefCell::new(Some(own)),
    };
    Held::create(&TABLE, para)
}

/// Pone el formato de fábrica, también en los párrafos que lo tenían.
pub unsafe fn set_normal(model: &Rc<Model>, source: u64) -> i32 {
    let Some(source) = (unsafe { other(source) }) else {
        return E_INVALIDARG;
    };
    let own = match source.read() {
        Ok(own) => own,
        Err(error) => return error,
    };
    model.with(|rich| {
        let mut new = (*rich.normal_paragraph).clone();
        AskedParagraph::new(own.mask & !part::RELATIVE_START, own.format).apply(&mut new);
        let old = core::mem::replace(&mut rich.normal_paragraph, Rc::new(new));
        rich.renew_paragraphs(&old);
        rich.arrange();
        S_OK
    })
}
