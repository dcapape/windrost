//! `TaskDialog`: una pregunta con su título, su explicación y los botones que quiera el
//! programa. También puede llevar una barra de progreso y detalles que se pliegan, y el
//! programa puede cambiarle los textos o ponerle otra página sin cerrarlo.

use crate::base::{
    Header, nm, place_in, redraw, redraw_part, send, set_style, set_window_text, style_of, wide,
};
use crate::draw::{
    self, Direction, chevron, fill, font_or_default, format, line_height, measure, measuring,
};
use crate::native::*;
use crate::{Bool, FALSE, TRUE, symbol};
use alloc::vec::Vec;
use core::ptr::null;

const S_OK: i32 = 0;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
const E_FAIL: i32 = 0x8000_4005_u32 as i32;

#[link(name = "user32")]
unsafe extern "system" {
    fn DialogBoxIndirectParamW(
        instance: u64,
        template: *const u16,
        owner: u64,
        procedure: Procedure,
        parameter: u64,
    ) -> i64;
    fn EndDialog(dialog: u64, result: i64) -> i32;
    fn EnableWindow(window: u64, enable: i32) -> i32;
    fn AdjustWindowRectEx(area: *mut Rect, style: u32, menu: i32, ex_style: u32) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn SetBkColor(context: u64, color: u32) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleFileNameW(module: u64, target: *mut u16, size: u32) -> u32;
}

/// Opciones.
mod tdf {
    pub const LINKS: u32 = 0x1;
    pub const MAIN_ICON: u32 = 0x2;
    pub const FOOTER_ICON: u32 = 0x4;
    pub const CAN_CANCEL: u32 = 0x8;
    pub const COMMAND_LINKS: u32 = 0x10 | 0x20;
    pub const DETAILS_BELOW: u32 = 0x40;
    pub const EXPANDED: u32 = 0x80;
    pub const CHECKED: u32 = 0x100;
    pub const PROGRESS: u32 = 0x200;
    pub const MARQUEE: u32 = 0x400;
    pub const TIMER: u32 = 0x800;
    pub const NO_RADIO: u32 = 0x4000;
}

/// Avisos al programa.
mod notice {
    pub const CREATED: u32 = 0;
    pub const NAVIGATED: u32 = 1;
    pub const BUTTON: u32 = 2;
    pub const LINK: u32 = 3;
    pub const TIMER: u32 = 4;
    pub const DESTROYED: u32 = 5;
    pub const RADIO: u32 = 6;
    pub const CONSTRUCTED: u32 = 7;
    pub const VERIFICATION: u32 = 8;
    pub const HELP: u32 = 9;
    pub const DETAILS: u32 = 10;
}

/// Mensajes que puede mandarle el programa.
mod tdm {
    pub const NAVIGATE: u32 = 0x465;
    pub const CLICK_BUTTON: u32 = 0x466;
    pub const SET_KIND: u32 = 0x467;
    pub const SET_STATE: u32 = 0x468;
    pub const SET_RANGE: u32 = 0x469;
    pub const SET_POSITION: u32 = 0x46A;
    pub const SET_MARQUEE: u32 = 0x46B;
    pub const SET_TEXT: u32 = 0x46C;
    pub const CLICK_RADIO: u32 = 0x46E;
    pub const ENABLE_BUTTON: u32 = 0x46F;
    pub const ENABLE_RADIO: u32 = 0x470;
    pub const CLICK_VERIFICATION: u32 = 0x471;
    pub const UPDATE_TEXT: u32 = 0x472;
    pub const SET_SHIELD: u32 = 0x473;
    pub const UPDATE_ICON: u32 = 0x474;
}

/// Mensajes de la barra de progreso.
mod pbm {
    pub const SET_POSITION: u32 = 0x402;
    pub const SET_RANGE: u32 = 0x406;
    pub const SET_MARQUEE: u32 = 0x40A;
    pub const SET_STATE: u32 = 0x410;
    /// `PBS_MARQUEE`.
    pub const MARQUEE_STYLE: u32 = 8;
}

const CANCEL: i32 = 2;

/// Los botones de siempre, en el orden en que se ponen.
const COMMON: [(u32, i32, &str); 6] = [
    (0x1, 1, "Aceptar"),
    (0x2, 6, "&Sí"),
    (0x4, 7, "&No"),
    (0x10, 4, "&Reintentar"),
    (0x8, CANCEL, "Cancelar"),
    (0x20, 8, "&Cerrar"),
];

type Callback = unsafe extern "system" fn(u64, u32, u64, u64, u64) -> i32;

/// `TASKDIALOG_BUTTON`.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Choice {
    id: i32,
    text: *const u16,
}

/// `TASKDIALOGCONFIG`.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Config {
    size: u32,
    owner: u64,
    instance: u64,
    flags: u32,
    common: u32,
    title: *const u16,
    icon: u64,
    instruction: *const u16,
    content: *const u16,
    button_count: u32,
    buttons: *const Choice,
    default_button: i32,
    radio_count: u32,
    radios: *const Choice,
    default_radio: i32,
    verification: *const u16,
    expanded: *const u16,
    collapse_label: *const u16,
    expand_label: *const u16,
    footer_icon: u64,
    footer: *const u16,
    callback: Option<Callback>,
    data: u64,
    width: u32,
}

const _: () = assert!(size_of::<Config>() == 160);

/// Un texto, que puede ser el número de uno de los recursos del programa.
unsafe fn read(instance: u64, text: *const u16) -> Vec<u16> {
    if text.is_null() {
        return Vec::new();
    }
    if text.addr() > 0xFFFF {
        // SAFETY: lo garantiza quien llama.
        return unsafe { crate::base::read_text(text as u64, false) };
    }
    let mut found = alloc::vec![0; 1024];
    let size = found.len() as i32;
    // SAFETY: el tamaño es el que hay.
    let count = unsafe { LoadStringW(instance, text.addr() as u32, found.as_mut_ptr(), size) };
    found.truncate(count.max(0) as usize);
    found
}

