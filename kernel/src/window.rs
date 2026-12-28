//! Ventanas: dónde están, qué se ve, y los mensajes que recibe cada hilo.
//!
//! El núcleo no llama a los programas. Deja los mensajes en la cola del hilo dueño
//! de la ventana, y `user32` los recoge y llama a su función.

use crate::console::Shared;
use crate::desktop::{self, Canvas, Pointer};
use crate::process::UserThread;
use crate::scheduler;
use crate::sync::Mutex;
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Status;
use comun::nt::console::{
    ENHANCED, InputRecord, LEFT_ALT, LEFT_CONTROL, RIGHT_ALT, RIGHT_CONTROL, SHIFT,
};
use comun::window::{
    ACTIVATED, CAPTURE_LOST, DEACTIVATED, InputState, LOW_KEY, LOW_MOUSE, Message, Placement, Rect,
    Retrieved, WindowInfo, cursor, message, operation, style, with_key,
};
use core::mem::take;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

type Result<T = ()> = core::result::Result<T, Status>;

/// Como en Windows: a partir de aquí se rechazan los mensajes.
const MAX_POSTED: usize = 10_000;
const MAX_WINDOWS: usize = 4096;
const MAX_SIZE: i32 = 8192;
/// Milisegundos de cada tic.
const TICK_MS: u64 = 1000 / scheduler::TICKS_PER_SECOND;

mod key {
    pub const LEFT_BUTTON: usize = 0x01;
    pub const RIGHT_BUTTON: usize = 0x02;
    pub const MIDDLE_BUTTON: usize = 0x04;
    pub const TAB: u16 = 0x09;
    pub const SHIFT: u16 = 0x10;
    pub const CONTROL: u16 = 0x11;
    pub const MENU: u16 = 0x12;
    pub const SPACE: u16 = 0x20;
    pub const F4: u16 = 0x73;
    pub const F10: u16 = 0x79;
    /// Las de cada lado: izquierda y, sumando uno, derecha.
    pub const LEFT_SHIFT: usize = 0xA0;
    pub const LEFT_CONTROL: usize = 0xA2;
    pub const LEFT_MENU: usize = 0xA4;
}

/// Avisa a un hilo de que tiene algo en su cola.
pub struct Signal {
    ready: AtomicBool,
    /// Tic en el que el hilo ha mirado su cola por última vez.
    seen: AtomicU64,
}

impl Signal {
    pub fn key(&self) -> usize {
        &raw const self.ready as usize
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(Relaxed)
    }

    /// El hilo acaba de atender su cola o de esperar por ella.
    pub fn touch(&self) {
        self.seen.store(scheduler::ticks(), Relaxed);
    }

    fn set(&self) {
        self.ready.store(true, Relaxed);
        scheduler::wake(self.key());
    }
}

struct Window {
    handle: u32,
    thread: u64,
    process: u64,
    parent: u32,
    owner: u32,
    /// De arriba abajo.
    children: Vec<u32>,
    /// Respecto a la zona de dibujo de la madre.
    frame: Rect,
    /// Respecto a la esquina de la ventana.
    client: Rect,
    style: u32,
    ex_style: u32,
    class: Vec<u16>,
    title: Vec<u16>,
    /// Lo que se ve de la ventana. Mide lo que `size`.
    pixels: Vec<u32>,
    size: (i32, i32),
    /// El programa aún no ha dibujado nada. Si tampoco tiene hijas, no se ve.
    blank: bool,
    /// La consola que se ve en su zona de dibujo.
    console: Option<Shared>,
    layer: Layer,
    margin: i32,
    /// Si tiene forma, lo que se ve de ella, respecto a la esquina de la ventana.
    region: Option<Vec<Rect>>,
    /// Respecto a la zona de dibujo.
    update: Rect,
    erase: bool,
    /// Quiere un `WM_PAINT` aunque no le falte nada por dibujar.
    repaint: bool,
}

#[derive(Clone, Copy)]
struct Layer {
    flags: u32,
    alpha: u32,
    key: u32,
}

/// Un atajo para todo el sistema.
struct HotKey {
    thread: u64,
    /// Cero si es para el hilo.
    window: u32,
    id: u32,
    /// Las teclas que lo acompañan.
    with: u32,
    key: u16,
}

#[derive(Clone, Copy)]
struct Timer {
    window: u32,
    id: u64,
    function: u64,
    period: u64,
    next: u64,
    due: bool,
}

struct Sent {
    message: Message,
    reply: u64,
}

/// Un hilo que ve el teclado o el ratón de todos antes que nadie.
struct LowHook {
    /// `LOW_KEY` o `LOW_MOUSE`.
    kind: u32,
    thread: u64,
    /// Lo último que se le ha preguntado, si no ha contestado a tiempo.
    late: Option<u64>,
}

struct Reply {
    signal: Arc<Signal>,
    /// Quién debe contestar.
    thread: u64,
    result: Option<Result<u64>>,
}

struct Queue {
    signal: Arc<Signal>,
    sent: VecDeque<Sent>,
    system: VecDeque<Message>,
    posted: VecDeque<Message>,
    /// Del teclado y el ratón, con su carácter.
    input: VecDeque<(Message, u16)>,
    /// Caracteres de las últimas teclas entregadas.
    characters: VecDeque<(u64, u16)>,
    timers: Vec<Timer>,
    quit: Option<u64>,
    keys: [u8; 256],
    focus: u32,
    active: u32,
    /// Ventana a la que avisar cuando se vaya el ratón.
    tracked: u32,
}

impl Queue {
    fn new() -> Self {
        Self {
            signal: Arc::new(Signal {
                ready: AtomicBool::new(false),
                seen: AtomicU64::new(scheduler::ticks()),
            }),
            sent: VecDeque::new(),
            system: VecDeque::new(),
            posted: VecDeque::new(),
            input: VecDeque::new(),
            characters: VecDeque::new(),
            timers: Vec::new(),
            quit: None,
            keys: [0; 256],
            focus: 0,
            active: 0,
            tracked: 0,
        }
    }
}

struct Desktop {
    canvas: Canvas,
    slots: Vec<(u16, Option<Box<Window>>)>,
    /// Ventanas principales, de arriba abajo. Las fijadas van delante.
    top: Vec<u32>,
    queues: BTreeMap<u64, Queue>,
    replies: BTreeMap<u64, Reply>,
    next_reply: u64,
    /// Ventana principal que recibe el teclado. Cero es la consola.
    foreground: u32,
    /// La consola tapa las ventanas, porque se ha cambiado a ella con Alt+Tab.
    console_on_top: bool,
    capture: u32,
    /// Última ventana en la que ha estado el ratón.
    hovered: u32,
    pointer: (i32, i32),
    shape: Pointer,
    /// Por qué paso va, si se mueve, y el tic en el que pasa al siguiente.
    step: usize,
    next_step: u64,
    keys: [u8; 256],
    /// Orden de las ventanas al empezar a pulsar Alt+Tab, y por cuál va.
    switching: Option<(Vec<u32>, usize)>,
    clipboard: Vec<(u32, Vec<u8>)>,
    clipboard_changes: u32,
    /// La ventana a la que se le cuentan los cambios.
    clipboard_viewer: u32,
    /// Los últimos en ponerse, al final: son los primeros en enterarse.
    low_hooks: Vec<LowHook>,
    hot_keys: Vec<HotKey>,
    /// Lo que dejan libre las barras, y el proceso que lo ha dicho.
    work: Option<(Rect, u64)>,
}

static DESKTOP: Mutex<Desktop> = Mutex::new(Desktop {
    canvas: Canvas::EMPTY,
    slots: Vec::new(),
    top: Vec::new(),
    queues: BTreeMap::new(),
    replies: BTreeMap::new(),
    next_reply: 1,
    foreground: 0,
    console_on_top: false,
    capture: 0,
    hovered: 0,
    pointer: (0, 0),
    shape: Pointer::Shape(cursor::NONE),
    step: 0,
    next_step: u64::MAX,
    keys: [0; 256],
    switching: None,
    clipboard: Vec::new(),
    clipboard_changes: 0,
    clipboard_viewer: 0,
    low_hooks: Vec::new(),
    hot_keys: Vec::new(),
    work: None,
});

/// Hay algún gancho de los que ven la entrada de todos.
static HOOKED: AtomicBool = AtomicBool::new(false);

/// Hay algún atajo, que vale también sin ventanas.
static HAS_HOT_KEYS: AtomicBool = AtomicBool::new(false);

/// Hay alguna ventana: si no, las teclas van derechas a la consola.
static IN_USE: AtomicBool = AtomicBool::new(false);

pub fn init(canvas: Canvas) {
    let mut desktop = DESKTOP.lock();
    desktop.pointer = (canvas.width / 2, canvas.height / 2);
    desktop.canvas = canvas;
}

fn now() -> u32 {
    (scheduler::ticks() * TICK_MS) as u32
}

fn pack(x: i32, y: i32) -> u64 {
    (y as u16 as u64) << 16 | x as u16 as u64
}

impl Desktop {
    fn find(&self, handle: u32) -> Option<&Window> {
        let slot = self.slots.get((handle & 0xFFFF) as usize / 2)?;
        let window = slot.1.as_deref()?;
        (window.handle == handle).then_some(window)
    }

    fn window(&self, handle: u32) -> Result<&Window> {
        self.find(handle).ok_or(Status::INVALID_HANDLE)
    }

    fn window_mut(&mut self, handle: u32) -> Result<&mut Window> {
        let slot = self.slots.get_mut((handle & 0xFFFF) as usize / 2);
        slot.and_then(|slot| slot.1.as_deref_mut())
            .filter(|window| window.handle == handle)
            .ok_or(Status::INVALID_HANDLE)
    }

    /// Una ventana que el hilo puede cambiar: la tiene que haber creado su proceso.
    fn owned(&mut self, thread: &UserThread, handle: u32) -> Result<&mut Window> {
        let window = self.window_mut(handle)?;
        match window.process == thread.process.id {
            true => Ok(window),
            false => Err(Status::ACCESS_DENIED),
        }
    }

    fn queue(&mut self, thread: u64) -> &mut Queue {
        self.queues.entry(thread).or_insert_with(Queue::new)
    }

