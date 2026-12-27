fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_msftedit");
    println!("cargo:rerun-if-changed=build.rs");
}
