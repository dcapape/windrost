fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_shell32");
    println!("cargo:rerun-if-changed=build.rs");
}
