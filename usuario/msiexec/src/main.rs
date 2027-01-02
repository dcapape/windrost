//! `msiexec.exe`: installs `.msi` packages and removes what they install. All of it is in `msi.dll`,
//! as on Windows, because the packages and other programs also use it from there.

#![windows_subsystem = "windows"]

#[link(name = "msi", kind = "raw-dylib")]
unsafe extern "system" {
    // Only the one of windrost has it.
    fn MiosRunInstaller() -> i32;
}

fn main() {
    // SAFETY: it carries no pointers: it reads the command line by itself.
    std::process::exit(unsafe { MiosRunInstaller() })
}
