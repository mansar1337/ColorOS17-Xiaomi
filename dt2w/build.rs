//! Build script: on Android targets, compile shim/hidl_shim.cpp into a
//! static library with the host clang++ in --target mode (the NDK's
//! bundled clang does not execute on this machine), and emit link search
//! paths for the firmware's own VNDK libraries.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "android" {
        return;
    }
    println!("cargo:rerun-if-changed=shim/hidl_shim.cpp");
    println!("cargo:rerun-if-changed=build.rs");

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let firmware_root = manifest_dir
        .parent()
        .expect("project dir must live inside the firmware tree");
    let shim_src = manifest_dir.join("shim/hidl_shim.cpp");
    let shim_obj = out_dir.join("hidl_shim.o");
    let shim_lib = out_dir.join("libhidl_shim.a");

    let sysroot = find_sysroot();
    // Prefer the host GNU aarch64 cross compiler (complete headers on this
    // machine); fall back to clang++ with an explicit target triple.
    // The shim includes only C headers + its own ABI declarations, so no
    // Android NDK sysroot is required to compile it.
    let cxx = std::env::var("CXX").unwrap_or_else(|_| {
        if Command::new("aarch64-linux-gnu-g++")
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
        {
            "aarch64-linux-gnu-g++".to_string()
        } else {
            "clang++".to_string()
        }
    });
    let mut cmd = Command::new(&cxx);
    if cxx.contains("clang") {
        cmd.arg("--target=aarch64-linux-android");
    }
    // (No NDK include path: binder C API is hand-declared in the shim.)
    let status = cmd
        .args([
            "-std=c++17",
            "-O2",
            "-c",
            &shim_src.to_string_lossy(),
            "-o",
            &shim_obj.to_string_lossy(),
        ])
        .status()
        .expect("failed to run C++ compiler for hidl_shim.cpp");
    assert!(status.success(), "C++ compile failed for hidl_shim.cpp");
    let ar = std::env::var("AR").unwrap_or_else(|_| "llvm-ar".to_string());
    let status = Command::new(&ar)
        .args([
            "crs",
            &shim_lib.to_string_lossy(),
            &shim_obj.to_string_lossy(),
        ])
        .status()
        .expect("failed to run llvm-ar");
    assert!(status.success(), "llvm-ar failed");

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=hidl_shim");
    for lib in [
        "hidlbase",
        "binder",
        "binder_ndk",
        "utils",
        "cutils",
        "vndksupport",
        "misight",
        "c++",
    ] {
        println!("cargo:rustc-link-lib={}", lib);
    }
    // Interface libraries with '@' in their SONAMEs (verbatim -l: names).
    for lib in [
        "android.hardware.biometrics.fingerprint@2.1.so",
        "vendor.xiaomi.hw.touchfeature@1.0.so",
    ] {
        println!("cargo:rustc-link-arg=-l:{}", lib);
    }
    // NDK sysroot stubs/libs (libc, liblog, crt objects live there).
    if let Some(sr) = &sysroot {
        println!(
            "cargo:rustc-link-search=native={}",
            sr.join("usr/lib/aarch64-linux-android").display()
        );
    }
    // Firmware VNDK libraries (exact SONAMEs the daemon needs).
    for sub in [
        "system/system/lib64",
        "vendor/lib64",
        "odm/lib64",
        "system_ext/lib64",
    ] {
        let dir = firmware_root.join(sub);
        if dir.exists() {
            println!("cargo:rustc-link-search=native={}", dir.display());
        }
    }
    let _ = Path::new("");
}

fn find_sysroot() -> Option<PathBuf> {
    if let Ok(ndk) = std::env::var("ANDROID_NDK_HOME") {
        let p = PathBuf::from(ndk).join("toolchains/llvm/prebuilt/linux-x86_64/sysroot");
        if p.exists() {
            return Some(p);
        }
    }
    // Downloaded NDK locations used on this machine.
    for base in ["/tmp/opencode/ndk", "/opt/android-ndk"] {
        let root = Path::new(base);
        if let Ok(entries) = std::fs::read_dir(root) {
            for e in entries.flatten() {
                let p = e
                    .path()
                    .join("toolchains/llvm/prebuilt/linux-x86_64/sysroot");
                if p.join("usr/lib/aarch64-linux-android/33/libc.so").exists() {
                    return Some(p);
                }
            }
            let p = root.join("toolchains/llvm/prebuilt/linux-x86_64/sysroot");
            if p.exists() {
                return Some(p);
            }
        }
    }
    None
}
