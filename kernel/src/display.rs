//! The screen: which size it has, which way it is turned, and the colors it is shown with.
//!
//! The bootloader leaves one mode set. Only the cards of VirtualBox, QEMU and Bochs can change it
//! afterwards, through two ports they share; with any other one, that mode is the only one. One of
//! those of VirtualBox says it is from VMware, but it also has those ports.

use crate::arch::pci::{self, Device};
use crate::arch::port::{inl, inw, outw};
use crate::desktop::Canvas;
use crate::inventory;
use crate::memory::paging::{self, NO_EXECUTE, WRITE, WRITE_COMBINING};
use crate::memory::{DISPLAY_BASE, PAGE_SIZE, frames};
use crate::sync::Mutex;
use crate::{console, desktop, direct, kept, limine, println, radeon, window};
use alloc::vec::Vec;
use comun::nt::Status;
use comun::window::{DisplayColors, DisplayMode, display};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

type Result<T = ()> = core::result::Result<T, Status>;

const NAME: &str = "pantalla";

/// The widths go in steps of eight.
const SIZES: [(u32, u32); 22] = [
    (640, 480),
    (800, 600),
    (1024, 768),
    (1152, 864),
    (1280, 720),
    (1280, 800),
    (1280, 960),
    (1280, 1024),
    (1360, 768),
    (1440, 900),
    (1600, 900),
    (1600, 1200),
    (1680, 1050),
    (1920, 1080),
    (1920, 1200),
    (2048, 1152),
    (2240, 1400),
    (2560, 1080),
    (2560, 1440),
    (2560, 1600),
    (3440, 1440),
    (3840, 2160),
];
/// More is never needed for one of those.
const MOST_MEMORY: u64 = 3840 * 2160 * 4;

/// `VBE_DISPI`, the registers of those cards.
mod card {
    pub const INDEX: u16 = 0x1CE;
    pub const DATA: u16 = 0x1CF;

    pub const ID: u16 = 0;
    pub const WIDTH: u16 = 1;
    pub const HEIGHT: u16 = 2;
    pub const BITS: u16 = 3;
    pub const ENABLE: u16 = 4;
    pub const LINE_WIDTH: u16 = 6;
    pub const X: u16 = 8;
    pub const Y: u16 = 9;
    /// In blocks of 64 KiB, and not in VirtualBox.
    pub const MEMORY: u16 = 10;

    pub const ON: u16 = 1;
    /// All its memory in a row, and not through a window.
    pub const LINEAR: u16 = 0x40;
}

const VIRTUALBOX: (u16, u16) = (0x80EE, 0xBEEF);
const BOCHS: (u16, u16) = (0x1234, 0x1111);
const VMWARE: (u16, u16) = (0x15AD, 0x0405);

fn read(register: u16) -> u16 {
    // SAFETY: only what belongs to a card that has been found is read, with the lock held.
    unsafe {
        outw(card::INDEX, register);
        inw(card::DATA)
    }
}

fn write(register: u16, value: u16) {
    // SAFETY: as in `read`. The card only changes what it shows.
    unsafe {
        outw(card::INDEX, register);
        outw(card::DATA, value);
    }
}

/// What the lines of the screen are like, which is also needed when nothing else works.
#[derive(Clone, Copy)]
pub struct Lines {
    pub address: *mut u8,
    pub width: u32,
    pub height: u32,
    pub pitch: usize,
}

/// The current ones: the address, the width and the height, and the bytes per line.
static LINES: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

pub fn lines() -> Lines {
    let [address, size, pitch] = LINES.each_ref().map(|part| part.load(Relaxed));
    Lines {
        address: address as *mut u8,
        width: size as u32,
        height: (size >> 32) as u32,
        pitch: pitch as usize,
    }
}

fn set_lines(lines: &Lines) {
    let size = (lines.height as u64) << 32 | lines.width as u64;
    let parts = [lines.address as u64, size, lines.pitch as u64];
    for (target, part) in LINES.iter().zip(parts) {
        target.store(part, Relaxed);
    }
}

struct Display {
    /// The sizes that can be set, without turning. Empty if there is no screen.
    sizes: Vec<(u32, u32)>,
    mode: DisplayMode,
    /// What is set at power-on.
    chosen: DisplayMode,
    /// The one for the window of the virtual machine, which takes the place of the chosen one until
    /// another is chosen. Its size may be any.
    followed: Option<DisplayMode>,
    /// What the card has, or zero if it cannot change its mode.
    memory: u64,
    /// It is the driver of the graphics card that changes it.
    is_of_driver: bool,
    colors: DisplayColors,
    /// What programs ask for with `SetDeviceGammaRamp`.
    ramp: Option<Vec<u16>>,
    /// The process whose mode only lasts as long as it does.
    borrower: Option<u64>,
}

