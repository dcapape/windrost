fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_vulkan");
    println!("cargo:rerun-if-changed=build.rs");
}
