fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_dsound");
    println!("cargo:rerun-if-changed=build.rs");
}
