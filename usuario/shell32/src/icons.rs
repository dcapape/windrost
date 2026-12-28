//! The explorer's icons, drawn here. Each letter is a color, and the dot, nothing.

use crate::lazy::lazy;
use crate::text::terminated;
use alloc::vec::Vec;
use core::ptr::null_mut;

lazy! { c"user32.dll":
    fn PrivateExtractIconsW(name: *const u16, index: i32, width: i32, height: i32, icons: *mut u64, ids: *mut u32, count: u32, flags: u32) -> u32;
    fn CreateIconFromResourceEx(data: *const u8, size: u32, is_icon: i32, version: u32, width: i32, height: i32, flags: u32) -> u64;
}

const SIDE: usize = 16;

#[derive(Clone, Copy, PartialEq)]
pub enum Picture {
    Document,
    Folder,
    Drive,
    Program,
    Bin,
    FullBin,
    Warning,
    Information,
    Error,
    Question,
}

fn color(letter: u8) -> u32 {
    match letter {
        b'n' => 0xFF40_4040, // negro
        b'g' => 0xFF80_8080, // gris
        b'c' => 0xFFD0_D0D0, // gris claro
        b'b' => 0xFFFF_FFFF, // blanco
        b'a' => 0xFFFF_C83D, // amarillo
        b'o' => 0xFFD8_9B00, // ocre
        b'z' => 0xFF00_78D7, // azul
        b'r' => 0xFFD1_3438, // rojo
        b'v' => 0xFF10_9C10, // verde
        _ => 0,
    }
}

const DOCUMENT: &[u8; SIDE * SIDE] = b"\
...ggggggg......\
...gbbbbbgg.....\
...gbbbbbgcg....\
...gbbbbbgggg...\
...gbbbbbbbbg...\
...gbzzzzzzbg...\
...gbbbbbbbbg...\
...gbzzzzzzbg...\
...gbbbbbbbbg...\
...gbzzzzzzbg...\
...gbbbbbbbbg...\
...gbzzzzbbbg...\
...gbbbbbbbbg...\
...gbbbbbbbbg...\
...gggggggggg...\
................";

const FOLDER: &[u8; SIDE * SIDE] = b"\
................\
................\
.oooooo.........\
.oaaaaao........\
.oaaaaaaoooooo..\
.oaaaaaaaaaaao..\
.ooooooooooooo..\
.oaaaaaaaaaaao..\
.oaaaaaaaaaaao..\
.oaaaaaaaaaaao..\
.oaaaaaaaaaaao..\
.oaaaaaaaaaaao..\
.oaaaaaaaaaaao..\
.ooooooooooooo..\
................\
................";

const DRIVE: &[u8; SIDE * SIDE] = b"\
................\
................\
................\
................\
..gggggggggggg..\
.gccccccccccccg.\
.gccccccccccccg.\
.gggggggggggggg.\
.gbbbbbbbbbbbbg.\
.gbbbbbbbbbvvbg.\
.gbbbbbbbbbbbbg.\
.gggggggggggggg.\
................\
................\
................\
................";

const PROGRAM: &[u8; SIDE * SIDE] = b"\
................\
................\
.zzzzzzzzzzzzzz.\
.zzzzzzzzzbzbzz.\
.zzzzzzzzzzzzzz.\
.gbbbbbbbbbbbbg.\
.gbbbbbbbbbbbbg.\
.gbbbbbbbbbbbbg.\
.gbbbbbbbbbbbbg.\
.gbbbbbbbbbbbbg.\
.gbbbbbbbbbbbbg.\
.gbbbbbbbbbbbbg.\
.gggggggggggggg.\
................\
................\
................";

const BIN: &[u8; SIDE * SIDE] = b"\
................\
......gggg......\
......g..g......\
..gggggggggggg..\
..gccccccccccg..\
..gggggggggggg..\
...gbbbbbbbbg...\
...gbgbggbgbg...\
...gbgbggbgbg...\
...gbgbggbgbg...\
...gbgbggbgbg...\
...gbgbggbgbg...\
...gbgbggbgbg...\
...gbbbbbbbbg...\
...gggggggggg...\
................";

const FULL_BIN: &[u8; SIDE * SIDE] = b"\
................\
...bbbb..bbb....\
..gbccbggbcbbg..\
..gbbbbbbbbccb..\
..gbccbbccbbbb..\
..gggggggggggg..\
...gbbbbbbbbg...\
...gbgbggbgbg...\
...gbgbggbgbg...\
...gbgbggbgbg...\
...gbgbggbgbg...\
...gbgbggbgbg...\
...gbgbggbgbg...\
...gbbbbbbbbg...\
...gggggggggg...\
................";

const WARNING: &[u8; SIDE * SIDE] = b"\
................\
.......oo.......\
......oaao......\
......oaao......\
.....oaaaao.....\
.....oannao.....\
....oaannaao....\
....oaannaao....\
...oaaannaaao...\
...oaaannaaao...\
..oaaaaaaaaaao..\
..oaaaannaaaao..\
.oaaaaannaaaaao.\
.oaaaaaaaaaaaao.\
.oooooooooooooo.\
................";

