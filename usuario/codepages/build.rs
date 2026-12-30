fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_codepages");
    println!("cargo:rerun-if-changed=build.rs");
}