    fn queue_of(&mut self, handle: u32) -> Option<&mut Queue> {
        let thread = self.find(handle)?.thread;
        self.queues.get_mut(&thread)
    }

    /// Esquina de la zona de dibujo de una ventana en la pantalla.
    fn client_origin(&self, handle: u32) -> (i32, i32) {
        match self.find(handle) {
            Some(window) => {
                let frame = self.frame(window);
                (
                    frame.left + window.client.left,
                    frame.top + window.client.top,
                )
            }
            None => (0, 0),
        }
    }

    /// Dónde está en la pantalla.
    fn frame(&self, window: &Window) -> Rect {
        let (x, y) = match window.parent {
            0 => (0, 0),
            parent => self.client_origin(parent),
        };
        window.frame.offset(x, y)
    }

    fn client(&self, window: &Window) -> Rect {
        let frame = self.frame(window);
        window.client.offset(frame.left, frame.top)
    }

    /// Lo que se ve de ella si nada la tapa: lo que cabe en las que la contienen.
    fn visible_area(&self, window: &Window) -> Rect {
        if !self.is_visible(window) {
            return Rect::default();
        }
        let mut area = self.frame(window).intersect(&self.canvas.bounds());
        let mut parent = window.parent;
        while let Some(window) = self.find(parent) {
            area = area.intersect(&self.client(window));
            parent = window.parent;
        }
        area
    }

    fn is_visible(&self, window: &Window) -> bool {
        let mut current = window;
        loop {
            if current.style & style::VISIBLE == 0 || current.style & style::MINIMIZED != 0 {
                return false;
            }
            match self.find(current.parent) {
                Some(parent) => current = parent,
                None => return true,
            }
        }
    }

    fn is_inside(&self, handle: u32, outer: u32) -> bool {
        let mut handle = handle;
        loop {
            if handle == outer {
                return true;
            }
            match self.find(handle) {
                Some(window) if window.parent != 0 => handle = window.parent,
                _ => return false,
            }
        }
    }

    fn redraw(&self, handle: u32) {
        if let Some(window) = self.find(handle) {
            desktop::damage(self.visible_area(window));
        }
    }

    fn siblings(&mut self, parent: u32) -> &mut Vec<u32> {
        match self.window(parent) {
            Ok(_) => &mut self.window_mut(parent).expect("existe").children,
            Err(_) => &mut self.top,
        }
    }

    /// Coloca una ventana entre sus hermanas.
    fn insert(&mut self, handle: u32, after: u64) {
        let Some(window) = self.find(handle) else {
            return;
        };
        let (parent, topmost) = (window.parent, window.ex_style & style::EX_TOPMOST != 0);
        self.siblings(parent).retain(|&other| other != handle);
        let siblings = match parent {
            0 => &self.top,
            _ => &self.find(parent).expect("existe").children,
        };
        let is_topmost = |&&other: &&u32| {
            self.find(other)
                .is_some_and(|w| w.ex_style & style::EX_TOPMOST != 0)
        };
        let pinned = match parent {
            0 => siblings.iter().take_while(is_topmost).count(),
            _ => 0,
        };
        let count = siblings.len();
        // Las fijadas quedan siempre por encima de las demás.
        let allowed = if topmost { 0..=pinned } else { pinned..=count };
        let at = match after {
            Placement::TOP | Placement::TOPMOST | Placement::NOT_TOPMOST => 0,
            Placement::BOTTOM => count,
            other => siblings
                .iter()
                .position(|&sibling| sibling as u64 == other)
                .map_or(0, |at| at + 1),
        };
        let at = at.clamp(*allowed.start(), *allowed.end());
        self.siblings(parent).insert(at, handle);
    }

    /// Si un punto de la pantalla cae en la ventana, sin lo que recorta su forma.
    fn is_over(&self, window: &Window, x: i32, y: i32) -> bool {
        let frame = self.frame(window);
        let region = window.region.as_ref();
        frame.contains(x, y)
            && region.is_none_or(|region| {
                let (x, y) = (x - frame.left, y - frame.top);
                region.iter().any(|part| part.contains(x, y))
            })
    }

