//! `scp.exe`, to copy files between computers over SSH. It is the one of `puressh`, with a fix that
//! `build.rs` applies.
//!
//! The connection is opened by `ssh.exe`, which is installed with `gestor install puressh`.

include!(concat!(env!("OUT_DIR"), "/scp.rs"));
