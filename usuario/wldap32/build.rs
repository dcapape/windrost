fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_wldap32");
    println!("cargo:rerun-if-changed=build.rs");
}