unsafe fn read_choices(
    instance: u64,
    list: *const Choice,
    count: u32,
) -> impl Iterator<Item = (i32, Vec<u16>)> {
    let count = if list.is_null() { 0 } else { count as usize };
    (0..count).map(move |at| {
        // SAFETY: lo garantiza quien llama.
        unsafe {
            let choice = list.add(at).read_unaligned();
            (choice.id, read(instance, choice.text))
        }
    })
}

enum Symbol {
    None,
    Icon(u64),
    Drawn(u32),
}

impl Symbol {
    unsafe fn new(config: &Config, icon: u64) -> Self {
        const SHIELD: u64 = 0xFFFC;
        match icon {
            0 => Self::None,
            _ if config.flags & tdf::MAIN_ICON != 0 => Self::Icon(icon),
            0xFFFF | 32515 => Self::Drawn(symbol::WARNING),
            0xFFFE | 32513 => Self::Drawn(symbol::WRONG),
            0xFFFD | 32516 => Self::Drawn(symbol::NOTE),
            32514 => Self::Drawn(symbol::QUESTION),
            // SAFETY: es uno del sistema.
            SHIELD => Self::Icon(unsafe { LoadIconW(0, 32518) }),
            // SAFETY: lo garantiza quien llama.
            name => match unsafe { LoadIconW(config.instance, name) } {
                0 => Self::None,
                icon => Self::Icon(icon),
            },
        }
    }

    fn draw(&self, context: u64, at: Point) {
        const NORMAL: u32 = 3;
        let size = symbol::SIZE;
        match *self {
            Self::None => {}
            // SAFETY: es un identificador; si no vale, se rechaza.
            Self::Icon(icon) => unsafe {
                DrawIconEx(context, at.x, at.y, icon, size, size, 0, 0, NORMAL);
            },
            Self::Drawn(kind) => {
                let symbol = symbol::symbol(kind);
                for (row, half) in symbol.halves.into_iter().enumerate() {
                    let left = at.x + size / 2 - half;
                    let line = Rect::sized(left, at.y + row as i32, 2 * half, 1);
                    fill(context, &line, symbol.color);
                }
                let area = Rect::sized(at.x, at.y + symbol.sign_top, size, size);
                let options = format::CENTER | format::LINE;
                draw::text(context, &[symbol.sign], &area, options, symbol.sign_color);
            }
        }
    }
}

/// El icono pequeño del pie.
unsafe fn small_icon(config: &Config, icon: u64) -> u64 {
    const FIRST: u64 = 0xFFFC;
    /// El escudo, la nota, el error y el aviso, como iconos del sistema.
    const SYSTEM: [u64; 4] = [32518, 32516, 32513, 32515];
    match icon {
        0 => 0,
        _ if config.flags & tdf::FOOTER_ICON != 0 => icon,
        // SAFETY: lo garantiza quien llama.
        _ => unsafe {
            match icon
                .checked_sub(FIRST)
                .and_then(|at| SYSTEM.get(at as usize))
            {
                Some(&name) => LoadIconW(0, name),
                None => LoadIconW(config.instance, icon),
            }
        },
    }
}

/// Un texto del programa y su sitio. Vacío o plegado no ocupa nada.
#[derive(Default)]
struct Slot {
    text: Vec<u16>,
    area: Rect,
    /// Con enlaces es un control; sin ellos, se dibuja.
    link: u64,
    is_title: bool,
    is_hidden: bool,
}

/// Los textos, con los números que usa el programa.
const CONTENT: usize = 0;
const DETAILS: usize = 1;
const FOOTER: usize = 2;
const INSTRUCTION: usize = 3;
const ELEMENTS: usize = 4;

struct Dialog {
    config: Config,
    symbol: Symbol,
    symbol_at: Point,
    title_font: u64,
    white: u64,
    slots: [Slot; ELEMENTS],
    footer_icon: u64,
    /// Hasta dónde llega lo blanco. Debajo van los botones.
    body: i32,
    buttons: Vec<(i32, u64)>,
    radios: Vec<(i32, u64)>,
    verification: u64,
    /// El botón que pliega los detalles, y sus dos nombres: con ellos a la vista y sin ellos.
    toggle: u64,
    toggle_names: [Vec<u16>; 2],
    progress: u64,
    range: (i32, i32),
    position: i32,
    started: u32,
    /// Lo elegido.
    button: i32,
    radio: i32,
    is_checked: bool,
}

const MARGIN: i32 = 12;
const GAP: i32 = 8;
const BUTTON_HEIGHT: i32 = 26;
const TITLE_COLOR: u32 = 0x99_3300;

/// Partido en líneas y con los `&` tal cual.
const WRAPPED: u32 = format::WRAP | format::NO_PREFIX;

/// Lo que ocupa un texto partido en líneas de ese ancho.
fn wrapped_size(font: u64, text: &[u16], width: i32) -> Point {
    let mut area = Rect::new(0, 0, width, 0);
    measuring(font, |context| {
        let count = text.len() as i32;
        // SAFETY: la longitud es la del texto.
        unsafe {
            DrawTextW(
                context,
                text.as_ptr(),
                count,
                &mut area,
                WRAPPED | format::MEASURE,
            )
        }
    });
    Point {
        x: area.width(),
        y: area.height(),
    }
}

impl Slot {
    /// Lo que debería medir.
    fn height(&self, title_font: u64) -> i32 {
        const IDEAL_SIZE: u32 = 0x701;
        if self.text.is_empty() || self.is_hidden {
            return 0;
        }
        let width = self.area.width();
        if self.link != 0 {
            let mut size = Point::default();
            send(self.link, IDEAL_SIZE, width as u64, &raw mut size as u64);
            return size.y;
        }
        let font = if self.is_title { title_font } else { 0 };
        wrapped_size(font, &self.text, width).y
    }

