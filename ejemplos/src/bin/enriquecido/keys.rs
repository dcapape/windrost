//! Teclado.

use crate::*;

const SHIFT: usize = 0x10;
const CONTROL: usize = 0x11;

pub fn compare() {
    let rich = Rich::new();
    rich.set("uno, dos  tres.\rcuatro cinco\r\rfin");
    rich.send(em::SET_EVENTS, 0, 0x8_0000);
    let keys = [
        ("derecha", 0x27),
        ("izquierda", 0x25),
        ("abajo", 0x28),
        ("arriba", 0x26),
        ("fin", 0x23),
        ("inicio", 0x24),
    ];
    for held in [&[][..], &[SHIFT], &[CONTROL], &[SHIFT, CONTROL]] {
        for (name, key) in keys {
            for (first, last) in [
                (0, 0),
                (3, 3),
                (5, 8),
                (15, 15),
                (16, 16),
                (20, 22),
                (28, 29),
                (31, 31),
                (33, 33),
            ] {
                // With Shift, Windows sometimes adds the last line break too.
                if held.contains(&SHIFT) && last > 28 {
                    continue;
                }
                rich.select(first, last);
                let mut places = vec![];
                for _ in 0..3 {
                    rich.key(key, held);
                    places.push(rich.selection());
                }
                println!("  {held:x?} {name} desde {first} {last}: {places:?}");
            }
        }
    }
    let edits = [
        ("suprimir", 0x2E, &[][..]),
        ("suprimir palabra", 0x2E, &[CONTROL]),
        ("negrita", 0x42, &[CONTROL]),
        ("cursiva", 0x49, &[CONTROL]),
        ("subrayado", 0x55, &[CONTROL]),
        ("centrar", 0x45, &[CONTROL]),
        ("a la derecha", 0x52, &[CONTROL]),
        ("a la izquierda", 0x4C, &[CONTROL]),
        ("todo", 0x41, &[CONTROL]),
    ];
    for (name, key, held) in edits {
        rich.set("uno dos\rtres");
        rich.select(4, 4);
        rich.key(key, held);
        rich.show(name);
        println!(
            "    {:#x} {}",
            rich.format(true).effects,
            rich.paragraph().alignment
        );
        rich.select(1, 6);
        rich.key(key, held);
        rich.show(name);
        println!(
            "    {:#x} {}",
            rich.format(true).effects,
            rich.paragraph().alignment
        );
    }
    rich.set("uno dos\rtres");
    rich.select(8, 8);
    rich.back(1);
    rich.show("retroceso al principio de un párrafo");
    rich.select(7, 7);
    rich.key(8, &[CONTROL]);
    rich.show("retroceso de una palabra");
    rich.type_text("a\tb\u{1}");
    rich.show("tabulación");
    rich.key(0xD, &[SHIFT]);
    println!("  mayúsculas e intro: {:?}", rich.raw());
    rich.key(0xD, &[]);
    println!("  intro: {:?}", rich.raw());
    rich.type_text("\u{1B}\r");
    println!("  la letra de intro: {:?}", rich.raw());
    rich.type_text("\n\u{2}");
    println!("  salto: {:?}", rich.raw());
    rich.set("a😀b");
    rich.select(1, 1);
    rich.key(0x27, &[]);
    rich.show("un par");
    rich.back(1);
    rich.show("borrado");
    let read = Rich::with_style(es::MULTILINE | es::READ_ONLY);
    read.set("uno dos");
    read.type_text("x");
    read.key(0x2E, &[]);
    read.show("solo lectura");
    read.replace("y");
    read.show("cambiado por el programa");
}
