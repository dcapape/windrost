//! `scp.exe`, para copiar archivos entre equipos por SSH. Es el de `puressh`, con una
//! corrección que pone `build.rs`.
//!
//! La conexión la abre `ssh.exe`, que se instala con `gestor instalar puressh`.

include!(concat!(env!("OUT_DIR"), "/scp.rs"));