    /// La ventana más interior que hay en un punto de la pantalla.
    fn at(&self, x: i32, y: i32) -> u32 {
        if self.console_on_top {
            return 0;
        }
        let mut list = &self.top;
        let mut found = 0;
        'inside: loop {
            for &handle in list {
                let Some(window) = self.find(handle) else {
                    continue;
                };
                if window.style & style::VISIBLE != 0
                    && window.style & style::MINIMIZED == 0
                    && window.ex_style & style::EX_TRANSPARENT == 0
                    && self.is_over(window, x, y)
                    && (window.style & style::DISABLED == 0 || found == 0)
                {
                    found = handle;
                    if self.client(window).contains(x, y) && window.style & style::DISABLED == 0 {
                        list = &window.children;
                        continue 'inside;
                    }
                    return found;
                }
            }
            return found;
        }
    }

    fn compose(&mut self, area: &Rect) {
        let mut canvas = core::mem::replace(&mut self.canvas, Canvas::EMPTY);
        let pointer = (&self.shape, self.pointer, self.step);
        desktop::compose(&mut canvas, area, pointer, |canvas, area| {
            Shared::MAIN.copy_to(canvas, (0, 0), area);
            if !self.console_on_top {
                for &handle in self.top.iter().rev() {
                    self.draw(canvas, handle, (0, 0), area);
                }
            }
        });
        self.canvas = canvas;
    }

    fn draw(&self, canvas: &mut Canvas, handle: u32, (x, y): (i32, i32), area: &Rect) {
        let Some(window) = self.find(handle) else {
            return;
        };
        if window.style & style::VISIBLE == 0 || window.style & style::MINIMIZED != 0 {
            return;
        }
        let frame = window.frame.offset(x, y);
        let Some(region) = &window.region else {
            return self.draw_part(canvas, window, frame, area);
        };
        for part in region {
            let part = part.offset(frame.left, frame.top).intersect(area);
            if !part.is_empty() {
                self.draw_part(canvas, window, frame, &part);
            }
        }
    }

    /// Dibuja lo que cae en `area` de una ventana y de sus hijas.
    fn draw_part(&self, canvas: &mut Canvas, window: &Window, frame: Rect, area: &Rect) {
        let (width, height) = window.size;
        let shown = frame
            .intersect(area)
            .intersect(&Rect::sized(frame.left, frame.top, width, height))
            .intersect(&Rect {
                left: frame.left + window.margin,
                right: frame.right - window.margin,
                bottom: frame.bottom - window.margin,
                ..frame
            });
        if shown.is_empty() {
            return;
        }
        let corner = (frame.left, frame.top);
        let Layer { flags, alpha, key } = window.layer;
        if window.blank && window.children.is_empty() {
            return;
        }
        if flags == 0 {
            canvas.copy(&window.pixels, width, corner, &shown);
        } else {
            canvas.blend(&window.pixels, width, corner, &shown, |over, under| {
                if flags & operation::LAYER_KEY != 0 && over & 0xFF_FFFF == key {
                    return under;
                }
                if flags & operation::LAYER_PIXELS != 0 {
                    return desktop::over_with_alpha(over, under, alpha);
                }
                desktop::mix(over, under, alpha)
            });
        }
        let client = window.client.offset(frame.left, frame.top);
        let area = area.intersect(&client);
        if !area.is_empty() {
            if let Some(console) = &window.console {
                console.copy_to(canvas, (client.left, client.top), &area.intersect(&shown));
            }
            for &child in window.children.iter().rev() {
                self.draw(canvas, child, (client.left, client.top), &area);
            }
        }
    }

    fn post(&mut self, handle: u32, message: Message) -> Result {
        let thread = self.window(handle)?.thread;
        self.post_to(thread, message)
    }

    fn post_to(&mut self, thread: u64, message: Message) -> Result {
        let queue = self.queues.get_mut(&thread);
        let queue = queue.ok_or(Status::INVALID_PARAMETER)?;
        if queue.posted.len() >= MAX_POSTED {
            return Err(Status::NO_MEMORY);
        }
        queue.posted.push_back(message);
        queue.signal.set();
        Ok(())
    }

    fn message(&self, window: u32, message: u32, wparam: u64, lparam: u64) -> Message {
        Message {
            window: window as u64,
            message,
            wparam,
            lparam,
            time: now(),
            x: self.pointer.0,
            y: self.pointer.1,
            ..Message::default()
        }
    }

    /// Manda un aviso al `user32` del hilo de una ventana.
    fn notify(&mut self, window: u32, notice: u32, other: u32) {
        let message = self.message(window, notice, other as u64, 0);
        if let Some(queue) = self.queue_of(window) {
            queue.system.push_back(message);
            queue.signal.set();
        }
    }

    /// Cambia la ventana en primer plano. El hilo `by` ya se ocupa de avisar a las
    /// suyas.
    fn set_foreground(&mut self, handle: u32, by: u64) -> u32 {
        let old = core::mem::replace(&mut self.foreground, handle);
        if self.console_on_top {
            self.console_on_top = false;
            desktop::damage(self.canvas.bounds());
        }
        if old != handle && self.find(old).is_some_and(|window| window.thread != by) {
            if let Some(queue) = self.queue_of(old) {
                queue.active = 0;
            }
            self.notify(old, DEACTIVATED, handle);
        }
        old
    }

    /// Lleva al frente una ventana sin que lo haya pedido su hilo.
    fn switch_to(&mut self, handle: u32) {
        if handle == self.foreground && !self.console_on_top {
            return;
        }
        self.set_foreground(handle, 0);
        self.console_on_top = handle == 0 && !self.top.is_empty();
        if handle != 0 {
            self.insert(handle, Placement::TOP);
            self.notify(handle, ACTIVATED, 0);
        }
        desktop::damage(self.canvas.bounds());
    }

    fn can_activate(&self, handle: u32) -> bool {
        self.find(handle).is_some_and(|window| {
            window.style & style::VISIBLE != 0
                && window.style & style::DISABLED == 0
                && window.ex_style & (style::EX_NO_ACTIVATE | style::EX_TOOL) == 0
        })
    }

    fn remove(&mut self, handle: u32) {
        let Some(window) = self.find(handle) else {
            return;
        };
        desktop::damage(self.visible_area(window));
        let (parent, thread) = (window.parent, window.thread);
        let children = window.children.clone();
        self.remove_hot_keys(|hot_key| hot_key.window == handle);
        let owned = self.top.iter().copied();
        let owned = owned.filter(|&other| self.find(other).is_some_and(|w| w.owner == handle));
        let owned: Vec<u32> = owned.collect();
        children.into_iter().for_each(|child| self.remove(child));
        owned.into_iter().for_each(|other| self.remove(other));
        self.siblings(parent).retain(|&other| other != handle);
        let slot = &mut self.slots[(handle & 0xFFFF) as usize / 2];
        slot.0 = (slot.0 + 1) & 0x7FFF;
        slot.1 = None;
        for variable in [
            &mut self.capture,
            &mut self.hovered,
            &mut self.clipboard_viewer,
        ] {
            if *variable == handle {
                *variable = 0;
            }
        }
        if let Some(queue) = self.queues.get_mut(&thread) {
            let is_other = |message: &Message| message.window != handle as u64;
            queue.posted.retain(is_other);
            queue.system.retain(is_other);
            queue.input.retain(|(message, _)| is_other(message));
            queue.timers.retain(|timer| timer.window != handle);
            for variable in [&mut queue.focus, &mut queue.active, &mut queue.tracked] {
                if *variable == handle {
                    *variable = 0;
                }
            }
            let (gone, kept) = take(&mut queue.sent)
                .into_iter()
                .partition(|sent| sent.message.window == handle as u64);
            queue.sent = kept;
            let gone: VecDeque<Sent> = gone;
            for sent in gone {
                self.finish_reply(sent.reply, Err(Status::INVALID_HANDLE));
            }
        }
        if self.foreground == handle {
            // Las minimizadas se quedan como están.
            let is_open = |&w: &u32| {
                let window = self.find(w).filter(|_| self.can_activate(w));
                window.is_some_and(|window| window.style & style::MINIMIZED == 0)
            };
            let next = self.top.iter().copied().find(is_open);
            self.foreground = 0;
            if let Some(next) = next {
                self.switch_to(next);
            }
        }
        if self.top.is_empty() {
            self.shape = Pointer::Shape(cursor::NONE);
            self.console_on_top = false;
            IN_USE.store(false, Relaxed);
            desktop::damage(self.canvas.bounds());
        }
    }

    fn finish_reply(&mut self, id: u64, result: Result<u64>) {
        if let Some(reply) = self.replies.get_mut(&id) {
            reply.result = Some(result);
            reply.signal.set();
        }
    }

    /// Manda una entrada del teclado o el ratón a una ventana.
    fn push_input(&mut self, message: Message, character: u16) {
        let Some(queue) = self.queue_of(message.window as u32) else {
            return;
        };
        if message.message == message::MOUSE_MOVE
            && let Some((last, _)) = queue.input.back_mut()
            && last.message == message::MOUSE_MOVE
            && last.window == message.window
        {
            *last = message;
        } else if queue.input.len() < MAX_POSTED {
            queue.input.push_back((message, character));
        }
        queue.signal.set();
    }

    fn set_key(&mut self, key: usize, down: bool) {
        let state = &mut self.keys[key & 0xFF];
        *state = match down {
            // El bit de abajo cambia con cada pulsación nueva.
            true if *state & 0x80 == 0 => 0x80 | (*state ^ 1),
            true => *state,
            false => *state & 1,
        };
    }

    /// Reparte una tecla. Devuelve la consola que la tiene que recibir, si no era para una
    /// ventana.
    fn key(&mut self, record: &InputRecord) -> Option<Shared> {
        let down = record.down != 0;
        let was_down = self.keys[record.key as usize & 0xFF] & 0x80 != 0;
        self.set_key(record.key as usize, down);
        let right = record.state & ENHANCED != 0;
        let side = match record.key {
            key::SHIFT => Some(key::LEFT_SHIFT + (record.scan == 0x36) as usize),
            key::CONTROL => Some(key::LEFT_CONTROL + right as usize),
            key::MENU => Some(key::LEFT_MENU + right as usize),
            _ => None,
        };
        if let Some(side) = side {
            self.set_key(side, down);
        }
        // Windows lo cuenta como Control izquierdo y Alt derecho, al pulsar y al soltar.
        let is_alt_gr = record.key == key::MENU && right;
        if is_alt_gr {
            for key in [key::CONTROL as usize, key::LEFT_CONTROL] {
                self.set_key(key, down);
            }
        }
        let alt = record.state & (LEFT_ALT | RIGHT_ALT) != 0;
        let control = record.state & (LEFT_CONTROL | RIGHT_CONTROL) != 0;
        if record.key == key::MENU && !down {
            self.switching = None;
        }
        if record.key == key::TAB && alt && !control {
            if down {
                self.switch_window();
            }
            return None;
        }
        if down && self.is_hot_key(record.key, was_down) {
            return None;
        }
        let Some(window) = self.find(self.foreground) else {
            return Some(Shared::MAIN);
        };
        // Una consola lo recibe casi todo: quedan para su ventana cerrarla, su menú, y copiar y
        // pegar, que son las de siempre con Mayúsculas.
        let shift = record.state & SHIFT != 0;
        let is_for_window = alt && !control && matches!(record.key, key::F4 | key::SPACE)
            || control && shift && matches!(record.key, COPY | PASTE);
        if let Some(console) = window.console.as_ref().filter(|_| !is_for_window) {
            return Some(console.clone());
        }
        let queue = self.queue_of(self.foreground)?;
        let focus = queue.focus;
        let target = if focus != 0 { focus } else { self.foreground };
        if is_alt_gr {
            self.push_key(
                target,
                key::CONTROL,
                0x1D,
                false,
                false,
                (down, was_down),
                0,
            );
        }
        // Sin foco, las teclas llegan como del sistema a la ventana activa.
        let system =
            (alt || record.key == key::MENU) && !control || record.key == key::F10 || focus == 0;
        let (scan, character) = (record.scan, record.character);
        let state = (down, was_down);
        self.push_key(target, record.key, scan, right, system, state, character);
        if alt && system {
            // El bit que dice que Alt está pulsada.
            if let Some(queue) = self.queue_of(target)
                && let Some((message, _)) = queue.input.back_mut()
            {
                message.lparam |= 1 << 29;
            }
        }
        None
    }

    /// Si es un atajo de un programa, le avisa.
    fn is_hot_key(&mut self, key: u16, was_down: bool) -> bool {
        const KEYS: [(usize, u32); 5] = [
            (key::MENU as usize, with_key::ALT),
            (key::CONTROL as usize, with_key::CONTROL),
            (key::SHIFT as usize, with_key::SHIFT),
            (0x5B, with_key::WINDOWS),
            (0x5C, with_key::WINDOWS),
        ];
        let pressed = KEYS.iter().filter(|(key, _)| self.keys[*key] & 0x80 != 0);
        let with = pressed.fold(0, |all, (_, with)| all | with);
        let is_wanted = |one: &&HotKey| one.key == key && one.with & with_key::ALL == with;
        let Some(found) = self.hot_keys.iter().find(is_wanted) else {
            return false;
        };
        if !was_down || found.with & with_key::NO_REPEAT == 0 {
            let lparam = (key as u64) << 16 | with as u64;
            let (thread, window) = (found.thread, found.window);
            let message = self.message(window, message::HOT_KEY, found.id as u64, lparam);
            let _ = self.post_to(thread, message);
        }
        true
    }

    fn remove_hot_keys(&mut self, is_gone: impl Fn(&HotKey) -> bool) {
        self.hot_keys.retain(|hot_key| !is_gone(hot_key));
        HAS_HOT_KEYS.store(!self.hot_keys.is_empty(), Relaxed);
    }

    #[allow(clippy::too_many_arguments)]
    fn push_key(
        &mut self,
        window: u32,
        key: u16,
        scan: u16,
        extended: bool,
        system: bool,
        (down, was_down): (bool, bool),
        character: u16,
    ) {
        let mut lparam = 1 | (scan as u64 & 0xFF) << 16 | (extended as u64) << 24;
        if was_down || !down {
            lparam |= 1 << 30;
        }
        if !down {
            lparam |= 1 << 31;
        }
        let kind = match (system, down) {
            (false, true) => message::KEY_DOWN,
            (false, false) => message::KEY_UP,
            (true, true) => message::SYSTEM_KEY_DOWN,
            (true, false) => message::SYSTEM_KEY_UP,
        };
        let message = self.message(window, kind, key as u64, lparam);
        self.push_input(message, character);
    }

    /// Alt+Tab: la siguiente de las ventanas según estaban al empezar. La última es
    /// la consola.
    fn switch_window(&mut self) {
        let (order, at) = self.switching.take().unwrap_or_else(|| {
            let mut order: Vec<u32> = self.top.clone();
            order.retain(|&w| self.can_activate(w) && self.find(w).is_some_and(|w| w.owner == 0));
            order.push(0);
            let current = order.iter().position(|&w| w == self.foreground);
            (order, current.unwrap_or(0))
        });
        let at = (at + 1) % order.len();
        let next = order[at];
        if next == 0 || self.find(next).is_some() {
            self.switch_to(next);
        }
        self.switching = Some((order, at));
    }

    /// Mueve el puntero y avisa a quien haya debajo.
    fn move_pointer(&mut self, x: i32, y: i32) {
        let x = x.clamp(0, self.canvas.width - 1);
        let y = y.clamp(0, self.canvas.height - 1);
        if (x, y) == self.pointer {
            return;
        }
        let area = |x, y| self.shape.area(x, y);
        desktop::damage(area(self.pointer.0, self.pointer.1));
        desktop::damage(area(x, y));
        self.pointer = (x, y);
        self.point();
    }

    /// Avisa a la ventana que hay bajo el puntero, que puede ser otra que antes.
    fn point(&mut self) {
        let (x, y) = self.pointer;
        let under = self.at(x, y);
        if under != self.hovered {
            let old = core::mem::replace(&mut self.hovered, under);
            let left = self.message(old, message::MOUSE_LEAVE, 0, 0);
            if let Some(queue) = self.queue_of(old)
                && queue.tracked == old
            {
                queue.tracked = 0;
                queue.posted.push_back(left);
                queue.signal.set();
            }
            if under == 0 {
                self.set_shape(Pointer::Shape(cursor::ARROW));
            }
        }
        let target = if self.capture != 0 {
            self.capture
        } else {
            under
        };
        if target != 0 {
            let message = self.message(target, message::MOUSE_MOVE, 0, pack(x, y));
            self.push_input(message, 0);
        }
    }

    fn set_shape(&mut self, shape: Pointer) {
        if self.shape != shape {
            let (x, y) = self.pointer;
            desktop::damage(self.shape.area(x, y));
            desktop::damage(shape.area(x, y));
            self.shape = shape;
            self.step = 0;
            self.next_step = self.end_of_step();
            self.schedule();
        }
    }

    /// Cuándo hay que cambiar la imagen del puntero.
    fn end_of_step(&self) -> u64 {
        let time = self.shape.time(self.step);
        time.map_or(u64::MAX, |ms| {
            scheduler::ticks() + (ms as u64).div_ceil(TICK_MS).max(1)
        })
    }

    /// Pasa a la siguiente imagen, si ya le toca.
    fn move_shape(&mut self, now: u64) {
        if self.next_step <= now {
            self.step += 1;
            self.next_step = self.end_of_step();
            let (x, y) = self.pointer;
            desktop::damage(self.shape.area(x, y));
        }
    }

    fn button(&mut self, key: usize, message: u32) {
        let down = matches!(
            message,
            message::LEFT_DOWN | message::RIGHT_DOWN | message::MIDDLE_DOWN
        );
        self.set_key(key, down);
        let (x, y) = self.pointer;
        let target = match self.capture {
            0 => self.at(x, y),
            capture => capture,
        };
        if target == 0 {
            if down && self.foreground != 0 {
                self.set_foreground(0, 0);
            }
            return;
        }
        let message = self.message(target, message, key as u64, pack(x, y));
        self.push_input(message, 0);
    }

    fn wheel(&mut self, delta: i32) {
        // Va a la ventana con el foco, como en Windows sin la opción de desplazar
        // las inactivas; aquí se prefiere la que está debajo.
        let (x, y) = self.pointer;
        let target = match self.capture {
            0 => self.at(x, y),
            capture => capture,
        };
        if target != 0 {
            let delta = delta as u16 as u64;
            let message = self.message(target, message::WHEEL, delta << 16, pack(x, y));
            self.push_input(message, 0);
        }
    }

    /// Lo siguiente que le toca a un hilo, según el orden de Windows.
    fn next(
        &mut self,
        thread: u64,
        window: u64,
        (first, last): (u32, u32),
        flags: u32,
    ) -> Option<Retrieved> {
        const THREAD_ONLY: u64 = u64::MAX;
        let keep = flags & operation::KEEP != 0;
        let queue = self.queues.get_mut(&thread)?;
        if let Some(sent) = queue.sent.pop_front() {
            return Some(Retrieved {
                message: sent.message,
                kind: Retrieved::SENT,
                reply: sent.reply,
                ..Retrieved::default()
            });
        }
        if flags & operation::ONLY_SENT != 0 {
            return None;
        }
        let retrieved = |message, kind| {
            Some(Retrieved {
                message,
                kind,
                ..Retrieved::default()
            })
        };
        if let Some(message) = queue.system.pop_front() {
            return retrieved(message, Retrieved::SYSTEM);
        }
        let any = first == 0 && last == 0;
        let in_range = |kind: u32| any || (first..=last).contains(&kind);
        // De esta ventana o de las que contiene.
        let wanted: Vec<u32> = match window {
            0 | THREAD_ONLY => Vec::new(),
            window => {
                let mut wanted = alloc::vec![window as u32];
                let mut at = 0;
                while at < wanted.len() {
                    if let Some(window) = self.find(wanted[at]) {
                        wanted.extend(&window.children);
                    }
                    at += 1;
                }
                wanted
            }
        };
        let is_for = |target: u64| match window {
            0 => true,
            THREAD_ONLY => target == 0,
            _ => wanted.contains(&(target as u32)),
        };
        let queue = self.queues.get_mut(&thread)?;
        let matches = |message: &Message| in_range(message.message) && is_for(message.window);
        if let Some(at) = queue.posted.iter().position(matches) {
            let message = match keep {
                true => queue.posted[at],
                false => queue.posted.remove(at)?,
            };
            return retrieved(message, Retrieved::POSTED);
        }
        if let Some(code) = queue.quit {
            if !keep {
                queue.quit = None;
            }
            let message = Message {
                message: message::QUIT,
                wparam: code,
                time: now(),
                ..Message::default()
            };
            return retrieved(message, Retrieved::POSTED);
        }
        let is_mouse = |kind| (message::MOUSE_FIRST..=message::MOUSE_LAST).contains(&kind);
        // Un mensaje del ratón puede acabar siendo de los del marco.
        let mouse_in_range = any
            || first <= message::MOUSE_LAST && message::MOUSE_FIRST <= last
            || first <= message::NC_MOUSE_LAST && message::NC_MOUSE_FIRST <= last;
        let matches = |(message, _): &(Message, u16)| {
            let kind = message.message;
            let in_range = if is_mouse(kind) {
                mouse_in_range
            } else {
                in_range(kind)
            };
            in_range && is_for(message.window)
        };
        if let Some(at) = queue.input.iter().position(matches) {
            let (message, character) = queue.input[at];
            let kind = match is_mouse(message.message) {
                true => Retrieved::MOUSE,
                false => Retrieved::POSTED,
            };
            if !keep {
                queue.input.remove(at);
                queue.deliver(&message, character);
            }
            return retrieved(message, kind);
        }
        if in_range(message::PAINT)
            && let Some(window) = self.unpainted(thread, &is_for)
        {
            if !keep && let Ok(window) = self.window_mut(window) {
                window.repaint = false;
            }
            let message = self.message(window, message::PAINT, 0, 0);
            return retrieved(message, Retrieved::POSTED);
        }
        let queue = self.queues.get_mut(&thread)?;
        if in_range(message::TIMER) {
            let mut timers = queue.timers.iter_mut();
            if let Some(timer) = timers.find(|t| t.due && is_for(t.window as u64)) {
                timer.due = keep;
                let timer = *timer;
                // Mientras estaba por recoger no contaba para la alarma.
                if !keep {
                    self.schedule();
                }
                let message = self.message(timer.window, message::TIMER, timer.id, timer.function);
                return retrieved(message, Retrieved::POSTED);
            }
        }
        None
    }

    /// Una ventana del hilo con algo por dibujar: antes las de fuera.
    fn unpainted(&self, thread: u64, is_for: &dyn Fn(u64) -> bool) -> Option<u32> {
        let mut list: VecDeque<u32> = self.top.iter().copied().collect();
        while let Some(handle) = list.pop_front() {
            let Some(window) = self.find(handle) else {
                continue;
            };
            if window.style & style::VISIBLE == 0 || window.style & style::MINIMIZED != 0 {
                continue;
            }
            let pending = window.repaint || !window.update.is_empty();
            if window.thread == thread && pending && is_for(handle as u64) {
                return Some(handle);
            }
            list.extend(&window.children);
        }
        None
    }

    /// Pone la siguiente alarma, según los temporizadores que haya.
    fn schedule(&self) {
        let timers = self.queues.values().flat_map(|queue| &queue.timers);
        let next = timers.filter(|timer| !timer.due).map(|timer| timer.next);
        desktop::set_alarm(next.min().unwrap_or(u64::MAX).min(self.next_step));
    }
}

