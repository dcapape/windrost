fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_wsock32");
    println!("cargo:rerun-if-changed=build.rs");
}