static DISPLAY: Mutex<Display> = Mutex::new(Display {
    sizes: Vec::new(),
    mode: DisplayMode::NONE,
    chosen: DisplayMode::NONE,
    followed: None,
    memory: 0,
    is_of_driver: false,
    colors: DisplayColors::PLAIN,
    ramp: None,
    borrower: None,
});
/// What there is on disk. It is held while writing.
static ON_DISK: Mutex<Option<(DisplayMode, DisplayColors)>> = Mutex::new(None);

/// The memory of a card that can change its mode, and where it is.
fn find_card() -> Option<(u64, u64)> {
    let is_known = |device: &Device| [VIRTUALBOX, BOCHS, VMWARE].contains(&device.id());
    let device = pci::devices().find(is_known)?;
    if !(0xB0C0..=0xB0C5).contains(&read(card::ID)) {
        return None;
    }
    let size = match device.id() {
        // SAFETY: reading the four bytes together only says how much memory it has.
        VIRTUALBOX | VMWARE => (unsafe { inl(card::DATA) }) as u64,
        _ => (read(card::MEMORY) as u64) << 16,
    };
    inventory::attach(device, "display");
    // The first region of the VMware one is that of its own ports.
    let region = (device.id() == VMWARE) as u8;
    Some((
        device.memory(region)?,
        size.min(MOST_MEMORY) & !(PAGE_SIZE - 1),
    ))
}

/// Records the mode there is and those there could be. The screen is that of the bootloader.
pub fn init(width: u32, height: u32) -> core::result::Result<(), crate::memory::OutOfMemory> {
    let mut sizes = Vec::from([(width, height)]);
    let mut memory = 0;
    // The driver of the graphics card will change it.
    let card = find_card().filter(|_| !limine::has(radeon::SCREEN));
    if let Some((physical, size)) = card {
        for offset in (0..size).step_by(PAGE_SIZE as usize) {
            paging::map(
                paging::current_root(),
                DISPLAY_BASE + offset,
                physical + offset,
                WRITE | NO_EXECUTE | WRITE_COMBINING,
            )?;
        }
        let fits = |&(width, height): &(u32, u32)| (width * height * 4) as u64 <= size;
        sizes.extend(SIZES.iter().copied().filter(fits));
        sizes.sort();
        sizes.dedup();
        memory = size;
    }
    let mut display = DISPLAY.lock();
    display.sizes = sizes;
    display.memory = memory;
    display.mode = DisplayMode {
        width,
        height,
        turn: 0,
    };
    display.chosen = display.mode;
    Ok(())
}

/// Sets what there was the last time. The disk has to be there already.
pub fn restore() {
    let Some((mode, colors)) = kept::read(NAME).and_then(|numbers| parse(&numbers)) else {
        return;
    };
    *ON_DISK.lock() = Some((mode, colors));
    if limine::has(radeon::SCREEN) {
        // `take_over` will set it: the driver that can do it has not started yet.
        DISPLAY.lock().chosen = mode;
    }
    _ = set_colors(colors);
    // The card may be another one, without that mode.
    let mut display = DISPLAY.lock();
    if display.change(mode).is_ok() {
        display.chosen = mode;
    }
}

fn parse(numbers: &[u32]) -> Option<(DisplayMode, DisplayColors)> {
    let (&mode, rest) = numbers.split_first_chunk()?;
    let colors = DisplayColors::from_numbers(*rest.first_chunk()?);
    let [width, height, turn] = mode;
    let mode = DisplayMode {
        width,
        height,
        turn,
    };
    colors.is_valid().then_some((mode, colors))
}

/// Writes what has been chosen, if it is not what is on disk.
pub fn save() {
    let now = {
        let display = DISPLAY.lock();
        (display.chosen, display.colors)
    };
    let mut on_disk = ON_DISK.lock();
    // Those who have never chosen anything do not need the file.
    if now.0 == DisplayMode::NONE || *on_disk == Some(now) {
        return;
    }
    let mut numbers = Vec::from([now.0.width, now.0.height, now.0.turn]);
    numbers.extend(now.1.numbers());
    if kept::write(NAME, &numbers).is_ok() {
        *on_disk = Some(now);
    }
}