/// ¿Son de la misma tecla estos dos `lParam`, aunque uno sea una repetición?
fn same_key(one: u64, other: u64) -> bool {
    const REPEAT: u64 = 1 << 30;
    (one ^ other) & !REPEAT == 0
}

impl Queue {
    /// Lleva al estado del teclado del hilo la entrada que recibe.
    fn deliver(&mut self, message: &Message, character: u16) {
        const REMEMBERED: usize = 32;
        /// Antes van los botones del ratón.
        const FIRST_KEY: usize = 0x08;
        let (key, down) = match message.message {
            message::KEY_DOWN | message::SYSTEM_KEY_DOWN => (message.wparam as usize, true),
            message::KEY_UP | message::SYSTEM_KEY_UP => (message.wparam as usize, false),
            message::LEFT_DOWN => (key::LEFT_BUTTON, true),
            message::LEFT_UP => (key::LEFT_BUTTON, false),
            message::RIGHT_DOWN => (key::RIGHT_BUTTON, true),
            message::RIGHT_UP => (key::RIGHT_BUTTON, false),
            message::MIDDLE_DOWN => (key::MIDDLE_BUTTON, true),
            message::MIDDLE_UP => (key::MIDDLE_BUTTON, false),
            _ => return,
        };
        let right = message.lparam >> 24 & 1 != 0;
        let scan = message.lparam >> 16 & 0xFF;
        let side = match key as u16 {
            key::SHIFT => key::LEFT_SHIFT + (scan == 0x36) as usize,
            key::CONTROL => key::LEFT_CONTROL + right as usize,
            key::MENU => key::LEFT_MENU + right as usize,
            _ => key,
        };
        for key in [Some(key), (side != key).then_some(side)] {
            let Some(state) = key.and_then(|key| self.keys.get_mut(key)) else {
                continue;
            };
            *state = match down {
                true if *state & 0x80 == 0 => 0x80 | (*state ^ 1),
                true => *state,
                false => *state & 1,
            };
        }
        if down && key >= FIRST_KEY {
            // La de antes que nadie pidió, como la de un atajo, ya no vale.
            self.characters
                .retain(|&(other, _)| !same_key(other, message.lparam));
        }
        if character != 0 && down {
            if self.characters.len() >= REMEMBERED {
                self.characters.pop_front();
            }
            self.characters.push_back((message.lparam, character));
        }
    }
}

