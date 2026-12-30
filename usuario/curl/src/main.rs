//! `curl.exe`: the program that comes in the `rsurl` library, written all in Rust. `build.rs` only
//! changes the name it gives itself.

#[allow(warnings, clippy::all)]
mod cli {
    include!(concat!(env!("OUT_DIR"), "/cli.rs"));
}

fn main() -> std::process::ExitCode {
    cli::main()
}
