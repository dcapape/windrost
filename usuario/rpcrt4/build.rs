fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_rpcrt4");
    println!("cargo:rerun-if-changed=build.rs");
}
