fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=DllMain");
    println!("cargo:rerun-if-changed=build.rs");
}
