//! The templates of the property sheets and of the wizards, as resources. The sheets of windrost do not use
//! them, but the programs made with MFC take from there the font that their pages have to have.

/// Words of a `DLGTEMPLATE` without controls: its style, its size and its font.
const WORDS: usize = 9 + 3 + 1 + FACE.len() + 1;
const FACE: &[u8] = b"MS Shell Dlg";

static TEMPLATE: [u16; WORDS] = {
    /// Popup, with a title, with a system menu, with the dialog frame, with a font and with a context help.
    const STYLE: u32 = 0x80C8_2480 | 0x48;
    let mut words = [0; WORDS];
    words[0] = STYLE as u16;
    words[1] = (STYLE >> 16) as u16;
    // In dialog units.
    words[7] = 227;
    words[8] = 215;
    // Without a menu, class or title.
    words[12] = 8;
    let mut at = 0;
    while at < FACE.len() {
        words[13 + at] = FACE[at] as u16;
        at += 1;
    }
    words
};

// Written by hand, so as not to need a compiler of them: three levels of directories (type, name and
// language) and where the data is.
core::arch::global_asm!(
    ".section .rsrc$01,\"dr\"",
    ".balign 4",
    // `RT_DIALOG`.
    ".long 0, 0, 0",
    ".short 0, 1",
    ".long 5, 0x80000000 + 24",
    // That of the sheets and that of the wizards.
    ".long 0, 0, 0",
    ".short 0, 2",
    ".long 1006, 0x80000000 + 56",
    ".long 1020, 0x80000000 + 80",
    // Without language.
    ".long 0, 0, 0",
    ".short 0, 1",
    ".long 0, 104",
    ".long 0, 0, 0",
    ".short 0, 1",
    ".long 0, 104",
    ".rva {data}",
    ".long {size}, 0, 0",
    ".text",
    data = sym TEMPLATE,
    size = const WORDS * 2,
);
