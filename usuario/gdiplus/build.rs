fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_gdiplus");
    println!("cargo:rerun-if-changed=build.rs");
}
