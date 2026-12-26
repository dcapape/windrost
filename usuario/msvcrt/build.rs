fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_msvcrt");
    println!("cargo:rerun-if-changed=build.rs");
}
