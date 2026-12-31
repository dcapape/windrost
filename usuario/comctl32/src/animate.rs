//! Animations (`SysAnimate32`): AVI films without sound, uncompressed or compressed with `BI_RLE8`,
//! which are the ones the Windows control accepts.

use crate::base::{
    Control, client, dispatch, id_of, parent_of, read_text, redraw, send, shared, state, style_of,
};
use crate::draw::{fill, paint, parent_back, theme};
use crate::images::blit;
use crate::native::*;
use alloc::vec::Vec;

mod acm {
    pub const OPEN_NARROW: u32 = 0x464;
    pub const PLAY: u32 = 0x465;
    pub const STOP: u32 = 0x466;
    pub const OPEN: u32 = 0x467;
    pub const IS_PLAYING: u32 = 0x468;
}

mod style {
    pub const CENTER: u32 = 1;
    pub const TRANSPARENT: u32 = 2;
    pub const AUTO_PLAY: u32 = 4;
}

/// Notifications, through `WM_COMMAND`.
const STARTED: u64 = 1;
const STOPPED: u64 = 2;

const TICK: u64 = 1;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FindResourceW(module: u64, name: u64, kind: u64) -> u64;
    fn LoadResource(module: u64, resource: u64) -> u64;
    fn LockResource(data: u64) -> *const u16;
    fn SizeofResource(module: u64, resource: u64) -> u32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: u64,
        how: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn GetFileSizeEx(file: u64, size: *mut i64) -> i32;
    fn ReadFile(file: u64, target: *mut u8, size: u32, read: *mut u32, overlapped: u64) -> i32;
    fn CloseHandle(handle: u64) -> i32;
}

/// An open film.
struct Movie {
    bytes: Vec<u8>,
    /// Where each frame is and how much it takes.
    frames: Vec<(usize, usize)>,
    width: i32,
    height: i32,
    /// The first row is the top one.
    is_top_down: bool,
    depth: usize,
    is_packed: bool,
    palette: Vec<u32>,
    frame_ms: u32,
}

struct Animation {
    movie: Option<Movie>,
    /// The pixels of the frame being shown: the compressed ones only say what changes.
    pixels: Vec<u32>,
    shown: usize,
    /// The frames that are repeated, and how many times are left; -1, endlessly.
    first: usize,
    last: usize,
    left: i32,
    is_playing: bool,
}

pub unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    unsafe { dispatch::<Animation>(window, message, w, l) }
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    let part = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(part.try_into().ok()?))
}

fn half(bytes: &[u8], at: usize) -> Option<u16> {
    let part = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes(part.try_into().ok()?))
}

/// The chunks of a RIFF file: their name and between which bytes their content is.
fn chunks(bytes: &[u8], start: usize, end: usize) -> Vec<([u8; 4], usize, usize)> {
    let end = end.min(bytes.len());
    let mut found = Vec::new();
    let mut at = start;
    while at + 8 <= end {
        let Some(size) = number(bytes, at + 4) else {
            break;
        };
        let name = [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]];
        let inside = at + 8;
        let last = inside.saturating_add(size as usize).min(end);
        found.push((name, inside, last));
        // They always start at an even byte.
        at = last + (size as usize & 1);
    }
    found
}

