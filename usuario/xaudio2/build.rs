fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_xaudio2");
    println!("cargo:rerun-if-changed=build.rs");
}