    fn set_height(&mut self, height: i32) {
        self.area.bottom = self.area.top + height;
        if self.link != 0 {
            crate::base::place(self.link, &self.area);
            // SAFETY: es un control de aquí.
            unsafe { ShowWindow(self.link, if height > 0 { 5 } else { 0 }) };
        }
    }

    /// Con lo que lo separa de lo siguiente.
    fn taken(&self) -> i32 {
        match self.area.height() {
            0 => 0,
            height => height + MARGIN,
        }
    }
}

/// Cambia el alto de un texto, y mueve lo que tenga debajo.
fn set_height(window: u64, element: usize, height: i32) {
    let Some(found) = dialog(window) else {
        return;
    };
    let slot = &mut found.slots[element];
    let end = slot.area.top + slot.taken();
    let before = slot.taken();
    slot.set_height(height);
    let shift = slot.taken() - before;
    if shift == 0 {
        return;
    }
    // Los demás textos, por su orden: los vacíos están en el mismo sitio que el siguiente.
    let is_below = found.config.flags & tdf::DETAILS_BELOW != 0;
    let order = match is_below {
        true => [INSTRUCTION, CONTENT, FOOTER, DETAILS],
        false => [INSTRUCTION, CONTENT, DETAILS, FOOTER],
    };
    let after = order.iter().skip_while(|&&other| other != element).skip(1);
    for &other in after {
        let slot = &mut found.slots[other];
        slot.area.top += shift;
        slot.area.bottom += shift;
        if slot.link != 0 {
            crate::base::place(slot.link, &slot.area);
        }
    }
    let controls = found.buttons.iter().chain(&found.radios).map(|c| c.1);
    let others = [found.verification, found.toggle, found.progress];
    for control in controls.chain(others).filter(|&control| control != 0) {
        let mut area = place_in(control, window);
        if area.top >= end {
            area.top += shift;
            area.bottom += shift;
            crate::base::place(control, &area);
        }
    }
    if found.body >= end {
        found.body += shift;
    }
    let area = place_in(window, 0);
    let flags = swp::NO_ORDER | swp::NO_ACTIVATE | swp::NO_MOVE;
    // SAFETY: no lleva punteros.
    unsafe {
        SetWindowPos(window, 0, 0, 0, area.width(), area.height() + shift, flags);
    }
    redraw(window);
}

/// Cambia uno de los textos. Si no cabe, el diálogo crece solo si se quiere.
unsafe fn set_text(window: u64, element: usize, text: u64, can_grow: bool) {
    let Some(found) = dialog(window).filter(|_| element < ELEMENTS) else {
        return;
    };
    // SAFETY: lo garantiza quien llama.
    let text = unsafe { read(found.config.instance, text as *const u16) };
    let title_font = found.title_font;
    let slot = &mut found.slots[element];
    slot.text = text;
    if slot.link != 0 {
        set_window_text(slot.link, &slot.text);
    }
    let (now, wanted) = (slot.area.height(), slot.height(title_font));
    if can_grow && wanted > now {
        set_height(window, element, wanted);
    }
    if let Some(found) = dialog(window) {
        redraw_part(window, &found.slots[element].area);
    }
}

/// Pliega o despliega los detalles.
fn toggle(window: u64) {
    let Some(found) = dialog(window) else {
        return;
    };
    let title_font = found.title_font;
    let slot = &mut found.slots[DETAILS];
    slot.is_hidden = !slot.is_hidden;
    let is_hidden = slot.is_hidden;
    let height = slot.height(title_font);
    set_window_text(found.toggle, &found.toggle_names[is_hidden as usize]);
    set_height(window, DETAILS, height);
    tell(window, notice::DETAILS, !is_hidden as u64, 0);
}

/// `TDM_NAVIGATE_PAGE`: el mismo cuadro con otro contenido.
unsafe fn navigate(window: u64, config: *const Config) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if config.is_null() || config.cast::<u32>().read_unaligned() != size_of::<Config>() as u32 {
            return E_INVALIDARG;
        }
        let config = config.read_unaligned();
        let Some(found) = dialog(window) else {
            return E_FAIL;
        };
        let controls = found.buttons.iter().chain(&found.radios).map(|c| c.1);
        let links = found.slots.iter().map(|slot| slot.link);
        let others = [found.verification, found.toggle, found.progress];
        let all: Vec<u64> = controls.chain(links).chain(others).collect();
        // El foco se queda en la ventana: lo tenía uno de los que se van.
        SetFocus(window);
        found.buttons.clear();
        for control in all.into_iter().filter(|&control| control != 0) {
            DestroyWindow(control);
        }
        KillTimer(window, 1);
        let old = core::mem::replace(found, Dialog::new(config));
        old.free();
        set_window_text(window, &title(&config));
        open(window);
        tell(window, notice::CONSTRUCTED, 0, 0);
        tell(window, notice::NAVIGATED, 0, 0);
        redraw(window);
    }
    S_OK
}

/// Coloca el contenido y empieza a contar el tiempo, si el programa lo quiere.
unsafe fn open(window: u64) {
    const EVERY: u32 = 200;
    let Some(dialog) = dialog(window) else {
        return;
    };
    // SAFETY: lo garantiza quien llama.
    unsafe {
        start(window, dialog);
        if dialog.config.flags & tdf::TIMER != 0 {
            dialog.started = GetTickCount();
            SetTimer(window, 1, EVERY, 0);
        }
    }
}

fn dialog<'a>(window: u64) -> Option<&'a mut Dialog> {
    // SAFETY: lo pone `start`, y dura lo que el diálogo. Una ventana es de un solo hilo.
    unsafe { (GetWindowLongPtrW(window, USER) as *mut Dialog).as_mut() }
}

