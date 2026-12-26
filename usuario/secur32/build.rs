fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_secur32");
    println!("cargo:rerun-if-changed=build.rs");
}