impl Movie {
    fn read(bytes: Vec<u8>) -> Option<Self> {
        const STREAM_FORMAT: [u8; 4] = *b"strf";
        const RUN_LENGTH: u32 = 1;
        const MOST_SIDE: i32 = 8192;
        if bytes.get(..4)? != b"RIFF" || bytes.get(8..12)? != b"AVI " {
            return None;
        }
        let mut frames = Vec::new();
        let mut frame_ms = 0;
        let mut format = None;
        for (name, start, end) in chunks(&bytes, 12, bytes.len()) {
            if &name != b"LIST" || start + 4 > end {
                continue;
            }
            match &bytes[start..start + 4] {
                b"hdrl" => {
                    for (name, start, end) in chunks(&bytes, start + 4, end) {
                        if &name == b"avih" {
                            frame_ms = number(&bytes, start)? / 1000;
                        }
                        if &name != b"LIST" {
                            continue;
                        }
                        let parts = chunks(&bytes, start + 4, end);
                        let kind = parts.iter().find(|part| &part.0 == b"strh")?.1;
                        // Only those without sound are played.
                        if bytes.get(kind..kind + 4)? != b"vids" || format.is_some() {
                            return None;
                        }
                        let part = parts.iter().find(|part| part.0 == STREAM_FORMAT)?;
                        format = Some((part.1, part.2));
                    }
                }
                b"movi" => {
                    for (name, start, end) in chunks(&bytes, start + 4, end) {
                        // They may come in groups.
                        let group = match &name == b"LIST" {
                            true => chunks(&bytes, start + 4, end),
                            false => alloc::vec![(name, start, end)],
                        };
                        frames.extend(
                            group
                                .into_iter()
                                .filter(|(name, ..)| matches!(name[2..], [b'd', b'b' | b'c']))
                                .map(|(_, start, end)| (start, end)),
                        );
                    }
                }
                _ => {}
            }
        }
        let (start, end) = format?;
        let header = number(&bytes, start)? as usize;
        let width = number(&bytes, start + 4)? as i32;
        let signed_height = number(&bytes, start + 8)? as i32;
        let depth = half(&bytes, start + 14)? as usize;
        let compression = number(&bytes, start + 16)?;
        let height = signed_height.checked_abs()?;
        let is_packed = compression == RUN_LENGTH;
        let fits = (1..=MOST_SIDE).contains(&width) && (1..=MOST_SIDE).contains(&height);
        if !fits
            || frames.is_empty()
            || !matches!(depth, 1 | 4 | 8 | 16 | 24 | 32)
            || compression > RUN_LENGTH
            || is_packed && depth != 8
        {
            return None;
        }
        let mut palette = Vec::new();
        if depth <= 8 {
            let count = match number(&bytes, start + 32)? {
                0 => 1 << depth,
                count => count.min(1 << depth) as usize,
            };
            for at in 0..count {
                let place = start.checked_add(header)?.checked_add(at * 4)?;
                if place + 4 > end {
                    break;
                }
                palette.push(number(&bytes, place)? | 0xFF00_0000);
            }
        }
        Some(Self {
            bytes,
            frames,
            width,
            height,
            is_top_down: signed_height < 0,
            depth,
            is_packed,
            palette,
            frame_ms: frame_ms.max(10),
        })
    }

    fn color(&self, index: u8) -> u32 {
        let found = self.palette.get(index as usize).copied();
        found.unwrap_or(0xFF00_0000)
    }

    /// Puts a frame on top of the previous one.
    fn decode(&self, frame: usize, pixels: &mut [u32]) {
        let Some(data) = self
            .frames
            .get(frame)
            .and_then(|&(start, end)| self.bytes.get(start..end))
        else {
            return;
        };
        if self.is_packed {
            return self.unpack(data, pixels);
        }
        let (width, height) = (self.width as usize, self.height as usize);
        // Rows take multiples of four bytes.
        let stride = (width * self.depth).div_ceil(32) * 4;
        for (row, line) in data.chunks_exact(stride).take(height).enumerate() {
            let y = if self.is_top_down {
                row
            } else {
                height - 1 - row
            };
            let target = &mut pixels[y * width..(y + 1) * width];
            for (x, pixel) in target.iter_mut().enumerate() {
                *pixel = match self.depth {
                    32 => u32::from_le_bytes([line[x * 4], line[x * 4 + 1], line[x * 4 + 2], 255]),
                    24 => u32::from_le_bytes([line[x * 3], line[x * 3 + 1], line[x * 3 + 2], 255]),
                    16 => {
                        let value = u16::from_le_bytes([line[x * 2], line[x * 2 + 1]]) as u32;
                        let wide = |part: u32| (part & 31) * 255 / 31;
                        0xFF00_0000 | wide(value >> 10) << 16 | wide(value >> 5) << 8 | wide(value)
                    }
                    depth => {
                        let shift = 8 - depth - x * depth % 8;
                        let index = line[x * depth / 8] >> shift & (0xFF >> (8 - depth));
                        self.color(index)
                    }
                };
            }
        }
    }

    /// `BI_RLE8`: pairs of how many and which, with zero for the rest.
    fn unpack(&self, data: &[u8], pixels: &mut [u32]) {
        const LINE_END: u8 = 0;
        const FRAME_END: u8 = 1;
        const MOVE: u8 = 2;
        let (width, height) = (self.width as usize, self.height as usize);
        let (mut x, mut row, mut at) = (0usize, 0usize, 0usize);
        let mut put = |x: usize, row: usize, index: u8| {
            if x < width && row < height {
                let y = if self.is_top_down {
                    row
                } else {
                    height - 1 - row
                };
                pixels[y * width + x] = self.color(index);
            }
        };
        while let Some(&[count, value]) = data.get(at..at + 2) {
            at += 2;
            match (count, value) {
                (0, LINE_END) => (x, row) = (0, row + 1),
                (0, FRAME_END) => return,
                (0, MOVE) => {
                    let Some(&[right, up]) = data.get(at..at + 2) else {
                        return;
                    };
                    at += 2;
                    (x, row) = (x + right as usize, row + up as usize);
                }
                (0, count) => {
                    let Some(own) = data.get(at..at + count as usize) else {
                        return;
                    };
                    for &index in own {
                        put(x, row, index);
                        x += 1;
                    }
                    at += (count as usize).next_multiple_of(2);
                }
                (count, index) => {
                    for _ in 0..count {
                        put(x, row, index);
                        x += 1;
                    }
                }
            }
        }
    }
}

