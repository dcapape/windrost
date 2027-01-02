fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_msi");
    println!("cargo:rerun-if-changed=build.rs");
}
