//! Lo que comparten el núcleo, las DLL del sistema y los programas de prueba.

#![no_std]

// El núcleo usa las de su propio destino.
#[cfg(windows)]
pub mod crt;
pub mod date;
pub mod font;
pub mod holes;
pub mod nt;
#[cfg(windows)]
pub mod random;
#[cfg(windows)]
pub mod user;
pub mod window;
