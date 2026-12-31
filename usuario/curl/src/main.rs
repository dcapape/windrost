//! `curl.exe`: the program that comes in the `rsurl` library, written all in Rust. `build.rs` only
//! changes the name it gives itself, and sends the downloads with `--fail` to `cli/downloads.rs`.

#[allow(warnings, clippy::all)]
mod cli {
    include!(concat!(env!("OUT_DIR"), "/cli.rs"));

    // Inside, because it uses what is not public there.
    pub mod downloads;
}

fn main() -> std::process::ExitCode {
    cli::main()
}
