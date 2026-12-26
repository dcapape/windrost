fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_gdi32");
    println!("cargo:rerun-if-changed=build.rs");
}
