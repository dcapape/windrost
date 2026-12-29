fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_d3d12");
    println!("cargo:rerun-if-changed=build.rs");
}
