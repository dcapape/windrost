//! Los iconos del explorador, dibujados aquí. Cada letra es un color, y el punto, nada.

use crate::lazy::lazy;
use alloc::vec::Vec;

lazy! { c"user32.dll":
    fn CreateIconFromResourceEx(data: *const u8, size: u32, is_icon: i32, version: u32, width: i32, height: i32, flags: u32) -> u64;
}

const SIDE: usize = 16;

pub enum Picture {
    Document,
    Folder,
    Drive,
    Program,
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

/// Crea el icono, de 16 píxeles o de 32. El programa lo borra con `DestroyIcon`.
pub fn create(picture: Picture, small: bool) -> u64 {
    let picture = match picture {
        Picture::Document => DOCUMENT,
        Picture::Folder => FOLDER,
        Picture::Drive => DRIVE,
        Picture::Program => PROGRAM,
        Picture::Warning => WARNING,
        Picture::Information => INFORMATION,
        Picture::Error => ERROR,
        Picture::Question => QUESTION,
    };
    let scale = if small { 1 } else { 2 };
    let side = SIDE * scale;
    // Como en un recurso: la cabecera de un BMP que cuenta el doble de alto, los colores
    // de abajo arriba y una máscara de un bit, que aquí no se usa.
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
    // SAFETY: los datos duran toda la llamada.
    unsafe { CreateIconFromResourceEx(data.as_ptr(), size, 1, VERSION, side, side, 0) }
}
