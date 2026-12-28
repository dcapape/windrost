//! Lo que `user32` y `gdi32` le piden al núcleo. En Windows es la parte de
//! `win32k.sys`, que no está documentada: las operaciones son propias de mi-os.

/// `RECT` de Windows. El borde derecho y el de abajo quedan fuera.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn sized(left: i32, top: i32, width: i32, height: i32) -> Self {
        Self::new(
            left,
            top,
            left.saturating_add(width),
            top.saturating_add(height),
        )
    }

    pub const fn width(&self) -> i32 {
        self.right.saturating_sub(self.left)
    }

    pub const fn height(&self) -> i32 {
        self.bottom.saturating_sub(self.top)
    }

    pub const fn is_empty(&self) -> bool {
        self.left >= self.right || self.top >= self.bottom
    }

    pub const fn contains(&self, x: i32, y: i32) -> bool {
        self.left <= x && x < self.right && self.top <= y && y < self.bottom
    }

    pub const fn offset(&self, x: i32, y: i32) -> Self {
        Self::new(
            self.left.saturating_add(x),
            self.top.saturating_add(y),
            self.right.saturating_add(x),
            self.bottom.saturating_add(y),
        )
    }

    pub fn intersect(&self, other: &Self) -> Self {
        let common = Self::new(
            self.left.max(other.left),
            self.top.max(other.top),
            self.right.min(other.right),
            self.bottom.min(other.bottom),
        );
        match common.is_empty() {
            true => Self::default(),
            false => common,
        }
    }

    /// El menor que contiene a los dos. Uno vacío no cuenta.
    pub fn union(&self, other: &Self) -> Self {
        if self.is_empty() {
            return *other;
        }
        if other.is_empty() {
            return *self;
        }
        Self::new(
            self.left.min(other.left),
            self.top.min(other.top),
            self.right.max(other.right),
            self.bottom.max(other.bottom),
        )
    }
}

/// `MSG` de Windows.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Message {
    pub window: u64,
    pub message: u32,
    pub reserved0: u32,
    pub wparam: u64,
    pub lparam: u64,
    pub time: u32,
    pub x: i32,
    pub y: i32,
    pub reserved1: u32,
}

/// Lo que devuelve `GET_MESSAGE`.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Retrieved {
    pub message: Message,
    pub kind: u32,
    pub reserved: u32,
    /// Con qué contestar, si es `SENT`.
    pub reply: u64,
}

impl Retrieved {
    pub const NONE: u32 = 0;
    /// Para entregar tal cual.
    pub const POSTED: u32 = 1;
    /// Mandado con `SendMessage` por otro hilo, que espera respuesta.
    pub const SENT: u32 = 2;
    /// Del ratón, en coordenadas de pantalla: falta saber sobre qué parte de la
    /// ventana está.
    pub const MOUSE: u32 = 3;
    /// Un aviso para `user32`: `ACTIVATED` o `DEACTIVATED`.
    pub const SYSTEM: u32 = 4;
    /// Ha llegado la respuesta que se esperaba, en `message.lparam`.
    pub const REPLIED: u32 = 5;
    /// Quien debía contestar ya no existe.
    pub const FAILED: u32 = 6;
}

/// Lo que se manda, sin ventana, a un hilo con ganchos de los de todo el sistema. No son
/// mensajes de Windows. Si contesta otra cosa que cero, nadie más lo recibe.
///
/// En las dos mitades de `wparam` van el mensaje y la tecla, o lo que gira la rueda; en las
/// de `lparam`, su código y sus opciones, o dónde está el puntero.
pub const LOW_KEY: u32 = 0x0001_0002;
pub const LOW_MOUSE: u32 = 0x0001_0003;