/// Atiende una tecla. Devuelve la consola que la tiene que recibir, si no era para una
/// ventana. `by` es el hilo que la finge, o cero.
pub fn key(record: &InputRecord, by: u64) -> Option<Shared> {
    if !IN_USE.load(Relaxed) && !HAS_HOT_KEYS.load(Relaxed) {
        return Some(Shared::MAIN);
    }
    if HOOKED.load(Relaxed) && ask_about_key(record, by) {
        return None;
    }
    DESKTOP.lock().key(record)
}

/// Enseña una tecla a los ganchos. Devuelve si alguno se la queda.
fn ask_about_key(record: &InputRecord, by: u64) -> bool {
    const EXTENDED: u64 = 0x01;
    const PRETENDED: u64 = 0x10;
    const WITH_ALT: u64 = 0x20;
    const UP: u64 = 0x80;
    if record.key == 0 {
        return false;
    }
    let down = record.down != 0;
    let right = record.state & ENHANCED != 0;
    let key = match record.key {
        key::SHIFT => key::LEFT_SHIFT + (record.scan == 0x36) as usize,
        key::CONTROL => key::LEFT_CONTROL + right as usize,
        key::MENU => key::LEFT_MENU + right as usize,
        key => key as usize,
    };
    let alt = record.state & (LEFT_ALT | RIGHT_ALT) != 0;
    let control = record.state & (LEFT_CONTROL | RIGHT_CONTROL) != 0;
    let system = (alt || record.key == key::MENU) && !control;
    let kind = match (system, down) {
        (false, true) => message::KEY_DOWN,
        (false, false) => message::KEY_UP,
        (true, true) => message::SYSTEM_KEY_DOWN,
        (true, false) => message::SYSTEM_KEY_UP,
    };
    let flags = [
        (right, EXTENDED),
        (by != 0, PRETENDED),
        (alt, WITH_ALT),
        (!down, UP),
    ];
    let flags: u64 = flags.iter().filter(|flag| flag.0).map(|flag| flag.1).sum();
    let wparam = (key as u64) << 32 | kind as u64;
    ask(LOW_KEY, wparam, flags << 32 | record.scan as u64, by, true)
}

/// Pregunta a los ganchos, del último que se puso al primero, sin contar el de `by`, que
/// está esperando. Devuelve si alguno se lo queda. Solo la llama el hilo de la entrada.
fn ask(kind: u32, wparam: u64, lparam: u64, by: u64, wait: bool) -> bool {
    /// Quien tarda más se queda sin opinar: si no, nadie podría usar el teclado.
    const PATIENCE_MS: u64 = 300;
    static ANSWERED: Mutex<Option<Arc<Signal>>> = Mutex::new(None);
    let signal = ANSWERED
        .lock()
        .get_or_insert_with(|| Queue::new().signal)
        .clone();
    let mut at = usize::MAX;
    loop {
        let id = {
            let mut desktop = DESKTOP.lock();
            let desktop = &mut *desktop;
            let mut hooks = desktop.low_hooks.iter_mut().enumerate().rev();
            let next = hooks.find(|(index, hook)| *index < at && hook.kind == kind);
            let Some((index, hook)) = next else {
                return false;
            };
            at = index;
            let is_late = |id: &u64| desktop.replies.get(id).is_some_and(|r| r.result.is_none());
            if hook.thread == by || hook.late.as_ref().is_some_and(is_late) {
                continue;
            }
            if let Some(answered) = hook.late.take() {
                desktop.replies.remove(&answered);
            }
            let id = if wait { desktop.next_reply } else { 0 };
            let thread = hook.thread;
            if wait {
                desktop.next_reply += 1;
                let reply = Reply {
                    signal: signal.clone(),
                    thread,
                    result: None,
                };
                desktop.replies.insert(id, reply);
            }
            let message = desktop.message(0, kind, wparam, lparam);
            signal.ready.store(false, Relaxed);
            let queue = desktop.queue(thread);
            // Un movimiento que nadie ha mirado aún se queda en el último.
            match queue.sent.back_mut() {
                Some(last) if !wait && last.reply == 0 && last.message.message == kind => {
                    last.message = message;
                }
                _ => queue.sent.push_back(Sent { message, reply: id }),
            }
            queue.signal.set();
            id
        };
        if !wait {
            continue;
        }
        let until = scheduler::deadline(PATIENCE_MS);
        let is_pending = || !signal.is_ready() && scheduler::ticks() < until;
        while is_pending() {
            scheduler::block(
                scheduler::WaitFor::Key(signal.key()),
                Some(until),
                is_pending,
            );
        }
        let mut desktop = DESKTOP.lock();
        let answer = desktop.replies.get(&id).and_then(|reply| reply.result);
        match answer {
            Some(answer) => {
                desktop.replies.remove(&id);
                if matches!(answer, Ok(taken) if taken != 0) {
                    return true;
                }
            }
            None => {
                if let Some(hook) = desktop.low_hooks.get_mut(at) {
                    hook.late = Some(id);
                }
            }
        }
    }
}

/// Pone o quita el gancho de un hilo.
pub fn set_low_hook(thread: &UserThread, kind: u32, on: bool) -> Result {
    if !matches!(kind, LOW_KEY | LOW_MOUSE) {
        return Err(Status::INVALID_PARAMETER);
    }
    let mut desktop = DESKTOP.lock();
    desktop.queue(thread.id);
    let is_other = |hook: &LowHook| (hook.kind, hook.thread) != (kind, thread.id);
    desktop.low_hooks.retain(is_other);
    if on {
        desktop.low_hooks.push(LowHook {
            kind,
            thread: thread.id,
            late: None,
        });
    }
    HOOKED.store(!desktop.low_hooks.is_empty(), Relaxed);
    Ok(())
}

/// Lo que dejan libre las barras. Al cambiarlo vale hasta que termine el proceso.
pub fn work_area(thread: &UserThread, new: Option<Rect>) -> Rect {
    let mut desktop = DESKTOP.lock();
    let screen = desktop.canvas.bounds();
    if let Some(new) = new {
        let area = new.intersect(&screen);
        let whole = area.is_empty() || area == screen;
        desktop.work = (!whole).then_some((area, thread.process.id));
    }
    desktop.work.map_or(screen, |(area, _)| area)
}

/// Enseña una consola en una ventana.
pub fn show_console(thread: &UserThread, handle: u32, console: &Shared) -> Result {
    let mut desktop = DESKTOP.lock();
    let window = desktop.owned(thread, handle)?;
    console.set_window(handle)?;
    window.console = Some(console.clone());
    desktop.redraw(handle);
    Ok(())
}

/// Ha cambiado una zona de la consola de una ventana.
pub fn console_changed(handle: u32, area: &Rect) {
    let desktop = DESKTOP.lock();
    if let Some(window) = desktop.find(handle) {
        let client = desktop.client(window);
        let area = area.offset(client.left, client.top).intersect(&client);
        desktop::damage(area.intersect(&desktop.visible_area(window)));
    }
}

const COPY: u16 = b'C' as u16;
const PASTE: u16 = b'V' as u16;

/// Lo que mide una vuelta de la rueda en los mensajes.
const NOTCH: i32 = 120;

/// La tecla de cada botón y sus mensajes.
const BUTTONS: [(usize, u32, u32); 3] = [
    (key::LEFT_BUTTON, message::LEFT_DOWN, message::LEFT_UP),
    (key::RIGHT_BUTTON, message::RIGHT_DOWN, message::RIGHT_UP),
    (key::MIDDLE_BUTTON, message::MIDDLE_DOWN, message::MIDDLE_UP),
];

/// Movimiento del ratón, botones pulsados (1 izquierdo, 2 derecho, 4 central) y
/// vueltas de la rueda hacia delante.
pub fn mouse(dx: i32, dy: i32, buttons: u8, wheel: i32) {
    static PRESSED: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);
    let changed = PRESSED.swap(buttons, Relaxed) ^ buttons;
    if !IN_USE.load(Relaxed) {
        return;
    }
    if (dx, dy) != (0, 0) {
        let mut desktop = DESKTOP.lock();
        if desktop.shape == Pointer::Shape(cursor::NONE) && desktop.hovered == 0 {
            desktop.set_shape(Pointer::Shape(cursor::ARROW));
        }
        let (x, y) = desktop.pointer;
        desktop.move_pointer(x + dx, y + dy);
        drop(desktop);
        ask_about_mouse(message::MOUSE_MOVE, 0, 0);
    }
    for (index, (key, down, up)) in BUTTONS.into_iter().enumerate() {
        let bit = 1 << index;
        if changed & bit != 0 {
            press(key, if buttons & bit != 0 { down } else { up }, 0);
        }
    }
    if wheel != 0 {
        turn_wheel(wheel * NOTCH, 0);
    }
}

fn press(key: usize, message: u32, by: u64) {
    if !ask_about_mouse(message, 0, by) {
        DESKTOP.lock().button(key, message);
    }
}

fn turn_wheel(delta: i32, by: u64) {
    if !ask_about_mouse(message::WHEEL, delta, by) {
        DESKTOP.lock().wheel(delta);
    }
}

/// Enseña a los ganchos algo del ratón. Devuelve si alguno se lo queda. De los movimientos
/// solo se enteran: esperar por cada uno frenaría el puntero.
fn ask_about_mouse(message: u32, wheel: i32, by: u64) -> bool {
    if !HOOKED.load(Relaxed) {
        return false;
    }
    let (x, y) = DESKTOP.lock().pointer;
    let wparam = (wheel as u16 as u64) << 48 | message as u64;
    let lparam = (y as u32 as u64) << 32 | x as u32 as u64;
    let wait = message != message::MOUSE_MOVE;
    ask(LOW_MOUSE, wparam, lparam, by, wait)
}

