//! Pantallas táctiles, lápices y gestos. No hay ninguno: se contesta como un Windows sin ellos.

use crate::native::*;
use crate::{Bool, FALSE, TRUE};

/// Todo esto pregunta por un dedo o un lápiz que nadie ha anunciado.
macro_rules! no_pointer {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            set_error(error::INVALID_PARAMETER);
            FALSE
        }
    )* };
}

no_pointer! {
    GetPointerPenInfo GetPointerPenInfoHistory GetPointerFramePenInfo
    GetPointerFramePenInfoHistory GetPointerTouchInfo GetPointerTouchInfoHistory
    GetPointerFrameTouchInfo GetPointerFrameTouchInfoHistory GetPointerFrameInfo
    GetPointerFrameInfoHistory GetPointerInfoHistory GetPointerCursorId GetPointerDevice
    GetPointerDeviceRects GetPointerDeviceProperties GetPointerDeviceCursors
    GetRawPointerDeviceData GetPointerInputTransform SkipPointerFrameMessages
}

/// Los mensajes de gestos y de dedos no llegan nunca: no hay ninguno que sea válido.
macro_rules! no_gesture {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            set_error(error::INVALID_HANDLE);
            FALSE
        }
    )* };
}

no_gesture! { GetGestureInfo GetGestureExtraArgs CloseGestureInfoHandle }

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPointerDevices(count: *mut u32, _target: u64) -> Bool {
    if count.is_null() {
        set_error(error::INVALID_PARAMETER);
        return FALSE;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { *count = 0 };
    TRUE
}

fn is_window(window: u64) -> Bool {
    if info(window).is_some() {
        return TRUE;
    }
    set_error(error::INVALID_WINDOW);
    FALSE
}

/// Se avisará cuando aparezca alguno.
#[unsafe(no_mangle)]
pub extern "system" fn RegisterPointerDeviceNotifications(window: u64, _near: Bool) -> Bool {
    is_window(window)
}

#[unsafe(no_mangle)]
pub extern "system" fn RegisterTouchHitTestingWindow(window: u64, _how: u32) -> Bool {
    is_window(window)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsTouchWindow(_window: u64, flags: *mut u32) -> Bool {
    // SAFETY: lo garantiza quien llama.
    if let Some(flags) = unsafe { flags.as_mut() } {
        *flags = 0;
    }
    FALSE
}

/// Ninguna lo es, porque `RegisterTouchWindow` no puede apuntarlas.
#[unsafe(no_mangle)]
pub extern "system" fn UnregisterTouchWindow(_window: u64) -> Bool {
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn SetGestureConfig(
    window: u64,
    _reserved: u32,
    _count: u32,
    _configuration: u64,
    _size: u32,
) -> Bool {
    is_window(window)
}

/// El ratón sigue con sus mensajes de siempre.
#[unsafe(no_mangle)]
pub extern "system" fn EnableMouseInPointer(enable: Bool) -> Bool {
    const NOT_SUPPORTED: u32 = 50;
    if enable == FALSE {
        return TRUE;
    }
    set_error(NOT_SUPPORTED);
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn IsMouseInPointerEnabled() -> Bool {
    FALSE
}

/// `INPUT_MESSAGE_SOURCE`: de qué aparato es y quién lo manda. No se sabe.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrentInputMessageSource(source: *mut [u32; 2]) -> Bool {
    if source.is_null() {
        set_error(error::INVALID_PARAMETER);
        return FALSE;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { *source = [0, 0] };
    TRUE
}

/// `TOUCH_HIT_TESTING_PROXIMITY_EVALUATION`.
#[repr(C)]
pub struct Proximity {
    score: u16,
    at: Point,
}

/// Cuánto le toca a un control el toque de un dedo. Más allá de esto, nada.
const FARTHEST: u16 = 0xFFF;

unsafe fn evaluate(area: &Rect, touch: *const Point, target: *mut Proximity) -> Bool {
    // SAFETY: el toque empieza por el número del dedo y sigue por dónde ha sido.
    unsafe {
        let at = touch.byte_add(4).read_unaligned();
        let nearest = Point {
            x: at.x.clamp(area.left, (area.right - 1).max(area.left)),
            y: at.y.clamp(area.top, (area.bottom - 1).max(area.top)),
        };
        let distance = (at.x - nearest.x).unsigned_abs() + (at.y - nearest.y).unsigned_abs();
        *target = Proximity {
            score: distance.min(FARTHEST as u32) as u16,
            at: nearest,
        };
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvaluateProximityToRect(
    area: *const Rect,
    touch: *const Point,
    target: *mut Proximity,
) -> Bool {
    unsafe { evaluate(&*area, touch, target) }
}

/// Cuenta el rectángulo que contiene a la figura.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvaluateProximityToPolygon(
    count: u32,
    points: *const Point,
    touch: *const Point,
    target: *mut Proximity,
) -> Bool {
    if count < 3 {
        set_error(error::INVALID_PARAMETER);
        return FALSE;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let points = core::slice::from_raw_parts(points, count as usize);
        let one = |point: &Point| Rect::sized(point.x, point.y, 1, 1);
        let area = points
            .iter()
            .map(one)
            .fold(one(&points[0]), |all, part| all.union(&part));
        evaluate(&area, touch, target)
    }
}

/// Lo que se contesta a `WM_TOUCHHITTESTING`: la nota y cuánto mover el toque.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PackTouchHitTestingProximityEvaluation(
    touch: *const Point,
    found: *const Proximity,
) -> u64 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let at = touch.byte_add(4).read_unaligned();
        let found = &*found;
        let part = |distance: i32| (distance.clamp(-128, 127) as u8) as u64;
        let moved = part(found.at.x - at.x) << 8 | part(found.at.y - at.y);
        moved << 16 | found.score as u64
    }
}

/// `AR_NOSENSOR`: la pantalla no sabe cómo está puesta.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAutoRotationState(state: *mut u32) -> Bool {
    const NO_SENSOR: u32 = 0x10;
    if state.is_null() {
        return FALSE;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { *state = NO_SENSOR };
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn SetDisplayAutoRotationPreferences(_orientation: u32) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDisplayAutoRotationPreferences(orientation: *mut u32) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { *orientation = 0 };
    TRUE
}