const USER: i32 = 16;

/// Avisa al programa. Al volver puede haber cambiado algo del diálogo.
fn tell(window: u64, what: u32, w: u64, l: u64) -> i32 {
    let Some((callback, data)) =
        dialog(window).and_then(|dialog| Some((dialog.config.callback?, dialog.config.data)))
    else {
        return S_OK;
    };
    // SAFETY: es la función que ha dado el programa para esto.
    unsafe { callback(window, what, w, l, data) }
}

pub struct Child {
    pub class: &'static str,
    pub style: u32,
    pub id: u64,
    pub area: Rect,
}

pub fn create(parent: u64, text: &[u16], child: Child) -> u64 {
    let class = wide(child.class);
    let text: Vec<u16> = text.iter().copied().chain([0]).collect();
    let area = child.area;
    // SAFETY: los textos acaban en nulo y duran lo que la llamada.
    unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            text.as_ptr(),
            ws::CHILD | ws::VISIBLE | child.style,
            area.left,
            area.top,
            area.width(),
            area.height(),
            parent,
            child.id,
            0,
            0,
        )
    }
}

const TAB_STOP: u32 = 0x1_0000;
const GROUP: u32 = 0x2_0000;
/// Números para los controles que no son botones: los del programa podrían coincidir.
const OTHER_ID: u64 = 0xF000;
const SMALL_ICON: i32 = 16;
const SET_CHECK: u32 = 0xF1;
const GET_CHECK: u32 = 0xF0;

