fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_wow64");
    println!("cargo:rerun-if-changed=build.rs");
}
