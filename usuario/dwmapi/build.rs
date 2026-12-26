fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_dwmapi");
    println!("cargo:rerun-if-changed=build.rs");
}
