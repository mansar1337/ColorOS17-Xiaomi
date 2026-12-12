fn main() {
    // NDK binder + log (sysroot stubs resolved via the repo .cargo/config
    // linker flags: clang++ --target=aarch64-linux-android33 --sysroot=<ndk>).
    println!("cargo:rustc-link-lib=binder_ndk");
    println!("cargo:rustc-link-lib=log");
}