/// Avisos de `Retrieved::SYSTEM`.
pub const ACTIVATED: u32 = 1;
pub const DEACTIVATED: u32 = 2;
/// La captura del ratón ha terminado sin que el programa la suelte.
pub const CAPTURE_LOST: u32 = 3;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NewWindow {
    pub class: *const u16,
    pub title: *const u16,
    pub class_length: u32,
    pub title_length: u32,
    pub style: u32,
    pub ex_style: u32,
    pub parent: u64,
    pub owner: u64,
    /// Respecto a la zona de dibujo de la madre, o a la pantalla.
    pub frame: Rect,
    /// Zona de dibujo, respecto a la esquina de la ventana.
    pub client: Rect,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct WindowInfo {
    /// En coordenadas de pantalla.
    pub frame: Rect,
    pub client: Rect,
    /// Lo que falta por dibujar, respecto a la zona de dibujo.
    pub update: Rect,
    pub parent: u64,
    pub owner: u64,
    pub process: u32,
    pub thread: u32,
    pub style: u32,
    pub ex_style: u32,
    /// Hay que borrar el fondo antes de dibujar.
    pub erase: u32,
    /// Visible, igual que todas las que la contienen.
    pub visible: u32,
}

/// Cambio de sitio, de tamaño o de orden.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Placement {
    pub frame: Rect,
    pub client: Rect,
    /// La ventana que quedará encima, o `TOP`, `BOTTOM`...
    pub after: u64,
    pub flags: u32,
    pub reserved: u32,
}

impl Placement {
    pub const TOP: u64 = 0;
    pub const BOTTOM: u64 = 1;
    pub const TOPMOST: u64 = u64::MAX;
    pub const NOT_TOPMOST: u64 = u64::MAX - 1;

    pub const BOUNDS: u32 = 1;
    pub const ORDER: u32 = 2;
}

/// Píxeles que pasan de la memoria del programa a la ventana.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Present {
    /// Primer píxel de la ventana entera, no solo de lo que cambia.
    pub pixels: *const u32,
    pub width: u32,
    pub height: u32,
    pub changed: Rect,
}

/// Estado de la entrada visto por un hilo.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct InputState {
    pub focus: u64,
    pub active: u64,
    pub capture: u64,
    pub foreground: u64,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Operaciones de `WINDOW_CONTROL`: `(operación, ventana, a, b, c, d)`.
