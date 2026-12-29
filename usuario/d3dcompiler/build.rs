fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_d3dcompiler");
    println!("cargo:rerun-if-changed=build.rs");
}