/// Lo que pide un programa con `mouse_event`. Los botones cambian en el orden de sus
/// opciones, que van de dos en dos: pulsar y soltar.
pub fn pretend_mouse(by: u64, flags: u32, (x, y): (i32, i32), wheel: i32) {
    const MOVE: u32 = 1;
    const WHEEL: u32 = 0x800;
    /// La pantalla mide entonces 65536 por cada lado.
    const ABSOLUTE: u32 = 0x8000;
    if !IN_USE.load(Relaxed) {
        return;
    }
    if flags & MOVE != 0 {
        let mut desktop = DESKTOP.lock();
        let scaled = |value: i32, size: i32| ((value as i64 * size as i64) >> 16) as i32;
        let place = match flags & ABSOLUTE {
            0 => {
                let (old_x, old_y) = desktop.pointer;
                (old_x.saturating_add(x), old_y.saturating_add(y))
            }
            _ => (
                scaled(x, desktop.canvas.width),
                scaled(y, desktop.canvas.height),
            ),
        };
        desktop.move_pointer(place.0, place.1);
        drop(desktop);
        ask_about_mouse(message::MOUSE_MOVE, 0, by);
    }
    for (index, (key, down, up)) in BUTTONS.into_iter().enumerate() {
        for (bit, message) in [(2, down), (4, up)] {
            if flags & bit << (index * 2) != 0 {
                press(key, message, by);
            }
        }
    }
    if flags & WHEEL != 0 {
        turn_wheel(wheel, by);
    }
}

pub fn compose(areas: &[Rect]) {
    let mut desktop = DESKTOP.lock();
    areas.iter().for_each(|area| desktop.compose(area));
}

/// Marca los temporizadores que han vencido.
pub fn ring() {
    let mut desktop = DESKTOP.lock();
    let now = scheduler::ticks();
    desktop.move_shape(now);
    for queue in desktop.queues.values_mut() {
        let mut any = false;
        for timer in &mut queue.timers {
            if !timer.due && timer.next <= now {
                timer.due = true;
                timer.next = now + timer.period;
                any = true;
            }
        }
        if any {
            queue.signal.set();
        }
    }
    desktop.schedule();
}

/// Destruye lo que tuviera un hilo que termina.
pub fn thread_ended(thread: &UserThread) {
    let mut desktop = DESKTOP.lock();
    desktop.remove_hot_keys(|hot_key| hot_key.thread == thread.id);
    if !desktop.queues.contains_key(&thread.id) {
        return;
    }
    let windows = desktop.slots.iter().filter_map(|slot| slot.1.as_ref());
    let windows = windows.filter(|window| window.thread == thread.id);
    let windows: Vec<u32> = windows.map(|window| window.handle).collect();
    windows
        .into_iter()
        .for_each(|window| desktop.remove(window));
    desktop.queues.remove(&thread.id);
    desktop.low_hooks.retain(|hook| hook.thread != thread.id);
    HOOKED.store(!desktop.low_hooks.is_empty(), Relaxed);
    if thread.process.is_finished() && desktop.work.is_some_and(|work| work.1 == thread.process.id)
    {
        desktop.work = None;
    }
    // Quien esperaba una respuesta suya ya no la tendrá.
    for reply in desktop.replies.values_mut() {
        if reply.thread == thread.id && reply.result.is_none() {
            reply.result = Some(Err(Status::INVALID_HANDLE));
            reply.signal.set();
        }
    }
    desktop.schedule();
}

/// Datos de una ventana nueva, ya copiados del programa.
pub struct Creation {
    pub class: Vec<u16>,
    pub title: Vec<u16>,
    pub style: u32,
    pub ex_style: u32,
    pub parent: u32,
    pub owner: u32,
    pub frame: Rect,
    pub client: Rect,
}

fn check_size(frame: &Rect) -> Result<(i32, i32)> {
    let size = (frame.width().max(0), frame.height().max(0));
    match size.0 <= MAX_SIZE && size.1 <= MAX_SIZE {
        true => Ok(size),
        false => Err(Status::INVALID_PARAMETER),
    }
}

pub fn create(thread: &UserThread, new: Creation) -> Result<u32> {
    if !desktop::is_ready() {
        return Err(Status::NOT_SUPPORTED);
    }
    let size = check_size(&new.frame)?;
    let mut desktop = DESKTOP.lock();
    let desktop = &mut *desktop;
    if new.parent != 0 {
        desktop.window(new.parent)?;
    }
    let free = desktop.slots.iter().skip(1).position(|s| s.1.is_none());
    let slot = match free {
        Some(at) => at + 1,
        None if desktop.slots.len() >= MAX_WINDOWS => return Err(Status::NO_MEMORY),
        None => {
            // El primero no se usa: así ningún identificador es cero.
            desktop.slots.push((1, None));
            if desktop.slots.len() == 1 {
                desktop.slots.push((1, None));
            }
            desktop.slots.len() - 1
        }
    };
    let handle = (desktop.slots[slot].0 as u32) << 16 | (slot as u32 * 2);
    desktop.queue(thread.id);
    desktop.slots[slot].1 = Some(Box::new(Window {
        handle,
        thread: thread.id,
        process: thread.process.id,
        parent: new.parent,
        owner: new.owner,
        children: Vec::new(),
        frame: new.frame,
        client: new.client,
        style: new.style,
        ex_style: new.ex_style,
        class: new.class,
        title: new.title,
        pixels: alloc::vec![0; (size.0 * size.1) as usize],
        size,
        blank: true,
        console: None,
        layer: Layer {
            flags: 0,
            alpha: 255,
            key: 0,
        },
        margin: 0,
        region: None,
        update: Rect::default(),
        erase: true,
        repaint: false,
    }));
    // Una hija nueva queda debajo de sus hermanas; una principal, encima.
    let place = if new.parent == 0 {
        Placement::TOP
    } else {
        Placement::BOTTOM
    };
    desktop.insert(handle, place);
    IN_USE.store(true, Relaxed);
    desktop.redraw(handle);
    Ok(handle)
}

pub fn destroy(thread: &UserThread, handle: u32) -> Result {
    let mut desktop = DESKTOP.lock();
    desktop.owned(thread, handle)?;
    desktop.remove(handle);
    desktop.schedule();
    Ok(())
}

pub fn info(handle: u32) -> Result<WindowInfo> {
    let desktop = DESKTOP.lock();
    let window = desktop.window(handle)?;
    Ok(WindowInfo {
        frame: desktop.frame(window),
        client: desktop.client(window),
        update: window.update,
        parent: window.parent as u64,
        owner: window.owner as u64,
        process: window.process as u32,
        thread: window.thread as u32,
        style: window.style,
        ex_style: window.ex_style,
        erase: window.erase as u32,
        visible: desktop.is_visible(window) as u32,
    })
}

pub fn set_style(thread: &UserThread, handle: u32, style: u32, ex_style: u32) -> Result {
    let mut desktop = DESKTOP.lock();
    desktop.redraw(handle);
    let window = desktop.owned(thread, handle)?;
    let pinned = (window.ex_style ^ ex_style) & style::EX_TOPMOST != 0;
    (window.style, window.ex_style) = (style, ex_style);
    if pinned {
        desktop.insert(handle, Placement::TOP);
    }
    desktop.redraw(handle);
    desktop.wake_painter(handle);
    Ok(())
}

impl Desktop {
    /// Avisa al dueño si hay algo por dibujar.
    fn wake_painter(&mut self, handle: u32) {
        if let Some(queue) = self.queue_of(handle) {
            queue.signal.set();
        }
    }
}

pub fn set_title(handle: u32, title: Vec<u16>) -> Result {
    DESKTOP.lock().window_mut(handle)?.title = title;
    Ok(())
}

pub fn text(handle: u32, class: bool) -> Result<Vec<u16>> {
    let desktop = DESKTOP.lock();
    let window = desktop.window(handle)?;
    Ok(match class {
        true => window.class.clone(),
        false => window.title.clone(),
    })
}

pub fn place(thread: &UserThread, handle: u32, placement: &Placement) -> Result {
    let mut desktop = DESKTOP.lock();
    if placement.flags & Placement::BOUNDS != 0 {
        let size = check_size(&placement.frame)?;
        desktop.redraw(handle);
        let window = desktop.owned(thread, handle)?;
        (window.frame, window.client) = (placement.frame, placement.client);
        if size != window.size {
            // Lo ya dibujado se conserva en su esquina.
            let mut pixels = alloc::vec![0; (size.0 * size.1) as usize];
            let common = size.0.min(window.size.0) as usize;
            if common > 0 {
                let old = window.pixels.chunks_exact(window.size.0 as usize);
                for (new, old) in pixels.chunks_exact_mut(size.0 as usize).zip(old) {
                    new[..common].copy_from_slice(&old[..common]);
                }
            }
            (window.pixels, window.size) = (pixels, size);
        }
    }
    if placement.flags & Placement::ORDER != 0 {
        let window = desktop.owned(thread, handle)?;
        match placement.after {
            Placement::TOPMOST => window.ex_style |= style::EX_TOPMOST,
            Placement::NOT_TOPMOST => window.ex_style &= !style::EX_TOPMOST,
            _ => {}
        }
        desktop.insert(handle, placement.after);
        // Las que le pertenecen se quedan por encima.
        let owned = desktop.top.iter().rev().copied();
        let owned = owned.filter(|&w| desktop.find(w).is_some_and(|w| w.owner == handle));
        let owned: Vec<u32> = owned.collect();
        if placement.after != Placement::BOTTOM {
            for other in owned {
                desktop.insert(other, Placement::TOP);
                desktop.redraw(other);
            }
        }
    }
    desktop.redraw(handle);
    // Puede que ahora haya otra ventana bajo el puntero.
    if IN_USE.load(Relaxed) && desktop.capture == 0 {
        let (x, y) = desktop.pointer;
        if desktop.at(x, y) != desktop.hovered {
            desktop.point();
        }
    }
    Ok(())
}