/// Pone cada cosa en su sitio y le da al diálogo el tamaño que haga falta.
unsafe fn start(window: u64, dialog: &mut Dialog) {
    const RADIO: u32 = 9;
    const CHECK: u32 = 3;
    const DEFAULT: u32 = 1;
    const MULTIPLE_LINES: u32 = 0x2000;
    const SET_DEFAULT: u32 = 0x401;
    const NARROWEST: i32 = 360;
    const WIDEST: i32 = 560;
    let config = dialog.config;
    let instance = config.instance;
    let text = |text| unsafe { read(instance, text) };
    let has_links = config.flags & tdf::LINKS != 0;

    let mut buttons: Vec<_> =
        unsafe { read_choices(instance, config.buttons, config.button_count) }.collect();
    let is_list = config.flags & tdf::COMMAND_LINKS != 0 && !buttons.is_empty();
    let own = if is_list { buttons.len() } else { 0 };
    for (flag, id, label) in COMMON {
        if config.common & flag != 0 {
            buttons.push((id, label.encode_utf16().collect()));
        }
    }
    if buttons.is_empty() {
        buttons.push((1, "Aceptar".encode_utf16().collect()));
    }
    let width_of = |label: &[u16]| {
        let label = draw::without_prefix(label);
        (measuring(0, |context| measure(context, &label).x) + 24).max(88)
    };
    let row: i32 = buttons[own..].iter().map(|b| width_of(&b.1) + GAP).sum();
    let details = text(config.expanded);
    if !details.is_empty() {
        let names = [
            (config.collapse_label, "Ocultar detalles"),
            (config.expand_label, "Ver detalles"),
        ];
        dialog.toggle_names = names.map(|(own, usual)| match text(own) {
            own if own.is_empty() => usual.encode_utf16().collect(),
            own => own,
        });
        // Con uno solo de los dos, vale para ambos.
        for (at, own) in [config.expand_label, config.collapse_label]
            .into_iter()
            .enumerate()
        {
            let missing = [config.collapse_label, config.expand_label][at];
            if missing.is_null() && !own.is_null() {
                dialog.toggle_names[at] = text(own);
            }
        }
    }
    let toggle_width = match details.is_empty() {
        true => 0,
        false => {
            dialog
                .toggle_names
                .iter()
                .map(|name| width_of(name))
                .max()
                .unwrap_or(0)
                + GAP
        }
    };

    // El ancho: el que pida el texto, sin pasarse, o el que pida el programa.
    let left = match dialog.symbol {
        Symbol::None => MARGIN,
        _ => MARGIN + symbol::SIZE + MARGIN,
    };
    let instruction = text(config.instruction);
    let content = text(config.content);
    let title_font = dialog.title_font;
    let widest = wrapped_size(title_font, &instruction, WIDEST)
        .x
        .max(wrapped_size(0, &content, WIDEST).x)
        .max(wrapped_size(0, &details, WIDEST).x);
    let width = match config.width {
        0 => (left + widest + MARGIN).clamp(NARROWEST, WIDEST),
        // En las unidades de los diálogos: cuatro son una letra.
        units => units as i32 * draw::average_width(0) / 4,
    }
    .max(row + toggle_width + 2 * MARGIN - GAP);
    let inner = width - left - MARGIN;

    let mut y = MARGIN;
    dialog.symbol_at = Point { x: MARGIN, y };
    let place = |dialog: &mut Dialog, y: &mut i32, element: usize, text: Vec<u16>, left: i32| {
        let is_title = element == INSTRUCTION;
        let slot = &mut dialog.slots[element];
        slot.is_title = is_title;
        if has_links && !is_title && element != FOOTER {
            let area = Rect::sized(left, *y, width - left - MARGIN, 1);
            slot.link = create(
                window,
                &text,
                Child {
                    class: "SysLink",
                    style: TAB_STOP,
                    id: OTHER_ID,
                    area,
                },
            );
        }
        slot.text = text;
        slot.area = Rect::sized(left, *y, width - left - MARGIN, 0);
        let height = slot.height(title_font);
        slot.set_height(height);
        *y += slot.taken();
    };
    let is_below = config.flags & tdf::DETAILS_BELOW != 0;
    dialog.slots[DETAILS].is_hidden = config.flags & tdf::EXPANDED == 0;
    place(dialog, &mut y, INSTRUCTION, instruction, left);
    place(dialog, &mut y, CONTENT, content, left);
    if !is_below {
        place(dialog, &mut y, DETAILS, details.clone(), left);
    }
    if config.flags & (tdf::PROGRESS | tdf::MARQUEE) != 0 {
        const HEIGHT: i32 = 15;
        let is_marquee = config.flags & tdf::MARQUEE != 0;
        dialog.progress = create(
            window,
            &[],
            Child {
                class: "msctls_progress32",
                style: if is_marquee { pbm::MARQUEE_STYLE } else { 0 },
                id: OTHER_ID,
                area: Rect::sized(left, y, inner, HEIGHT),
            },
        );
        y += HEIGHT + MARGIN;
    }

    let line = line_height(0) + 6;
    let radios: Vec<_> =
        unsafe { read_choices(instance, config.radios, config.radio_count) }.collect();
    for (at, (id, label)) in radios.iter().enumerate() {
        let first = if at == 0 { GROUP | TAB_STOP } else { 0 };
        let radio = create(
            window,
            label,
            Child {
                class: "Button",
                style: RADIO | first,
                id: OTHER_ID,
                area: Rect::sized(left, y, inner, line),
            },
        );
        dialog.radios.push((*id, radio));
        y += line;
    }
    if !radios.is_empty() {
        y += MARGIN;
        let wanted = radios.iter().find(|radio| radio.0 == config.default_radio);
        if config.flags & tdf::NO_RADIO == 0 {
            dialog.radio = wanted.unwrap_or(&radios[0]).0;
        }
        for (id, radio) in &dialog.radios {
            send(*radio, SET_CHECK, (*id == dialog.radio) as u64, 0);
        }
    }

    // Los que ocupan todo el ancho, uno debajo de otro.
    let mut group = GROUP;
    let mut add_button = |dialog: &mut Dialog, id: i32, label: &[u16], area, style| {
        let button = create(
            window,
            label,
            Child {
                class: "Button",
                style: TAB_STOP | style | core::mem::take(&mut group),
                id: id as u64,
                area,
            },
        );
        dialog.buttons.push((id, button));
    };
    for (id, label) in &buttons[..own] {
        let height = wrapped_size(0, label, inner - GAP).y + 2 * GAP;
        let area = Rect::sized(left, y, inner, height);
        add_button(dialog, *id, label, area, MULTIPLE_LINES);
        y += height + GAP;
    }
    if y < MARGIN + symbol::SIZE + MARGIN && !matches!(dialog.symbol, Symbol::None) {
        y = MARGIN + symbol::SIZE + MARGIN;
    }
    dialog.body = y;

    let verification = text(config.verification);
    if buttons.len() > own {
        y += MARGIN;
        let mut x = width - MARGIN + GAP - row;
        for (id, label) in &buttons[own..] {
            let wide = width_of(label);
            add_button(
                dialog,
                *id,
                label,
                Rect::sized(x, y, wide, BUTTON_HEIGHT),
                0,
            );
            x += wide + GAP;
        }
        y += BUTTON_HEIGHT;
    }
    if !details.is_empty() {
        const OWNER_DRAWN: u32 = 0xB;
        // En la fila de los botones, si la hay.
        let top = match buttons.len() > own {
            true => y - BUTTON_HEIGHT,
            false => {
                y += MARGIN + BUTTON_HEIGHT;
                y - BUTTON_HEIGHT
            }
        };
        dialog.toggle = create(
            window,
            &dialog.toggle_names[dialog.slots[DETAILS].is_hidden as usize],
            Child {
                class: "Button",
                style: OWNER_DRAWN | TAB_STOP,
                id: OTHER_ID,
                area: Rect::sized(MARGIN, top, toggle_width - GAP, BUTTON_HEIGHT),
            },
        );
    }
    if !verification.is_empty() {
        y += GAP;
        dialog.verification = create(
            window,
            &verification,
            Child {
                class: "Button",
                style: CHECK | TAB_STOP | GROUP,
                id: OTHER_ID,
                area: Rect::sized(MARGIN, y, width - 2 * MARGIN, line),
            },
        );
        send(dialog.verification, SET_CHECK, dialog.is_checked as u64, 0);
        y += line;
    }
    // Van sobre lo gris, y a lo ancho.
    let footer = text(config.footer);
    let footer_left = match dialog.footer_icon {
        0 => MARGIN,
        _ => MARGIN + SMALL_ICON + GAP,
    };
    let start = y;
    y += GAP;
    place(dialog, &mut y, FOOTER, footer, footer_left);
    if is_below {
        place(dialog, &mut y, DETAILS, details, MARGIN);
    }
    y -= if y == start + GAP { GAP } else { MARGIN };
    if y > dialog.body {
        y += MARGIN;
    }
    resize(window, config.owner, width, y);

    let default = dialog
        .buttons
        .iter()
        .find(|button| button.0 == config.default_button)
        .unwrap_or(&dialog.buttons[0]);
    const SET_STYLE: u32 = 0xF4;
    let kept = if default.0 != 0 && is_list && buttons[..own].iter().any(|b| b.0 == default.0) {
        MULTIPLE_LINES
    } else {
        0
    };
    send(default.1, SET_STYLE, (DEFAULT | kept) as u64, 1);
    send(window, SET_DEFAULT, default.0 as u64, 0);
    // SAFETY: es un control de este diálogo.
    unsafe { SetFocus(default.1) };
}

