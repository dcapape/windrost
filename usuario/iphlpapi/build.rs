fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_iphlpapi");
    println!("cargo:rerun-if-changed=build.rs");
}