impl Display {
    fn has(&self, mode: &DisplayMode) -> bool {
        let size = mode.unturned();
        let is_followed = |followed: DisplayMode| followed.unturned() == size;
        mode.turn < 4 && (self.sizes.contains(&size) || self.followed.is_some_and(is_followed))
    }

    /// What there is when no program has changed it for itself.
    fn usual(&self) -> DisplayMode {
        self.followed.unwrap_or(self.chosen)
    }

    fn change(&mut self, mode: DisplayMode) -> Result {
        if !self.has(&mode) {
            return Err(Status::NOT_SUPPORTED);
        }
        if mode == self.mode {
            return Ok(());
        }
        self.set(mode, self.mode.unturned())
    }

    /// Sets that mode, when the size of the card is `old`.
    fn set(&mut self, mode: DisplayMode, old: (u32, u32)) -> Result {
        // The canvas and the console need as much as the screen, and the old ones are still there.
        let bytes = mode.width as u64 * mode.height as u64 * 4;
        if frames::stats().0 as u64 * PAGE_SIZE < bytes * 3 {
            return Err(Status::NO_MEMORY);
        }
        let (width, height) = mode.unturned();
        let is_of_driver = self.is_of_driver;
        let set_card = |width, height| match is_of_driver {
            true => radeon::resize_screen(width, height).ok_or(Status::NOT_SUPPORTED),
            false => set_card(width, height),
        };
        let change = |canvas: &mut Canvas| {
            if (width, height) != old {
                set_lines(&set_card(width, height).or_else(|error| {
                    // It stays as it was.
                    set_card(old.0, old.1).map(|lines| set_lines(&lines))?;
                    Err(error)
                })?);
            }
            *canvas = Canvas::new(&mode, lines(), canvas);
            Ok(())
        };
        direct::without(|| window::change_canvas(change))?;
        self.mode = mode;
        console::fit(mode.width as usize, mode.height as usize);
        window::display_changed(mode.width, mode.height);
        Ok(())
    }

    /// What each level of each color becomes, or nothing if they stay the same.
    fn table(&self) -> Option<Vec<[u8; 256]>> {
        let parts = self.colors.parts();
        if self.ramp.is_none() && parts == [DisplayColors::WHOLE; 3] {
            return None;
        }
        let level = |color: usize, at: usize| {
            let level = match &self.ramp {
                Some(ramp) => ramp[color * 256 + at] as u32,
                None => at as u32 * 0x101,
            };
            (level as u64 * parts[color] as u64 / DisplayColors::WHOLE as u64 >> 8) as u8
        };
        let table = (0..3).map(|color| core::array::from_fn(|at| level(color, at)));
        Some(table.collect())
    }

    fn show_colors(&self) {
        let table = self.table();
        _ = window::change_canvas(|canvas| {
            canvas.table = table;
            Ok(())
        });
    }
}

/// Changes the mode of the card. The size is one of those of the list.
fn set_card(width: u32, height: u32) -> Result<Lines> {
    write(card::ENABLE, 0);
    write(card::WIDTH, width as u16);
    write(card::HEIGHT, height as u16);
    write(card::BITS, 32);
    write(card::ENABLE, card::ON | card::LINEAR);
    write(card::LINE_WIDTH, width as u16);
    write(card::X, 0);
    write(card::Y, 0);
    let line = read(card::LINE_WIDTH) as u32;
    let now = (read(card::WIDTH) as u32, read(card::HEIGHT) as u32);
    if now != (width, height) || line < width || read(card::BITS) != 32 {
        return Err(Status::NOT_SUPPORTED);
    }
    Ok(Lines {
        address: DISPLAY_BASE as *mut u8,
        width,
        height,
        pitch: line as usize * 4,
    })
}