pub mod operation {
    /// `(*NewWindow, *u64)`
    pub const CREATE: u32 = 0;
    pub const DESTROY: u32 = 1;
    /// `(*WindowInfo)`
    pub const INFO: u32 = 2;
    /// `(style, ex_style)`
    pub const SET_STYLE: u32 = 3;
    /// `(*u16, longitud)`
    pub const SET_TITLE: u32 = 4;
    /// `(*u16, capacidad, *u32 longitud, clase en vez de título)`
    pub const GET_TEXT: u32 = 5;
    /// `(*Placement)`
    pub const PLACE: u32 = 6;
    /// `(*Present)`
    pub const PRESENT: u32 = 7;
    /// `(*Rect o cero, borrar)`
    pub const INVALIDATE: u32 = 8;
    /// `(*Rect o cero)`
    pub const VALIDATE: u32 = 9;
    /// `(*Retrieved, primero, último, WAIT | KEEP...)`
    pub const GET_MESSAGE: u32 = 10;
    /// `(mensaje, wparam, lparam)`
    pub const POST: u32 = 11;
    /// `(hilo, mensaje, wparam, lparam)`
    pub const POST_THREAD: u32 = 12;
    /// `(mensaje, wparam, lparam, *u64 con qué recoger la respuesta)`
    pub const SEND: u32 = 13;
    /// `(respuesta, milisegundos, *Retrieved)`
    pub const AWAIT_REPLY: u32 = 14;
    /// `(respuesta, resultado)`
    pub const REPLY: u32 = 15;
    /// `(identificador, milisegundos, función)`
    pub const SET_TIMER: u32 = 16;
    pub const KILL_TIMER: u32 = 17;
    /// Da el foco del hilo a la ventana.
    pub const SET_FOCUS: u32 = 18;
    /// Pone la ventana en primer plano. `(*u64 la anterior)`
    pub const SET_FOREGROUND: u32 = 19;
    pub const SET_CAPTURE: u32 = 20;
    /// `(*InputState)`
    pub const STATE: u32 = 21;
    /// `(*[u8; 256], el estado de ahora mismo y no el del último mensaje)`
    pub const KEYS: u32 = 22;
    /// `(forma)`
    pub const SET_CURSOR: u32 = 23;
    /// `(x, y)`
    pub const MOVE_CURSOR: u32 = 24;
    /// Ventanas que contiene, de arriba abajo. `(*u64, capacidad, *u32 cuántas)`
    pub const CHILDREN: u32 = 25;
    /// `(x, y, *u64)`
    pub const FROM_POINT: u32 = 26;
    /// Un objeto por el que esperar a que lleguen mensajes. `(*u64)`
    pub const QUEUE: u32 = 27;
    /// Carácter de un mensaje del teclado. `(lparam, *u32)`
    pub const CHARACTER: u32 = 28;
    /// Avisa cuando el ratón salga de la ventana. `(poner o quitar)`
    pub const TRACK: u32 = 29;
    /// `(opacidad, color transparente, LAYER_*)`
    pub const SET_LAYER: u32 = 30;
    /// `(código)`
    pub const QUIT: u32 = 31;
    pub const SET_PARENT: u32 = 32;
    /// `(formato, *u8, longitud)`. Sin formato, lo vacía.
    pub const SET_CLIPBOARD: u32 = 33;
    /// `(formato, *u8, capacidad, *u32 longitud)`
    pub const GET_CLIPBOARD: u32 = 34;
    /// `(*u32, capacidad, *u32 cuántos, *u32 número de cambios)`
    pub const CLIPBOARD_FORMATS: u32 = 35;
    /// Clases de mensajes que esperan. `(*u32)`
    pub const QUEUE_STATUS: u32 = 36;
    /// Píxeles del borde que no se ven, salvo por arriba. `(ancho)`
    pub const SET_MARGIN: u32 = 37;
    /// La ventana es la nueva que ve los cambios del portapapeles.
    /// `(*u64 la que había, cambiarla)`
    pub const CLIPBOARD_VIEWER: u32 = 38;
    /// Entrada de un ratón fingido, como en `mouse_event`. `(opciones, x, y, rueda)`
    pub const MOUSE: u32 = 39;
    /// Un `WM_PAINT` aunque no falte nada por dibujar.
    pub const REPAINT: u32 = 40;
    /// Si el programa de la ventana ha dejado de atenderla. `(*u32)`
    pub const IS_HUNG: u32 = 41;
    /// Una tecla fingida, como en `SendInput`: su código en el teclado o, si no tiene, el
    /// carácter que escribe. `(código, carácter, opciones)`
    pub const KEY: u32 = 42;
    /// La parte de la pantalla que dejan libre las barras. `(*Rect, cambiarla)`
    pub const WORK_AREA: u32 = 43;
    /// Este hilo quiere ver, antes que nadie, el teclado o el ratón de todos.
    /// `(LOW_KEY o LOW_MOUSE, sí o no)`
    pub const LOW_HOOK: u32 = 44;
    /// Un puntero dibujado por el programa, con el color multiplicado por la opacidad.
    /// `(*u32, ancho y alto, columna y fila del punto activo, *movimiento)`, de 32 bits cada
    /// uno. El movimiento, si lo hay, son tres números de 64: cuántas imágenes lleva, dónde
    /// están los pasos y cuántos son. Cada paso es el número de su imagen y sus milisegundos.
    pub const CURSOR_IMAGE: u32 = 45;
    /// La forma de la ventana, respecto a su esquina. `(*Rect, cuántos)`. Con un puntero
    /// nulo vuelve a ser un rectángulo.
    pub const SET_REGION: u32 = 46;
    /// Un atajo para todo el sistema. `(número, teclas que lo acompañan, tecla)`
    pub const ADD_HOT_KEY: u32 = 47;
    /// `(número)`
    pub const REMOVE_HOT_KEY: u32 = 48;