/// Le da el tamaño de dentro y lo centra en su dueña, o en la pantalla.
pub fn resize(window: u64, owner: u64, width: i32, height: i32) {
    const STYLE: i32 = -16;
    const EX_STYLE: i32 = -20;
    const NEAREST: u32 = 2;
    let mut frame = Rect::new(0, 0, width, height);
    let mut around = Rect::default();
    let mut monitor = Monitor {
        size: size_of::<Monitor>() as u32,
        ..Default::default()
    };
    // SAFETY: los punteros son de aquí.
    unsafe {
        let style = GetWindowLongPtrW(window, STYLE) as u32;
        let ex_style = GetWindowLongPtrW(window, EX_STYLE) as u32;
        AdjustWindowRectEx(&mut frame, style, FALSE, ex_style);
        if owner != 0 {
            GetWindowRect(owner, &mut around);
        }
        let corner = Point {
            x: around.left,
            y: around.top,
        };
        GetMonitorInfoW(MonitorFromPoint(corner, NEAREST), &mut monitor);
        let screen = monitor.work;
        if around.is_empty() {
            around = screen;
        }
        let (width, height) = (frame.width(), frame.height());
        let middle = |from: i32, to: i32, size: i32, first: i32, last: i32| {
            ((from + to - size) / 2).min(last - size).max(first)
        };
        let x = middle(around.left, around.right, width, screen.left, screen.right);
        let y = middle(around.top, around.bottom, height, screen.top, screen.bottom);
        let flags = swp::NO_ORDER | swp::NO_ACTIVATE;
        SetWindowPos(window, 0, x, y, width, height, flags);
    }
}

fn paint(window: u64) {
    let Some(dialog) = dialog(window) else {
        return;
    };
    draw::paint(window, 0, 0, |context, area, _| {
        let body = Rect::new(0, 0, area.right, dialog.body);
        fill(context, &body, draw::theme::WINDOW);
        fill(
            context,
            &Rect::new(0, dialog.body, area.right, area.bottom),
            draw::theme::FACE,
        );
        dialog.symbol.draw(context, dialog.symbol_at);
        let drawn = dialog.slots.iter().filter(|slot| slot.link == 0);
        for slot in drawn.filter(|slot| !slot.area.is_empty()) {
            let (font, color) = match slot.is_title {
                true => (dialog.title_font, TITLE_COLOR),
                false => (0, draw::theme::TEXT),
            };
            // SAFETY: la letra dura lo que el diálogo.
            let old = unsafe { SelectObject(context, font_or_default(font)) };
            draw::text(context, &slot.text, &slot.area, WRAPPED, color);
            // SAFETY: es la que había.
            unsafe { SelectObject(context, old) };
        }
        let footer = &dialog.slots[FOOTER].area;
        if dialog.footer_icon != 0 && !footer.is_empty() {
            const NORMAL: u32 = 3;
            let icon = dialog.footer_icon;
            // SAFETY: es un identificador; si no vale, se rechaza.
            unsafe {
                DrawIconEx(
                    context, MARGIN, footer.top, icon, SMALL_ICON, SMALL_ICON, 0, 0, NORMAL,
                );
            }
        }
    });
}

/// El botón de los detalles: una flecha y su nombre.
fn paint_toggle(drawn: &crate::status::DrawItem) {
    const SELECTED: u32 = 1;
    const FOCUS: u32 = 0x10;
    let area = drawn.area;
    let back = match drawn.state & SELECTED {
        0 => draw::theme::FACE,
        _ => draw::theme::PRESSED,
    };
    fill(drawn.context, &area, back);
    let is_hidden = dialog(crate::base::parent_of(drawn.window))
        .is_some_and(|dialog| dialog.slots[DETAILS].is_hidden);
    let direction = match is_hidden {
        true => Direction::Down,
        false => Direction::Up,
    };
    let arrow = Rect::sized(area.left + 2, area.top, 16, area.height());
    chevron(drawn.context, &arrow, direction, 4, draw::theme::ARROW);
    let name = Rect {
        left: arrow.right + 2,
        ..area
    };
    let label = crate::base::window_text(drawn.window);
    let options = format::MIDDLE | format::ONE_LINE;
    // SAFETY: el fondo no se borra detrás de las letras.
    unsafe { SetBkMode(drawn.context, 1) };
    draw::text(drawn.context, &label, &name, options, draw::theme::TEXT);
    if drawn.state & FOCUS != 0 {
        draw::focus(drawn.context, &area);
    }
}

/// Un botón, si el programa no lo impide, cierra el diálogo.
fn choose(window: u64, id: i32) {
    let Some(found) = dialog(window) else {
        return;
    };
    let is_offered = found.buttons.iter().any(|button| button.0 == id);
    if !is_offered && !(id == CANCEL && found.config.flags & tdf::CAN_CANCEL != 0) {
        return;
    }
    if tell(window, notice::BUTTON, id as u64, 0) != S_OK {
        return;
    }
    if let Some(found) = dialog(window) {
        found.button = id;
        // SAFETY: es este diálogo.
        unsafe { EndDialog(window, 1) };
    }
}

fn command(window: u64, id: i32, code: u16, control: u64) {
    let Some(found) = dialog(window) else {
        return;
    };
    if control != 0 && control == found.toggle {
        // También avisa cada vez que recibe el teclado.
        if code == 0 {
            toggle(window);
        }
    } else if control != 0 && control == found.verification {
        found.is_checked = send(control, GET_CHECK, 0, 0) != 0;
        tell(window, notice::VERIFICATION, found.is_checked as u64, 0);
    } else if let Some(radio) = found.radios.iter().find(|r| r.1 == control && control != 0) {
        // También avisa cada vez que recibe el teclado.
        if found.radio != radio.0 && send(control, GET_CHECK, 0, 0) != 0 {
            found.radio = radio.0;
            tell(window, notice::RADIO, radio.0 as u64, 0);
        }
    } else {
        // El número del mensaje solo tiene 16 bits.
        let button = found
            .buttons
            .iter()
            .find(|b| b.1 == control && control != 0);
        let id = button.map_or(id, |button| button.0);
        choose(window, id);
    }
}

