//! Lo que comparten el núcleo, las DLL del sistema y los programas de prueba.

#![no_std]

// El núcleo usa las de su propio destino.
#[cfg(windows)]
pub mod crt;
pub mod date;
pub mod font;
pub mod holes;
pub mod keyboard;
pub mod libraries;
pub mod nt;
pub mod random;
pub mod sort;
#[cfg(windows)]
pub mod user;
pub mod window;
pub mod zone;
