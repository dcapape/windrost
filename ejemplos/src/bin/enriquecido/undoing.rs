//! Undo and redo.

use crate::*;

/// The name only counts if there is something.
fn state(rich: &Rich, name: &str) {
    let named = |can, name| match rich.send(can, 0, 0) {
        0 => "nada".into(),
        _ => format!("{}", rich.send(name, 0, 0)),
    };
    println!(
        "  {name}: {:?} {:?}, deshacer {}, rehacer {}",
        rich.text(),
        rich.selection(),
        named(em::CAN_UNDO, em::UNDO_NAME),
        named(em::CAN_REDO, em::REDO_NAME),
    );
}

pub fn compare() {
    let rich = Rich::new();
    state(&rich, "al empezar");
    rich.type_text("hola mundo");
    state(&rich, "tecleado");
    rich.key(0x24, &[]);
    rich.type_text("X");
    state(&rich, "al principio");
    rich.ask("deshacer", em::UNDO, 0, 0);
    state(&rich, "queda");
    rich.ask("deshacer", em::UNDO, 0, 0);
    state(&rich, "queda");
    rich.ask("deshacer", em::UNDO, 0, 0);
    rich.ask("rehacer", em::REDO, 0, 0);
    state(&rich, "queda");
    rich.ask("rehacer", em::REDO, 0, 0);
    state(&rich, "queda");
    rich.ask("rehacer", em::REDO, 0, 0);
    rich.send(em::UNDO, 0, 0);
    rich.type_text("a");
    state(&rich, "otra cosa");
    rich.send(em::FORGET_UNDO, 0, 0);
    state(&rich, "olvidado");

    rich.set("uno dos tres");
    state(&rich, "puesto");
    rich.select(4, 7);
    rich.replace("DOS y");
    state(&rich, "cambiado");
    rich.key(0x2E, &[]);
    rich.key(0x2E, &[]);
    state(&rich, "suprimidas");
    rich.back(2);
    state(&rich, "borradas");
    rich.select(0, 3);
    rich.back(1);
    state(&rich, "borrado lo elegido");
    rich.select(0, 2);
    rich.set_format(1, Format::new(1, 1));
    state(&rich, "negrita");
    let mut center = Paragraph::new(8);
    center.alignment = 3;
    rich.set_paragraph(center);
    state(&rich, "centrado");
    for _ in 0..8 {
        rich.send(em::UNDO, 0, 0);
        state(&rich, "atrás");
        let (letter, paragraph) = (rich.format(true), rich.paragraph());
        println!("    {:#x} {}", letter.effects, paragraph.alignment);
    }
    for _ in 0..8 {
        rich.send(em::REDO, 0, 0);
        state(&rich, "adelante");
    }

    rich.set("");
    rich.type_text("uno");
    rich.send(em::STOP_GROUP, 0, 0);
    rich.type_text("dos\rtres");
    state(&rich, "en dos veces");
    rich.send(em::UNDO, 0, 0);
    state(&rich, "atrás");
    rich.send(em::UNDO, 0, 0);
    state(&rich, "atrás");
    println!("  tope 1: {}", rich.send(em::SET_UNDO_LIMIT, 1, 0));
    rich.replace("a");
    rich.replace("b");
    rich.send(em::UNDO, 0, 0);
    state(&rich, "atrás");
    println!("  tope 0: {}", rich.send(em::SET_UNDO_LIMIT, 0, 0));
    rich.replace("c");
    state(&rich, "sin deshacer");
    let without = wide("d");
    println!("  tope 5: {}", rich.send(em::SET_UNDO_LIMIT, 5, 0));
    rich.replace("e");
    rich.send(em::REPLACE, 0, without.as_ptr() as u64);
    state(&rich, "uno que no se deshace");

    let plain = Rich::new();
    println!("  solo texto: {}", plain.send(em::SET_MODE, 1, 0));
    println!("  modo: {}", plain.send(em::GET_MODE, 0, 0));
    plain.set("uno dos");
    plain.select(0, 3);
    println!("  negrita: {}", plain.set_format(1, Format::new(1, 1)));
    plain.select(5, 6);
    println!("  tipo: {:#x}", plain.format(true).effects);
    println!("  con texto dentro: {}", plain.send(em::SET_MODE, 2, 0));
}
