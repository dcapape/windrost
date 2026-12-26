fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_winmm");
    println!("cargo:rerun-if-changed=build.rs");
}