fn control_of(list: &[(i32, u64)], id: u64) -> Option<u64> {
    let found = list.iter().find(|control| control.0 == id as i32);
    found.map(|control| control.1)
}

unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    const INIT_DIALOG: u32 = 0x110;
    const CLICK: u32 = 0xF5;
    const HELP: u32 = 0x53;
    match message {
        INIT_DIALOG => {
            // SAFETY: es el que se le pasa al crearlo, que dura más que él.
            unsafe {
                SetWindowLongPtrW(window, USER, l as i64);
                open(window);
            }
            tell(window, notice::CONSTRUCTED, 0, 0);
            tell(window, notice::CREATED, 0, 0);
            // El teclado ya está donde tiene que estar.
            return 0;
        }
        wm::PAINT => paint(window),
        wm::ERASE_BACKGROUND => {}
        wm::CONTROL_COLOR_STATIC => {
            let Some(dialog) = dialog(window) else {
                return 0;
            };
            if l == dialog.verification {
                return 0;
            }
            // SAFETY: el pincel dura lo que el diálogo.
            unsafe { SetBkColor(w, draw::theme::WINDOW) };
            return dialog.white;
        }
        wm::COMMAND => command(window, w as u16 as i32, (w >> 16) as u16, l),
        wm::NOTIFY => {
            // SAFETY: todos los avisos empiezan así.
            let code = unsafe { (*(l as *const Header)).code };
            if !matches!(code, nm::CLICK | nm::RETURN) {
                return 0;
            }
            // Detrás van cuatro números y el nombre del enlace, de 48 letras.
            const ADDRESS: u64 = size_of::<Header>() as u64 + 16 + 96;
            tell(window, notice::LINK, 0, l + ADDRESS);
        }
        wm::TIMER => {
            let Some(started) = dialog(window).map(|dialog| dialog.started) else {
                return 0;
            };
            // SAFETY: no tiene requisitos.
            let now = unsafe { GetTickCount() };
            let elapsed = now.wrapping_sub(started);
            // Puede pedir que se empiece a contar otra vez.
            if tell(window, notice::TIMER, elapsed as u64, 0) != S_OK
                && let Some(dialog) = dialog(window)
            {
                dialog.started = now;
            }
        }
        wm::DESTROY => {
            tell(window, notice::DESTROYED, 0, 0);
            // SAFETY: a partir de aquí ya no se usa.
            unsafe { SetWindowLongPtrW(window, USER, 0) };
            return 0;
        }
        wm::DRAW_ITEM => {
            // SAFETY: es lo que manda el botón de los detalles.
            paint_toggle(unsafe { &*(l as *const crate::status::DrawItem) });
        }
        HELP => {
            tell(window, notice::HELP, 0, 0);
        }
        tdm::CLICK_BUTTON => choose(window, w as i32),
        // SAFETY: es una `TASKDIALOGCONFIG` del programa.
        tdm::NAVIGATE => return answer(window, unsafe { navigate(window, l as *const Config) }),
        tdm::SET_TEXT | tdm::UPDATE_TEXT => {
            // SAFETY: es un texto del programa.
            unsafe { set_text(window, w as usize, l, message == tdm::SET_TEXT) };
        }
        tdm::UPDATE_ICON => {
            let Some(dialog) = dialog(window) else {
                return 0;
            };
            // SAFETY: es un icono del programa.
            unsafe {
                match w {
                    0 => dialog.symbol = Symbol::new(&dialog.config, l),
                    _ => dialog.footer_icon = small_icon(&dialog.config, l),
                }
            }
            redraw(window);
        }
        tdm::SET_SHIELD => {
            const SHIELD: u32 = 0x160C;
            if let Some(button) = dialog(window).and_then(|own| control_of(&own.buttons, w)) {
                send(button, SHIELD, 0, l);
            }
        }
        tdm::SET_KIND..=tdm::SET_MARQUEE => {
            let result = set_progress(window, message, w, l);
            return answer(window, result);
        }
        tdm::CLICK_RADIO | tdm::ENABLE_BUTTON | tdm::ENABLE_RADIO | tdm::CLICK_VERIFICATION => {
            let Some(dialog) = dialog(window) else {
                return 0;
            };
            match message {
                tdm::CLICK_RADIO => {
                    if let Some(radio) = control_of(&dialog.radios, w) {
                        send(radio, CLICK, 0, 0);
                    }
                }
                tdm::CLICK_VERIFICATION => {
                    dialog.is_checked = w != 0;
                    send(dialog.verification, SET_CHECK, dialog.is_checked as u64, 0);
                    if l != 0 {
                        // SAFETY: es un control de este diálogo.
                        unsafe { SetFocus(dialog.verification) };
                    }
                }
                _ => {
                    let list = match message {
                        tdm::ENABLE_BUTTON => &dialog.buttons,
                        _ => &dialog.radios,
                    };
                    if let Some(control) = control_of(list, w) {
                        // SAFETY: es un control de este diálogo.
                        unsafe { EnableWindow(control, (l != 0) as i32) };
                    }
                }
            }
        }
        _ => return 0,
    }
    1
}

/// Lo que contesta un diálogo a un mensaje.
fn answer(window: u64, result: i32) -> u64 {
    // SAFETY: es el sitio que tienen los diálogos para esto.
    unsafe { SetWindowLongPtrW(window, 0, result as i64) };
    1
}

