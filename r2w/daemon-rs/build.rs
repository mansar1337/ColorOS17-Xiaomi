fn main() {
    // libsensorndkbridge (vendor) instead of libandroid: the daemon
    // also runs integrated from /vendor/bin/hw, whose linker
    // namespace cannot resolve libandroid.so ("library not found"
    // at exec, before main). The bridge exports the same
    // ASensorManager/ASensorEventQueue symbols for vendor use.
    println!("cargo:rustc-link-lib=sensorndkbridge");
    println!("cargo:rustc-link-lib=log");
}
