fn main() {
    // Nobody calls the entry point of `ntdll`: the kernel goes to `LdrInitializeThunk`.
    println!("cargo:rustc-link-arg-cdylib=--entry=LdrInitializeThunk");
    println!("cargo:rerun-if-changed=build.rs");
}
