//! `comdlg32.dll` de mi-os: los cuadros de abrir y guardar, color, letra, buscar y
//! reemplazar. Contestan como los de Windows 10, que es contra lo que se comparan con
//! `cargo xtask test comparar`. Los controles son los de `user32` y `comctl32`.

#![no_std]
#![allow(non_snake_case)]
// Quien llama responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod color;
mod dialog;
mod error;
mod files;
mod find;
mod font;
mod modern;
mod native;
#[allow(dead_code)] // tiene también lo que solo usa `combase`
#[path = "../../combase/src/object.rs"]
mod object;
mod open_with;
mod print;

use core::sync::atomic::{AtomicU64, Ordering};

comun::runtime!();
comun::numbers_above!(1000);

static MODULE: AtomicU64 = AtomicU64::new(0);

fn module() -> u64 {
    MODULE.load(Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_comdlg32(module: u64, reason: u32, _reserved: u64) -> i32 {
    const PROCESS_ATTACH: u32 = 1;
    if reason == PROCESS_ATTACH {
        MODULE.store(module, Ordering::Relaxed);
        color::register();
    }
    1
}

comun::numbered! {
    ChooseColorA: color::ChooseColorA = 102;
    ChooseColorW: color::ChooseColorW = 103;
    ChooseFontA: font::ChooseFontA = 104;
    ChooseFontW: font::ChooseFontW = 105;
    CommDlgExtendedError: error::CommDlgExtendedError = 106;
    FindTextA: find::FindTextA = 109;
    FindTextW: find::FindTextW = 110;
    GetFileTitleA: files::GetFileTitleA = 111;
    GetFileTitleW: files::GetFileTitleW = 112;
    GetOpenFileNameA: files::GetOpenFileNameA = 113;
    GetOpenFileNameW: files::GetOpenFileNameW = 114;
    GetSaveFileNameA: files::GetSaveFileNameA = 115;
    GetSaveFileNameW: files::GetSaveFileNameW = 116;
    PageSetupDlgA: print::PageSetupDlgA = 118;
    PageSetupDlgW: print::PageSetupDlgW = 119;
    PrintDlgA: print::PrintDlgA = 120;
    PrintDlgExA: print::PrintDlgExA = 121;
    PrintDlgExW: print::PrintDlgExW = 122;
    PrintDlgW: print::PrintDlgW = 123;
    ReplaceTextA: find::ReplaceTextA = 124;
    ReplaceTextW: find::ReplaceTextW = 125;
}
