fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_uxtheme");
    println!("cargo:rerun-if-changed=build.rs");
}