/// The screen passes from the bootloader to the driver of the graphics card, which has just started, with
/// the mode that was chosen if it can have it. If it fails, it stays as it was.
pub fn take_over() {
    const NOTHING: (u32, u32) = (0, 0);
    let mut sizes = radeon::screen_sizes();
    let Some(&(width, height)) = sizes.first() else {
        println!("Radeon: no hay ninguna pantalla");
        return;
    };
    if desktop::shifts() != [16, 8, 0] || !desktop::is_ready() {
        println!("Radeon: la pantalla se queda como estaba");
        return;
    }
    let preferred = DisplayMode {
        width,
        height,
        turn: 0,
    };
    sizes.sort();
    let is_saved = ON_DISK.lock().is_some();
    let mut display = DISPLAY.lock();
    let before = core::mem::replace(&mut display.sizes, sizes);
    display.is_of_driver = true;
    display.followed = None;
    let has = |mode: &DisplayMode| display.has(mode);
    let saved = is_saved.then_some(display.chosen);
    let mode = saved.filter(has).unwrap_or(preferred);
    if display.set(mode, NOTHING).is_err() {
        display.sizes = before;
        display.is_of_driver = false;
        println!("Radeon: la pantalla no cambia");
        return;
    }
    display.memory = 0;
    display.chosen = mode;
    let count = display.sizes.len();
    drop(display);
    println!(
        "Radeon: pantalla de {}x{}, {count} tamaños",
        mode.width, mode.height
    );
}

/// The first one, before there is anything else.
pub fn set_first() {
    if let Some(fb) = limine::framebuffer() {
        set_lines(&Lines {
            address: fb.address,
            width: fb.width as u32,
            height: fb.height as u32,
            pitch: fb.pitch as usize,
        });
    }
}

/// The current mode and those that can be set turned like that one.
pub fn modes() -> (DisplayMode, Vec<[u32; 2]>) {
    let display = DISPLAY.lock();
    let turn = display.mode.turn;
    let mut sizes = display.sizes.clone();
    if let Some(followed) = display.followed {
        sizes.push(followed.unturned());
        sizes.sort();
        sizes.dedup();
    }
    let sizes = sizes.into_iter().map(|(width, height)| match turn % 2 {
        0 => [width, height],
        _ => [height, width],
    });
    (display.mode, sizes.collect())
}

/// Takes the size of the window of the virtual machine, turned as it was. If a program has changed
/// the mode for itself, when it ends.
pub fn follow(width: u32, height: u32) {
    const LEAST: (u32, u32) = SIZES[0];
    // The card needs widths in steps of eight.
    let (width, height) = (width.max(LEAST.0) & !7, height.max(LEAST.1));
    let mut display = DISPLAY.lock();
    if width as u64 * height as u64 * 4 > display.memory {
        return;
    }
    let turn = display.usual().turn;
    let (width, height) = match turn % 2 {
        0 => (width, height),
        _ => (height, width),
    };
    let mode = DisplayMode {
        width,
        height,
        turn,
    };
    let old = display.followed.replace(mode);
    if display.borrower.is_none() && display.change(mode).is_err() {
        display.followed = old;
    }
}

/// Changes the mode, as `flags` says. Without one, goes back to the usual one.
pub fn set_mode(process: u64, mode: Option<DisplayMode>, flags: u32) -> Result {
    let mut display = DISPLAY.lock();
    let mode = mode.unwrap_or(display.usual());
    if !display.has(&mode) {
        return Err(Status::NOT_SUPPORTED);
    }
    if flags & display::SET != 0 {
        display.change(mode)?;
        display.borrower = (flags & display::BORROW != 0).then_some(process);
    }
    if flags & display::SAVE != 0 {
        display.followed = None;
        if display.chosen != mode {
            display.chosen = mode;
            kept::changed();
        }
    }
    Ok(())
}

/// If the process that ends had changed the mode for itself, goes back to the chosen one.
pub fn process_ended(process: u64) {
    let mut display = DISPLAY.lock();
    if display.borrower == Some(process) {
        display.borrower = None;
        let usual = display.usual();
        _ = display.change(usual);
    }
}

pub fn colors() -> DisplayColors {
    DISPLAY.lock().colors
}

pub fn set_colors(colors: DisplayColors) -> Result {
    if !colors.is_valid() {
        return Err(Status::INVALID_PARAMETER);
    }
    let mut display = DISPLAY.lock();
    if display.colors != colors {
        display.colors = colors;
        display.show_colors();
        kept::changed();
    }
    Ok(())
}

/// The one that programs have set, if there is any.
pub fn ramp() -> Option<Vec<u16>> {
    DISPLAY.lock().ramp.clone()
}

/// 256 levels of each color. Those of the plain one are the same as not having any.
pub fn set_ramp(ramp: Vec<u16>) {
    let mut levels = ramp.iter().enumerate();
    let is_plain = levels.all(|(at, &level)| level >> 8 == (at % 256) as u16);
    let mut display = DISPLAY.lock();
    display.ramp = (!is_plain).then_some(ramp);
    display.show_colors();
}