/// Copia en la ventana píxeles de la memoria del programa. `by_itself` es que solo son el marco o
/// el fondo, que se dibujan sin que el programa haga nada.
pub fn present(
    thread: &UserThread,
    handle: u32,
    pixels: u64,
    (width, height): (u32, u32),
    changed: &Rect,
    by_itself: bool,
) -> Result {
    let mut desktop = DESKTOP.lock();
    let window = desktop.owned(thread, handle)?;
    let source = Rect::new(0, 0, width as i32, height as i32);
    let changed =
        changed
            .intersect(&source)
            .intersect(&Rect::new(0, 0, window.size.0, window.size.1));
    if changed.is_empty() {
        return Ok(());
    }
    let space = thread.process.space.lock();
    for row in changed.top..changed.bottom {
        let to = (row * window.size.0 + changed.left) as usize;
        let line = &mut window.pixels[to..to + changed.width() as usize];
        let from = pixels + (row as u64 * width as u64 + changed.left as u64) * 4;
        // SAFETY: cualquier combinación de bytes es un píxel válido.
        space.read(from, unsafe {
            core::slice::from_raw_parts_mut(line.as_mut_ptr().cast(), line.len() * 4)
        })?;
    }
    drop(space);
    // Los programas que quitan la barra del título suelen dibujar con la tarjeta gráfica y poner
    // el fondo negro: en Windows no se ven hasta su primera imagen.
    let whole = Rect::new(0, 0, window.size.0, window.size.1);
    let own_title = window.client.top == 0 && window.client != whole;
    if window.blank && !(by_itself && own_title) {
        window.blank = false;
        desktop.redraw(handle);
        return Ok(());
    }
    let window = desktop.find(handle).expect("se acaba de encontrar");
    let frame = desktop.frame(window);
    let shown = changed.offset(frame.left, frame.top);
    desktop::damage(shown.intersect(&desktop.visible_area(window)));
    Ok(())
}

/// Apunta que falta por dibujar una zona, o toda.
pub fn invalidate(handle: u32, area: Option<Rect>, erase: bool) -> Result {
    let mut desktop = DESKTOP.lock();
    let window = desktop.window_mut(handle)?;
    let all = Rect::new(0, 0, window.client.width(), window.client.height());
    let area = area.map_or(all, |area| area.intersect(&all));
    window.update = window.update.union(&area);
    window.erase |= erase;
    desktop.wake_painter(handle);
    Ok(())
}

/// Pide un `WM_PAINT` sin que falte nada por dibujar.
pub fn repaint(handle: u32) -> Result {
    let mut desktop = DESKTOP.lock();
    desktop.window_mut(handle)?.repaint = true;
    desktop.wake_painter(handle);
    Ok(())
}

/// Lo contrario de `invalidate`. De una zona que no cubra lo pendiente no se quita nada, salvo que
/// quede un rectángulo.
pub fn validate(handle: u32, area: Option<Rect>) -> Result {
    let mut desktop = DESKTOP.lock();
    let window = desktop.window_mut(handle)?;
    let update = window.update;
    window.update = match area {
        None => Rect::default(),
        Some(area) => {
            let done = area.intersect(&update);
            if done == update {
                Rect::default()
            } else if done.is_empty() {
                update
            } else if (done.left, done.right) == (update.left, update.right) {
                match (done.top == update.top, done.bottom == update.bottom) {
                    (true, _) => Rect {
                        top: done.bottom,
                        ..update
                    },
                    (_, true) => Rect {
                        bottom: done.top,
                        ..update
                    },
                    _ => update,
                }
            } else if (done.top, done.bottom) == (update.top, update.bottom) {
                match (done.left == update.left, done.right == update.right) {
                    (true, _) => Rect {
                        left: done.right,
                        ..update
                    },
                    (_, true) => Rect {
                        right: done.left,
                        ..update
                    },
                    _ => update,
                }
            } else {
                update
            }
        }
    };
    if window.update.is_empty() {
        window.erase = false;
    }
    Ok(())
}

pub fn get_message(
    thread: &Arc<UserThread>,
    window: u64,
    range: (u32, u32),
    flags: u32,
) -> Result<Retrieved> {
    if !matches!(window, 0 | u64::MAX) {
        DESKTOP.lock().window(window as u32)?;
    }
    loop {
        let signal = {
            let mut desktop = DESKTOP.lock();
            let signal = desktop.queue(thread.id).signal.clone();
            signal.ready.store(false, Relaxed);
            signal.touch();
            if let Some(found) = desktop.next(thread.id, window, range, flags) {
                // Puede quedar algo más: quien espere por la cola debe mirarla.
                signal.ready.store(true, Relaxed);
                return Ok(found);
            }
            signal
        };
        if flags & operation::WAIT == 0 {
            return Ok(Retrieved::default());
        }
        if thread.is_doomed() {
            return Err(Status::THREAD_IS_TERMINATING);
        }
        scheduler::block_while(signal.key(), || !signal.is_ready() && !thread.is_doomed());
    }
}

pub fn post(handle: u32, kind: u32, wparam: u64, lparam: u64) -> Result {
    const BROADCAST: u32 = 0xFFFF;
    let mut desktop = DESKTOP.lock();
    if handle == BROADCAST {
        for window in desktop.top.clone() {
            let message = desktop.message(window, kind, wparam, lparam);
            let _ = desktop.post(window, message);
        }
        return Ok(());
    }
    let message = desktop.message(handle, kind, wparam, lparam);
    desktop.post(handle, message)
}

pub fn post_thread(target: u64, kind: u32, wparam: u64, lparam: u64) -> Result {
    let mut desktop = DESKTOP.lock();
    let message = desktop.message(0, kind, wparam, lparam);
    desktop.post_to(target, message)
}

pub fn quit(thread: &UserThread, code: u64) {
    let mut desktop = DESKTOP.lock();
    let queue = desktop.queue(thread.id);
    queue.quit = Some(code);
    queue.signal.set();
}

/// Manda un mensaje a la ventana de otro hilo. La respuesta se recoge aparte.
pub fn send(thread: &UserThread, handle: u32, kind: u32, wparam: u64, lparam: u64) -> Result<u64> {
    let mut desktop = DESKTOP.lock();
    let target = desktop.window(handle)?.thread;
    let message = desktop.message(handle, kind, wparam, lparam);
    let signal = desktop.queue(thread.id).signal.clone();
    let id = desktop.next_reply;
    desktop.next_reply += 1;
    let reply = Reply {
        signal,
        thread: target,
        result: None,
    };
    desktop.replies.insert(id, reply);
    let queue = desktop.queue(target);
    queue.sent.push_back(Sent { message, reply: id });
    queue.signal.set();
    Ok(id)
}

/// Espera una respuesta. Mientras, devuelve lo que otros le manden a este hilo, que
/// debe atenderlo y volver a llamar.
pub fn await_reply(thread: &UserThread, id: u64, until: Option<u64>) -> Result<Retrieved> {
    loop {
        let signal = {
            let mut desktop = DESKTOP.lock();
            let signal = desktop.queue(thread.id).signal.clone();
            signal.ready.store(false, Relaxed);
            let reply = desktop.replies.get(&id).ok_or(Status::INVALID_PARAMETER)?;
            if let Some(result) = reply.result {
                desktop.replies.remove(&id);
                signal.ready.store(true, Relaxed);
                let mut answer = Retrieved::default();
                (answer.kind, answer.message.lparam) = match result {
                    Ok(result) => (Retrieved::REPLIED, result),
                    Err(_) => (Retrieved::FAILED, 0),
                };
                return Ok(answer);
            }
            let only_sent = operation::ONLY_SENT;
            if let Some(sent) = desktop.next(thread.id, 0, (0, 0), only_sent) {
                signal.ready.store(true, Relaxed);
                return Ok(sent);
            }
            let late = until.is_some_and(|until| scheduler::ticks() >= until);
            if late || thread.is_doomed() {
                desktop.replies.remove(&id);
                signal.ready.store(true, Relaxed);
                return Err(match late {
                    true => Status::TIMEOUT,
                    false => Status::THREAD_IS_TERMINATING,
                });
            }
            signal
        };
        scheduler::block(scheduler::WaitFor::Key(signal.key()), until, || {
            !signal.is_ready() && !thread.is_doomed()
        });
    }
}

pub fn reply(thread: &UserThread, id: u64, result: u64) {
    let mut desktop = DESKTOP.lock();
    if desktop
        .replies
        .get(&id)
        .is_some_and(|r| r.thread == thread.id)
    {
        desktop.finish_reply(id, Ok(result));
    }
}

pub fn set_timer(thread: &UserThread, handle: u32, id: u64, ms: u64, function: u64) -> Result {
    let mut desktop = DESKTOP.lock();
    let owner = match handle {
        0 => thread.id,
        _ => desktop.owned(thread, handle)?.thread,
    };
    let period = ms.div_ceil(TICK_MS).max(1);
    let timer = Timer {
        window: handle,
        id,
        function,
        period,
        next: scheduler::ticks() + period,
        due: false,
    };
    let timers = &mut desktop.queue(owner).timers;
    timers.retain(|timer| (timer.window, timer.id) != (handle, id));
    timers.push(timer);
    desktop.schedule();
    Ok(())
}

pub fn kill_timer(thread: &UserThread, handle: u32, id: u64) -> Result {
    let mut desktop = DESKTOP.lock();
    let owner = match handle {
        0 => thread.id,
        _ => desktop.owned(thread, handle)?.thread,
    };
    let timers = &mut desktop.queue(owner).timers;
    let before = timers.len();
    timers.retain(|timer| (timer.window, timer.id) != (handle, id));
    let removed = timers.len() < before;
    desktop.schedule();
    removed.then_some(()).ok_or(Status::NOT_FOUND)
}

pub fn set_focus(thread: &UserThread, handle: u32) -> Result {
    let mut desktop = DESKTOP.lock();
    if handle != 0 && desktop.window(handle)?.thread != thread.id {
        return Err(Status::ACCESS_DENIED);
    }
    desktop.queue(thread.id).focus = handle;
    Ok(())
}

/// Pone una ventana principal en primer plano y devuelve la que lo estaba.
pub fn set_foreground(thread: &UserThread, handle: u32) -> Result<u32> {
    let mut desktop = DESKTOP.lock();
    let owner = match handle {
        0 => thread.id,
        _ => desktop.window(handle)?.thread,
    };
    if owner != thread.id {
        let old = desktop.foreground;
        desktop.switch_to(handle);
        return Ok(old);
    }
    let old = desktop.set_foreground(handle, thread.id);
    desktop.queue(thread.id).active = handle;
    Ok(old)
}