const INFORMATION: &[u8; SIDE * SIDE] = b"\
................\
.....zzzzzz.....\
...zzzzzzzzzz...\
..zzzzzbbzzzzz..\
..zzzzzbbzzzzz..\
.zzzzzzzzzzzzzz.\
.zzzzzbbbzzzzzz.\
.zzzzzzbbzzzzzz.\
.zzzzzzbbzzzzzz.\
.zzzzzzbbzzzzzz.\
.zzzzzzbbzzzzzz.\
..zzzzbbbbzzzz..\
..zzzzzzzzzzzz..\
...zzzzzzzzzz...\
.....zzzzzz.....\
................";

const ERROR: &[u8; SIDE * SIDE] = b"\
................\
.....rrrrrr.....\
...rrrrrrrrrr...\
..rrrrrrrrrrrr..\
..rrbbrrrrbbrr..\
.rrrbbbrrbbbrrr.\
.rrrrbbbbbbrrrr.\
.rrrrrbbbbrrrrr.\
.rrrrrbbbbrrrrr.\
.rrrrbbbbbbrrrr.\
.rrrbbbrrbbbrrr.\
..rrbbrrrrbbrr..\
..rrrrrrrrrrrr..\
...rrrrrrrrrr...\
.....rrrrrr.....\
................";

const QUESTION: &[u8; SIDE * SIDE] = b"\
................\
.....zzzzzz.....\
...zzzzzzzzzz...\
..zzzzbbbbzzzz..\
..zzzbbzzbbzzz..\
.zzzzbbzzbbzzzz.\
.zzzzzzzzbbzzzz.\
.zzzzzzzbbzzzzz.\
.zzzzzzbbzzzzzz.\
.zzzzzzbbzzzzzz.\
.zzzzzzzzzzzzzz.\
..zzzzzbbzzzzz..\
..zzzzzbbzzzzz..\
...zzzzzzzzzz...\
.....zzzzzz.....\
................";

/// One of the icons a program brings, or zero.
pub fn own(path: &[u16], index: i32, small: bool) -> u64 {
    own_sized(path, index, if small { 16 } else { 32 })
}

pub fn own_sized(path: &[u16], index: i32, side: i32) -> u64 {
    let (path, mut icon) = (terminated(path), 0);
    // SAFETY: the text ends in a null and a single icon is requested.
    unsafe {
        PrivateExtractIconsW(
            path.as_ptr(),
            index,
            side,
            side,
            &mut icon,
            null_mut(),
            1,
            0,
        );
    }
    icon
}

/// Gets several icons out of a file, in both sizes. Returns how many it has given, or how many
/// there are if none is requested.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExtractIconExW(
    path: *const u16,
    index: i32,
    large: *mut u64,
    small: *mut u64,
    count: u32,
) -> u32 {
    const COUNT_THEM: i32 = -1;
    unsafe {
        if index == COUNT_THEM || large.is_null() && small.is_null() {
            return PrivateExtractIconsW(path, 0, 0, 0, null_mut(), null_mut(), 0, 0);
        }
        let mut given = 0;
        for (target, side) in [(large, 32), (small, 16)] {
            if !target.is_null() {
                let found =
                    PrivateExtractIconsW(path, index, side, side, target, null_mut(), count, 0);
                given = given.max(found);
            }
        }
        given
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExtractIconW(_module: u64, path: *const u16, index: u32) -> u64 {
    let mut icon = 0;
    unsafe {
        if index == u32::MAX {
            return ExtractIconExW(path, -1, null_mut(), null_mut(), 0) as u64;
        }
        ExtractIconExW(path, index as i32, &mut icon, null_mut(), 1);
    }
    icon
}

/// Creates the icon, of 16 pixels or 32. The program deletes it with `DestroyIcon`.
pub fn create(picture: Picture, small: bool) -> u64 {
    drawn(picture, if small { 16 } else { 32 })
}

/// The same, of a size that is a multiple of that of the drawing.
pub fn drawn(picture: Picture, side: i32) -> u64 {
    let picture = match picture {
        Picture::Document => DOCUMENT,
        Picture::Folder => FOLDER,
        Picture::Drive => DRIVE,
        Picture::Program => PROGRAM,
        Picture::Bin => BIN,
        Picture::FullBin => FULL_BIN,
        Picture::Warning => WARNING,
        Picture::Information => INFORMATION,
        Picture::Error => ERROR,
        Picture::Question => QUESTION,
    };
    let side = side as usize;
    let scale = side / SIDE;
    // As in a resource: the header of a BMP that counts twice the height, the colors from bottom to
    // top and a one-bit mask, which is not used here.
    let mut data: Vec<u8> = Vec::new();
    for value in [40, side as u32, side as u32 * 2, 1 | 32 << 16] {
        data.extend(value.to_le_bytes());
    }
    data.resize(40, 0);
    for y in (0..side).rev() {
        for x in 0..side {
            let letter = picture[y / scale * SIDE + x / scale];
            data.extend(color(letter).to_le_bytes());
        }
    }
    data.resize(data.len() + side.div_ceil(32) * 4 * side, 0);
    const VERSION: u32 = 0x3_0000;
    let (size, side) = (data.len() as u32, side as i32);
    // SAFETY: the data lasts for the whole call.
    unsafe { CreateIconFromResourceEx(data.as_ptr(), size, 1, VERSION, side, side, 0) }
}