/// The bytes of an `AVI` resource or of a file.
unsafe fn load(module: u64, name: u64, narrow: bool) -> Option<Vec<u8>> {
    let is_number = name >> 16 == 0;
    // SAFETY: the caller guarantees it.
    let mut text = match is_number {
        true => Vec::new(),
        false => unsafe { read_text(name, narrow) },
    };
    text.push(0);
    let own = if is_number {
        name
    } else {
        text.as_ptr() as u64
    };
    let kind = crate::base::wide("AVI");
    // SAFETY: the texts are valid during the calls, and the resource measures what is stated.
    unsafe {
        let resource = FindResourceW(module, own, kind.as_ptr() as u64);
        if resource != 0 {
            let size = SizeofResource(module, resource) as usize;
            let data = LockResource(LoadResource(module, resource)).cast::<u8>();
            return (!data.is_null()).then(|| core::slice::from_raw_parts(data, size).to_vec());
        }
    }
    if is_number { None } else { read_file(&text) }
}

/// A whole file. The name carries its null.
fn read_file(name: &[u16]) -> Option<Vec<u8>> {
    const READ: u32 = 0x8000_0000;
    const SHARE_READ: u32 = 1;
    const EXISTING: u32 = 3;
    const MOST: i64 = 256 << 20;
    const INVALID: u64 = -1i64 as u64;
    // SAFETY: the pointers are valid, and what fits is read.
    unsafe {
        let file = CreateFileW(name.as_ptr(), READ, SHARE_READ, 0, EXISTING, 0, 0);
        if file == INVALID {
            return None;
        }
        let (mut size, mut read) = (0, 0);
        let mut bytes = Vec::new();
        let mut is_whole = GetFileSizeEx(file, &mut size) != 0 && (0..=MOST).contains(&size);
        if is_whole {
            bytes = alloc::vec![0u8; size as usize];
            let target = bytes.as_mut_ptr();
            is_whole = ReadFile(file, target, size as u32, &mut read, 0) != 0;
        }
        CloseHandle(file);
        (is_whole && read as i64 == size).then_some(bytes)
    }
}

fn tell(window: u64, code: u64) {
    let id = id_of(window) as u16 as u64;
    send(parent_of(window), wm::COMMAND, code << 16 | id, window);
}

fn stop(window: u64) {
    if let Some(animation) = state::<Animation>(window)
        && core::mem::take(&mut animation.is_playing)
    {
        // SAFETY: no lleva punteros.
        unsafe { KillTimer(window, TICK) };
        tell(window, STOPPED);
    }
}

/// Moves to a frame. The compressed ones are rebuilt from the beginning if it is an earlier one.
fn show(window: u64, frame: usize) {
    let Some(animation) = state::<Animation>(window) else {
        return;
    };
    let Some(movie) = &animation.movie else {
        return;
    };
    let from = match () {
        _ if !movie.is_packed => frame,
        _ if frame > animation.shown => animation.shown + 1,
        _ => 0,
    };
    for frame in from..=frame {
        movie.decode(frame, &mut animation.pixels);
    }
    animation.shown = frame;
    redraw(window);
}

fn play(window: u64, times: i32, from: u16, to: u16) -> bool {
    stop(window);
    let Some(animation) = state::<Animation>(window) else {
        return false;
    };
    let Some(movie) = &animation.movie else {
        return false;
    };
    let end = movie.frames.len() - 1;
    let frame_ms = movie.frame_ms;
    let first = (from as usize).min(end);
    let last = (to as usize).min(end);
    (animation.first, animation.last, animation.left) = (first, last.max(first), times);
    show(window, first);
    // From a frame to itself, it is only shown.
    if first >= last || times == 0 {
        return true;
    }
    if let Some(animation) = state::<Animation>(window) {
        animation.is_playing = true;
        // SAFETY: no lleva punteros.
        unsafe { SetTimer(window, TICK, frame_ms, 0) };
        tell(window, STARTED);
    }
    true
}

fn advance(window: u64) {
    let Some(animation) = state::<Animation>(window).filter(|animation| animation.is_playing)
    else {
        return;
    };
    if animation.shown < animation.last {
        return show(window, animation.shown + 1);
    }
    if animation.left > 0 {
        animation.left -= 1;
        if animation.left == 0 {
            return stop(window);
        }
    }
    show(window, animation.first);
}