    /// De `GET_MESSAGE`.
    pub const WAIT: u32 = 1;
    /// Dejarlo en la cola.
    pub const KEEP: u32 = 2;
    /// Solo lo mandado por otros hilos.
    pub const ONLY_SENT: u32 = 4;

    /// De `SET_LAYER`.
    pub const LAYER_ALPHA: u32 = 1;
    pub const LAYER_KEY: u32 = 2;
    /// La opacidad va en cada píxel.
    pub const LAYER_PIXELS: u32 = 4;
}

/// Estilos de ventana que entiende el núcleo.
pub mod style {
    pub const VISIBLE: u32 = 0x1000_0000;
    pub const DISABLED: u32 = 0x0800_0000;
    pub const CHILD: u32 = 0x4000_0000;
    pub const MINIMIZED: u32 = 0x2000_0000;

    pub const EX_TOPMOST: u32 = 0x8;
    pub const EX_TRANSPARENT: u32 = 0x20;
    pub const EX_TOOL: u32 = 0x80;
    pub const EX_NO_ACTIVATE: u32 = 0x0800_0000;
}

/// Mensajes que manda el núcleo.
pub mod message {
    pub const PAINT: u32 = 0x000F;
    pub const QUIT: u32 = 0x0012;
    pub const KEY_FIRST: u32 = 0x0100;
    pub const KEY_DOWN: u32 = 0x0100;
    pub const KEY_UP: u32 = 0x0101;
    pub const SYSTEM_KEY_DOWN: u32 = 0x0104;
    pub const SYSTEM_KEY_UP: u32 = 0x0105;
    pub const KEY_LAST: u32 = 0x0109;
    pub const TIMER: u32 = 0x0113;
    pub const HOT_KEY: u32 = 0x0312;
    pub const NC_MOUSE_FIRST: u32 = 0x00A0;
    pub const NC_MOUSE_LAST: u32 = 0x00AD;
    pub const MOUSE_FIRST: u32 = 0x0200;
    pub const MOUSE_MOVE: u32 = 0x0200;
    pub const LEFT_DOWN: u32 = 0x0201;
    pub const LEFT_UP: u32 = 0x0202;
    pub const RIGHT_DOWN: u32 = 0x0204;
    pub const RIGHT_UP: u32 = 0x0205;
    pub const MIDDLE_DOWN: u32 = 0x0207;
    pub const MIDDLE_UP: u32 = 0x0208;
    pub const WHEEL: u32 = 0x020A;
    pub const MOUSE_LAST: u32 = 0x020E;
    pub const MOUSE_LEAVE: u32 = 0x02A3;
}

/// Opciones de una tecla fingida, las de `KEYBDINPUT`.
pub mod pretended {
    pub const EXTENDED: u32 = 1;
    pub const UP: u32 = 2;
    pub const CHARACTER: u32 = 4;
    pub const SCAN: u32 = 8;
}

/// Teclas que acompañan a un atajo, las de `RegisterHotKey`.
pub mod with_key {
    pub const ALT: u32 = 1;
    pub const CONTROL: u32 = 2;
    pub const SHIFT: u32 = 4;
    pub const WINDOWS: u32 = 8;
    pub const ALL: u32 = 15;
    /// No repetirlo mientras siga pulsado.
    pub const NO_REPEAT: u32 = 0x4000;
}

/// Formas del puntero.
pub mod cursor {
    pub const NONE: u32 = 0;
    pub const ARROW: u32 = 1;
    pub const TEXT: u32 = 2;
    pub const WAIT: u32 = 3;
    pub const CROSS: u32 = 4;
    pub const HAND: u32 = 5;
    pub const SIZE_NS: u32 = 6;
    pub const SIZE_WE: u32 = 7;
    pub const SIZE_NWSE: u32 = 8;
    pub const SIZE_NESW: u32 = 9;
    pub const SIZE_ALL: u32 = 10;
    pub const NO: u32 = 11;
    pub const LAST: u32 = NO;
}
