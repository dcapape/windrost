fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_ws2_32");
    println!("cargo:rerun-if-changed=build.rs");
}