pub fn set_capture(thread: &UserThread, handle: u32) -> Result {
    let mut desktop = DESKTOP.lock();
    if handle != 0 && desktop.window(handle)?.thread != thread.id {
        return Err(Status::ACCESS_DENIED);
    }
    let old = core::mem::replace(&mut desktop.capture, handle);
    if old != handle && desktop.find(old).is_some_and(|w| w.thread != thread.id) {
        desktop.notify(old, CAPTURE_LOST, handle);
    }
    Ok(())
}

pub fn state(thread: &UserThread) -> InputState {
    let desktop = DESKTOP.lock();
    let queue = desktop.queues.get(&thread.id);
    let capture = desktop.find(desktop.capture);
    InputState {
        focus: queue.map_or(0, |queue| queue.focus) as u64,
        active: queue.map_or(0, |queue| queue.active) as u64,
        capture: capture
            .filter(|window| window.thread == thread.id)
            .map_or(0, |window| window.handle) as u64,
        foreground: desktop.foreground as u64,
        x: desktop.pointer.0,
        y: desktop.pointer.1,
        width: desktop.canvas.width as u32,
        height: desktop.canvas.height as u32,
    }
}

pub fn keys(thread: &UserThread, now: bool) -> [u8; 256] {
    let desktop = DESKTOP.lock();
    match desktop.queues.get(&thread.id) {
        Some(queue) if !now => queue.keys,
        _ => desktop.keys,
    }
}

pub fn set_cursor(shape: u32) {
    let shape = Pointer::Shape(shape.min(cursor::LAST));
    DESKTOP.lock().set_shape(shape);
}

/// Lo más grande que puede ser un puntero dibujado por un programa.
pub const LARGEST_CURSOR: i32 = 256;

pub fn set_cursor_image(pixels: Vec<u32>, size: (i32, i32), hot: (i32, i32), steps: Vec<[u32; 2]>) {
    let hot = (hot.0.clamp(0, size.0 - 1), hot.1.clamp(0, size.1 - 1));
    DESKTOP.lock().set_shape(Pointer::Picture {
        pixels,
        size,
        hot,
        steps,
    });
}

/// Un atajo para todo el sistema. Dos programas no pueden tener el mismo.
pub fn add_hot_key(thread: &UserThread, window: u32, id: u32, with: u32, key: u16) -> Result {
    let mut desktop = DESKTOP.lock();
    let mut owner = thread.id;
    if window != 0 {
        owner = desktop.owned(thread, window)?.thread;
    }
    let same = |one: &HotKey| one.key == key && (one.with ^ with) & with_key::ALL == 0;
    if desktop.hot_keys.iter().any(same) {
        return Err(Status::OBJECT_NAME_COLLISION);
    }
    desktop.queue(owner);
    desktop.hot_keys.push(HotKey {
        thread: owner,
        window,
        id,
        with,
        key,
    });
    HAS_HOT_KEYS.store(true, Relaxed);
    Ok(())
}

pub fn remove_hot_key(thread: &UserThread, window: u32, id: u32) -> Result {
    let mut desktop = DESKTOP.lock();
    if window != 0 {
        desktop.owned(thread, window)?;
    }
    let is_it = |one: &HotKey| {
        one.window == window && one.id == id && (window != 0 || one.thread == thread.id)
    };
    if !desktop.hot_keys.iter().any(is_it) {
        return Err(Status::NOT_FOUND);
    }
    desktop.remove_hot_keys(is_it);
    Ok(())
}

pub fn move_cursor(x: i32, y: i32) {
    if desktop::is_ready() {
        DESKTOP.lock().move_pointer(x, y);
    }
}

pub fn children(handle: u32) -> Result<Vec<u32>> {
    let desktop = DESKTOP.lock();
    Ok(match handle {
        0 => desktop.top.clone(),
        _ => desktop.window(handle)?.children.clone(),
    })
}

pub fn from_point(x: i32, y: i32) -> u32 {
    DESKTOP.lock().at(x, y)
}

/// Si el programa de una ventana ha dejado de atenderla: lleva un rato sin mirar sus
/// mensajes y tampoco los está esperando.
pub fn is_hung(handle: u32) -> Result<bool> {
    const PATIENCE: u64 = 5 * scheduler::TICKS_PER_SECOND;
    let (thread, signal) = {
        let mut desktop = DESKTOP.lock();
        let thread = desktop.window(handle)?.thread;
        (thread, desktop.queue(thread).signal.clone())
    };
    let late = scheduler::ticks().saturating_sub(signal.seen.load(Relaxed)) >= PATIENCE;
    // Uno al que se ha mandado parar no va a atender nada, aunque estuviera esperando.
    let attends = || {
        let suspended = scheduler::find(thread).is_some_and(|thread| thread.is_suspended());
        !suspended && scheduler::is_waiting(thread, signal.key())
    };
    Ok(late && !attends())
}

pub fn signal(thread: &UserThread) -> Arc<Signal> {
    DESKTOP.lock().queue(thread.id).signal.clone()
}

pub fn character(thread: &UserThread, lparam: u64) -> u16 {
    let mut desktop = DESKTOP.lock();
    let characters = &mut desktop.queue(thread.id).characters;
    let same = |&(other, _): &(u64, u16)| same_key(other, lparam);
    let at = characters.iter().position(same);
    at.and_then(|at| characters.remove(at)).map_or(0, |c| c.1)
}

pub fn track(thread: &UserThread, handle: u32, on: bool) -> Result {
    let mut desktop = DESKTOP.lock();
    desktop.owned(thread, handle)?;
    let hovered = desktop.hovered == handle;
    let left = desktop.message(handle, message::MOUSE_LEAVE, 0, 0);
    let queue = desktop.queue(thread.id);
    queue.tracked = if on && hovered { handle } else { 0 };
    if on && !hovered {
        // Ya se había ido.
        queue.posted.push_back(left);
        queue.signal.set();
    }
    Ok(())
}

pub fn set_layer(thread: &UserThread, handle: u32, alpha: u32, key: u32, flags: u32) -> Result {
    let mut desktop = DESKTOP.lock();
    let window = desktop.owned(thread, handle)?;
    let has_alpha = flags & (operation::LAYER_ALPHA | operation::LAYER_PIXELS) != 0;
    window.layer = Layer {
        flags,
        alpha: if has_alpha { alpha.min(255) } else { 255 },
        key: key & 0xFF_FFFF,
    };
    // Estas llevan lo dibujado en la misma llamada.
    window.blank &= flags & operation::LAYER_PIXELS == 0;
    desktop.redraw(handle);
    Ok(())
}

/// Recorta la ventana. Sin forma, se ve entera.
pub fn set_region(thread: &UserThread, handle: u32, region: Option<Vec<Rect>>) -> Result {
    let mut desktop = DESKTOP.lock();
    desktop.owned(thread, handle)?.region = region;
    desktop.redraw(handle);
    Ok(())
}

pub fn set_margin(thread: &UserThread, handle: u32, margin: i32) -> Result {
    let mut desktop = DESKTOP.lock();
    desktop.owned(thread, handle)?.margin = margin.clamp(0, 64);
    desktop.redraw(handle);
    Ok(())
}

pub fn set_parent(thread: &UserThread, handle: u32, parent: u32) -> Result {
    let mut desktop = DESKTOP.lock();
    if parent != 0 {
        desktop.window(parent)?;
        if desktop.is_inside(parent, handle) {
            return Err(Status::INVALID_PARAMETER);
        }
    }
    desktop.redraw(handle);
    let old = desktop.owned(thread, handle)?.parent;
    desktop.siblings(old).retain(|&other| other != handle);
    desktop.window_mut(handle)?.parent = parent;
    desktop.insert(handle, Placement::TOP);
    desktop.redraw(handle);
    Ok(())
}

pub fn set_clipboard(format: u32, data: Vec<u8>) {
    let mut desktop = DESKTOP.lock();
    desktop.clipboard_changes += 1;
    if format == 0 {
        desktop.clipboard.clear();
        return;
    }
    desktop.clipboard.retain(|(other, _)| *other != format);
    desktop.clipboard.push((format, data));
}

pub fn clipboard(format: u32) -> Option<Vec<u8>> {
    let desktop = DESKTOP.lock();
    let found = desktop.clipboard.iter().find(|(other, _)| *other == format);
    found.map(|(_, data)| data.clone())
}

/// La ventana que ve los cambios, tras poner otra si se da. Cero es ninguna.
pub fn clipboard_viewer(new: Option<u32>) -> Result<u32> {
    let mut desktop = DESKTOP.lock();
    let old = desktop.clipboard_viewer;
    if let Some(new) = new {
        if new != 0 {
            desktop.window(new)?;
        }
        desktop.clipboard_viewer = new;
    }
    Ok(old)
}

pub fn clipboard_formats() -> (Vec<u32>, u32) {
    let desktop = DESKTOP.lock();
    let formats = desktop.clipboard.iter().map(|(format, _)| *format);
    (formats.collect(), desktop.clipboard_changes)
}

/// Qué clases de mensajes tiene un hilo, con los valores de `GetQueueStatus`.
pub fn queue_status(thread: &UserThread) -> u32 {
    const KEY: u32 = 0x01;
    const MOUSE_MOVE: u32 = 0x02;
    const MOUSE_BUTTON: u32 = 0x04;
    const POSTED: u32 = 0x08;
    const TIMER: u32 = 0x10;
    const PAINT: u32 = 0x20;
    const SENT: u32 = 0x40;
    let desktop = DESKTOP.lock();
    let Some(queue) = desktop.queues.get(&thread.id) else {
        return 0;
    };
    let mut status = 0;
    for (message, _) in &queue.input {
        status |= match message.message {
            message::MOUSE_MOVE => MOUSE_MOVE,
            other if (message::MOUSE_FIRST..=message::MOUSE_LAST).contains(&other) => MOUSE_BUTTON,
            _ => KEY,
        };
    }
    for (present, bit) in [
        (!queue.posted.is_empty() || queue.quit.is_some(), POSTED),
        (queue.timers.iter().any(|timer| timer.due), TIMER),
        (desktop.unpainted(thread.id, &|_| true).is_some(), PAINT),
        (!queue.sent.is_empty(), SENT),
    ] {
        if present {
            status |= bit;
        }
    }
    status
}
