fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_oleacc");
    println!("cargo:rerun-if-changed=build.rs");
}
