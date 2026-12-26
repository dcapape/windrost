fn main() {
    // Nadie llama a la entrada de `ntdll`: el núcleo va a `LdrInitializeThunk`.
    println!("cargo:rustc-link-arg-cdylib=--entry=LdrInitializeThunk");
    println!("cargo:rerun-if-changed=build.rs");
}
