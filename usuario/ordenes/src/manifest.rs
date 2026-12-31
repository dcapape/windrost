//! The manifest of a program: what rights it needs and, for Windows, the controls of today instead of
//! those of Windows 2000, and sharp texts on the screens with more pixels.

/// It is a resource written by hand, so as not to need a compiler of them: three directories (type,
/// name and language) and the data.
#[macro_export]
macro_rules! manifest {
    ($path:literal) => {
        static MANIFEST: [u8; include_bytes!($path).len()] = *include_bytes!($path);

        std::arch::global_asm!(
            ".section .rsrc$01,\"dr\"",
            ".balign 4",
            // `RT_MANIFEST`.
            ".long 0, 0, 0",
            ".short 0, 1",
            ".long 24, 0x80000000 + 24",
            // The one of the program.
            ".long 0, 0, 0",
            ".short 0, 1",
            ".long 1, 0x80000000 + 48",
            // Without language.
            ".long 0, 0, 0",
            ".short 0, 1",
            ".long 0, 72",
            // Where it is.
            ".rva {data}",
            ".long {size}, 0, 0",
            ".text",
            data = sym MANIFEST,
            size = const include_bytes!($path).len(),
        );
    };
}
