use fontdue::{Font, FontSettings};
use std::path::Path;
use std::{env, fs};

const FONT: &str = "../third_party/cousine/Cousine-Regular.ttf";
/// Celda de la consola, como en `console.rs`.
const CELL_W: i32 = 8;
const CELL_H: i32 = 16;
/// Fila sobre la que se apoyan las letras.
const BASELINE: i32 = 12;

fn main() {
    let dir = env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo:rustc-link-arg-bins=-T{dir}/linker.ld");
    println!("cargo:rerun-if-changed=linker.ld");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={FONT}");
    draw_letters();
}

/// Dibuja las letras de la consola: `letras.rs` tiene sus códigos en orden, y
/// `letras.bin`, lo que tapa cada una de cada píxel de su celda, de 0 a 255.
fn draw_letters() {
    let font = fs::read(FONT).expect("falta la fuente: ejecuta «cargo xtask componentes preparar»");
    let font = Font::from_bytes(font, FontSettings::default()).unwrap();
    // El tamaño con el que cada letra avanza justo una celda.
    let size = CELL_W as f32 / font.metrics('0', 1.0).advance_width;
    // Los recuadros y bloques tienen que llegar al borde de la celda: esos los
    // dibuja `comun::font`.
    let by_hand = '\u{2500}'..='\u{259F}';
    let mut chars: Vec<char> = font.chars().keys().copied().collect();
    chars.retain(|c| !c.is_control() && !by_hand.contains(c));
    chars.sort_unstable();

    let mut shapes = Vec::new();
    for &c in &chars {
        let (metrics, pixels) = font.rasterize(c, size);
        let mut cell = [0; (CELL_W * CELL_H) as usize];
        let top = BASELINE - metrics.ymin - metrics.height as i32;
        for (index, covered) in pixels.into_iter().enumerate() {
            let x = metrics.xmin + (index % metrics.width) as i32;
            let y = top + (index / metrics.width) as i32;
            if (0..CELL_W).contains(&x) && (0..CELL_H).contains(&y) {
                cell[(y * CELL_W + x) as usize] = covered;
            }
        }
        shapes.extend(cell);
    }
    let out = env::var("OUT_DIR").unwrap();
    fs::write(Path::new(&out).join("letras.rs"), format!("{chars:?}")).unwrap();
    fs::write(Path::new(&out).join("letras.bin"), shapes).unwrap();
}
