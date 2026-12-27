//! Controles que dibuja el programa: lo que se le pregunta y lo que se le manda.

use crate::message::send;
use crate::native::*;

/// Qué clase de control pregunta.
pub const LIST: u32 = 2;
pub const COMBO: u32 = 3;
pub const BUTTON: u32 = 4;

/// Estados de lo que hay que dibujar.
pub mod state {
    pub const SELECTED: u32 = 0x1;
    pub const GRAYED: u32 = 0x2;
    pub const DISABLED: u32 = 0x4;
    pub const FOCUS: u32 = 0x10;
    /// El campo de un `ComboBox`, y no un elemento de su lista.
    pub const COMBO_EDIT: u32 = 0x1000;
}

/// Un control ante la ventana que lo contiene.
#[derive(Clone, Copy)]
pub struct Drawn {
    pub kind: u32,
    /// Quien recibe los mensajes.
    pub parent: u64,
    pub id: u32,
    pub window: u64,
}

/// `MEASUREITEMSTRUCT`.
#[repr(C)]
struct Measure {
    kind: u32,
    id: u32,
    item: u32,
    width: u32,
    height: u32,
    data: u64,
}

/// `DRAWITEMSTRUCT`.
#[repr(C)]
struct Draw {
    kind: u32,
    id: u32,
    item: u32,
    action: u32,
    state: u32,
    window: u64,
    context: u64,
    area: Rect,
    data: u64,
}

/// `DELETEITEMSTRUCT`.
#[repr(C)]
struct Delete {
    kind: u32,
    id: u32,
    item: u32,
    window: u64,
    data: u64,
}

/// `COMPAREITEMSTRUCT`.
#[repr(C)]
struct Compare {
    kind: u32,
    id: u32,
    window: u64,
    first: u32,
    first_data: u64,
    second: u32,
    second_data: u64,
    locale: u32,
}

impl Drawn {
    /// Alto de un elemento, que si el programa no lo cambia es `height`.
    pub fn measure(&self, item: i32, data: u64, width: i32, height: i32) -> i32 {
        const MEASURE_ITEM: u32 = 0x2C;
        let mut measure = Measure {
            kind: self.kind,
            id: self.id,
            item: item as u32,
            width: width.max(0) as u32,
            height: height as u32,
            data,
        };
        let pointer = address(&mut measure);
        send(self.parent, MEASURE_ITEM, self.id as u64, pointer);
        (measure.height as i32).clamp(1, 0xFFFF)
    }

    pub fn draw(&self, context: u64, item: i32, data: u64, area: &Rect, state: u32) {
        const DRAW_ITEM: u32 = 0x2B;
        const WHOLE: u32 = 1;
        let mut draw = Draw {
            kind: self.kind,
            id: self.id,
            item: item as u32,
            action: WHOLE,
            state,
            window: self.window,
            context,
            area: *area,
            data,
        };
        // Que lo que cambie el programa en el contexto no llegue a los demás.
        unsafe {
            let saved = SaveDC(context);
            IntersectClipRect(context, area.left, area.top, area.right, area.bottom);
            send(self.parent, DRAW_ITEM, self.id as u64, address(&mut draw));
            RestoreDC(context, saved);
        }
    }

    pub fn delete(&self, item: i32, data: u64) {
        const DELETE_ITEM: u32 = 0x2D;
        let mut delete = Delete {
            kind: self.kind,
            id: self.id,
            item: item as u32,
            window: self.window,
            data,
        };
        let pointer = address(&mut delete);
        send(self.parent, DELETE_ITEM, self.id as u64, pointer);
    }

    /// Orden entre dos elementos, cada uno con su número y su dato.
    pub fn compare(&self, first: (i32, u64), second: (i32, u64)) -> core::cmp::Ordering {
        const DEFAULT_LOCALE: u32 = 0x400;
        let mut compare = Compare {
            kind: self.kind,
            id: self.id,
            window: self.window,
            first: first.0 as u32,
            first_data: first.1,
            second: second.0 as u32,
            second_data: second.1,
            locale: DEFAULT_LOCALE,
        };
        let pointer = address(&mut compare);
        let order = send(self.parent, wm::COMPARE_ITEM, self.id as u64, pointer);
        (order as i32).cmp(&0)
    }
}