/// Los mensajes de la barra de progreso.
fn set_progress(window: u64, message: u32, w: u64, l: u64) -> i32 {
    let Some(found) = dialog(window).filter(|dialog| dialog.progress != 0) else {
        return 0;
    };
    let bar = found.progress;
    match message {
        tdm::SET_KIND => {
            let style = style_of(bar) & !pbm::MARQUEE_STYLE;
            let kind = if w != 0 { pbm::MARQUEE_STYLE } else { 0 };
            set_style(bar, style | kind);
            redraw(bar);
            0
        }
        tdm::SET_STATE => {
            send(bar, pbm::SET_STATE, w, 0);
            1
        }
        tdm::SET_RANGE => {
            let (low, high) = (l as u16 as i32, (l >> 16) as u16 as i32);
            let old = core::mem::replace(&mut found.range, (low, high));
            send(bar, pbm::SET_RANGE, low as u64, high as u64);
            old.1 << 16 | old.0
        }
        tdm::SET_POSITION => {
            let old = core::mem::replace(&mut found.position, w as i32);
            send(bar, pbm::SET_POSITION, w, 0);
            old
        }
        _ => {
            send(bar, pbm::SET_MARQUEE, w, l);
            0
        }
    }
}

/// La letra de siempre, más grande.
fn title_font() -> u64 {
    // SAFETY: la estructura solo tiene números.
    unsafe {
        let mut font = core::mem::zeroed::<LogFont>();
        let size = size_of::<LogFont>() as i32;
        GetObjectW(font_or_default(0), size, (&raw mut font).cast());
        font.height = -16;
        font.width = 0;
        CreateFontIndirectW(&font)
    }
}

/// Sin título, el nombre del programa.
fn program_name() -> Vec<u16> {
    let mut path = [0; 260];
    // SAFETY: el tamaño es el que hay.
    let count = unsafe { GetModuleFileNameW(0, path.as_mut_ptr(), path.len() as u32) };
    let path = &path[..count as usize];
    let name = path.rsplit(|&c| c == b'\\' as u16).next();
    name.unwrap_or(path).to_vec()
}

unsafe fn title(config: &Config) -> Vec<u16> {
    // SAFETY: lo garantiza quien llama.
    match unsafe { read(config.instance, config.title) } {
        title if title.is_empty() => program_name(),
        title => title,
    }
}

impl Dialog {
    unsafe fn new(config: Config) -> Self {
        // SAFETY: lo garantiza quien llama.
        unsafe {
            Self {
                symbol: Symbol::new(&config, config.icon),
                symbol_at: Point::default(),
                title_font: title_font(),
                white: CreateSolidBrush(draw::theme::WINDOW),
                slots: Default::default(),
                footer_icon: small_icon(&config, config.footer_icon),
                body: 0,
                buttons: Vec::new(),
                radios: Vec::new(),
                verification: 0,
                toggle: 0,
                toggle_names: Default::default(),
                progress: 0,
                range: (0, 100),
                position: 0,
                started: 0,
                button: 0,
                radio: 0,
                is_checked: config.flags & tdf::CHECKED != 0,
                config,
            }
        }
    }

    fn free(&self) {
        // SAFETY: son de aquí.
        unsafe {
            DeleteObject(self.title_font);
            DeleteObject(self.white);
        }
    }
}

pub unsafe extern "system" fn TaskDialogIndirect(
    config: *const Config,
    button: *mut i32,
    radio: *mut i32,
    is_checked: *mut Bool,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if config.is_null() || config.cast::<u32>().read_unaligned() != size_of::<Config>() as u32 {
            return E_INVALIDARG;
        }
        let config = config.read_unaligned();
        let title = title(&config);
        let mut dialog = Dialog::new(config);
        let template = template(&title);
        let owner = config.owner;
        let parameter = &raw mut dialog as u64;
        let result = DialogBoxIndirectParamW(
            config.instance,
            template.as_ptr().cast(),
            owner,
            procedure,
            parameter,
        );
        dialog.free();
        if result <= 0 {
            return E_FAIL;
        }
        if !button.is_null() {
            *button = dialog.button;
        }
        if !radio.is_null() {
            *radio = dialog.radio;
        }
        if !is_checked.is_null() {
            *is_checked = if dialog.is_checked { TRUE } else { FALSE };
        }
    }
    S_OK
}

/// `DLGTEMPLATE` de un diálogo vacío, alineada a cuatro.
pub fn template(title: &[u16]) -> Vec<u32> {
    const CAPTION: u32 = 0x00C0_0000;
    const SYSTEM_MENU: u32 = 0x0008_0000;
    const MODAL_FRAME: u32 = 0x80;
    let style = ws::POPUP | CAPTION | SYSTEM_MENU | MODAL_FRAME;
    let mut units = alloc::vec![style as u16, (style >> 16) as u16, 0, 0];
    // Ningún control, sitio y tamaño, y ni menú ni clase.
    units.extend([0; 7]);
    units.extend(title);
    units.push(0);
    units.resize(units.len().next_multiple_of(2), 0);
    let pairs = units.as_chunks().0.iter();
    pairs
        .map(|&[low, high]| low as u32 | (high as u32) << 16)
        .collect()
}

pub unsafe extern "system" fn TaskDialog(
    owner: u64,
    instance: u64,
    title: *const u16,
    instruction: *const u16,
    content: *const u16,
    common: u32,
    icon: u64,
    button: *mut i32,
) -> i32 {
    let config = Config {
        size: size_of::<Config>() as u32,
        owner,
        instance,
        flags: 0,
        common,
        title,
        icon,
        instruction,
        content,
        button_count: 0,
        buttons: null(),
        default_button: 0,
        radio_count: 0,
        radios: null(),
        default_radio: 0,
        verification: null(),
        expanded: null(),
        collapse_label: null(),
        expand_label: null(),
        footer_icon: 0,
        footer: null(),
        callback: None,
        data: 0,
        width: 0,
    };
    let none = core::ptr::null_mut();
    unsafe { TaskDialogIndirect(&config, button, none, none) }
}

comun::numbered! {
    TaskDialog: TaskDialog = 344;
    TaskDialogIndirect: TaskDialogIndirect = 345;
}
