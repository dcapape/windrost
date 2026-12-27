fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_comctl32");
    println!("cargo:rerun-if-changed=build.rs");
}