unsafe fn open(window: u64, module: u64, name: u64, narrow: bool) -> bool {
    const INSTANCE: i32 = -6;
    stop(window);
    let module = match module {
        // SAFETY: it only reads a number.
        0 => unsafe { GetWindowLongPtrW(window, INSTANCE) as u64 },
        module => module,
    };
    // SAFETY: the caller guarantees it. Without a name, the one there is gets closed.
    let movie = match name {
        0 => None,
        _ => unsafe { load(module, name, narrow) }.and_then(Movie::read),
    };
    let Some(animation) = state::<Animation>(window) else {
        return false;
    };
    let size = movie.as_ref().map(|movie| (movie.width, movie.height));
    animation.movie = movie;
    animation.shown = 0;
    let Some((width, height)) = size else {
        animation.pixels = Vec::new();
        redraw(window);
        return name == 0;
    };
    animation.pixels = alloc::vec![0xFF00_0000; (width * height) as usize];
    let style = style_of(window);
    if style & style::CENTER == 0 {
        const QUIET: u32 = swp::NO_MOVE | swp::NO_ORDER | swp::NO_ACTIVATE;
        // SAFETY: no lleva punteros.
        unsafe { SetWindowPos(window, 0, 0, 0, width, height, QUIET) };
    }
    show(window, 0);
    if style & style::AUTO_PLAY != 0 {
        play(window, -1, 0, u16::MAX);
    }
    true
}

fn draw(window: u64, context: u64, area: &Rect) {
    let is_transparent = style_of(window) & style::TRANSPARENT != 0;
    match is_transparent {
        true => parent_back(window, context, area),
        false => fill(context, area, theme::window()),
    }
    let Some(animation) = state::<Animation>(window) else {
        return;
    };
    let Some(movie) = &animation.movie else {
        return;
    };
    let (width, height) = (movie.width, movie.height);
    let place = match style_of(window) & style::CENTER {
        0 => Rect::sized(0, 0, width, height),
        _ => Rect::sized(
            (area.width() - width) / 2,
            (area.height() - height) / 2,
            width,
            height,
        ),
    };
    let mut pixels = animation.pixels.clone();
    // The color of the first corner acts as the background.
    if is_transparent && let Some(&back) = pixels.first() {
        for pixel in &mut pixels {
            if *pixel == back {
                *pixel = 0;
            }
        }
    }
    blit(context, &place, &pixels, width, height, 255);
}

impl Control for Animation {
    fn new(_: u64, _: &Creation) -> Self {
        Self {
            movie: None,
            pixels: Vec::new(),
            shown: 0,
            first: 0,
            last: 0,
            left: 0,
            is_playing: false,
        }
    }

    fn message(window: u64, message: u32, w: u64, l: u64) -> u64 {
        const NC_HIT_TEST: u32 = wm::NC_HIT_TEST;
        const TRANSPARENT: u64 = -1i64 as u64;
        let Some(animation) = state::<Self>(window) else {
            return 0;
        };
        match message {
            wm::CREATE => {
                // SAFETY: it is a `CREATESTRUCTW`. The title may be the name of the film.
                unsafe {
                    let creation = &*(l as *const Creation);
                    let title = read_text(creation.title as u64, false);
                    if !title.is_empty() {
                        open(window, creation.instance, creation.title as u64, false);
                    }
                }
                0
            }
            wm::DESTROY => {
                if animation.is_playing {
                    animation.is_playing = false;
                    // SAFETY: no lleva punteros.
                    unsafe { KillTimer(window, TICK) };
                }
                0
            }
            acm::OPEN | acm::OPEN_NARROW => {
                // SAFETY: the name belongs to whoever sends the message.
                unsafe { open(window, w, l, message == acm::OPEN_NARROW) as u64 }
            }
            acm::PLAY => play(window, w as i32, l as u16, (l >> 16) as u16) as u64,
            acm::STOP => {
                stop(window);
                1
            }
            acm::IS_PLAYING => animation.is_playing as u64,
            wm::TIMER => {
                advance(window);
                0
            }
            // The mouse belongs to whatever is underneath.
            NC_HIT_TEST => TRANSPARENT,
            wm::SIZE => {
                redraw(window);
                0
            }
            wm::ERASE_BACKGROUND => 1,
            wm::PAINT | wm::PRINT_CLIENT => {
                paint(window, w, 0, |context, _, _| {
                    draw(window, context, &client(window))
                });
                0
            }
            _ => shared(window, message, w, l),
        }
    }
}
