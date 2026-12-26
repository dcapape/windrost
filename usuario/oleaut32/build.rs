fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_oleaut32");
    println!("cargo:rerun-if-changed=build.rs");
}
