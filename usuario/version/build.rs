fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_version");
    println!("cargo:rerun-if-changed=build.rs");
}
