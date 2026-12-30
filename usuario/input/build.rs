fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_input");
    println!("cargo:rerun-if-changed=build.rs");
}
