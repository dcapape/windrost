//! The programs that turn on the part of the system that is made of programs, as in Windows:
//!
//! - `smss.exe`, the session manager, is the only one that the kernel opens. It prepares what the
//!   registry says that has to be done before anything else is open, and opens the two sessions.
//! - `csrss.exe`, one for each session, serves the programs of its session (see `csrss.rs`).
//! - `wininit.exe` opens the services and the security authority, in session 0.

pub mod native;
pub mod pages;
pub mod pending;
pub mod port;
