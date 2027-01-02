fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_kernelbase");
    println!("cargo:rerun-if-changed=build.rs");
}
