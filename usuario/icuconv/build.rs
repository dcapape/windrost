fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_icuconv");
    println!("cargo:rerun-if-changed=build.rs");
}
