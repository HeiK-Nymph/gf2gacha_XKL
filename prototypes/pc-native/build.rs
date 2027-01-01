use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn find_webview_out_dirs() -> Vec<PathBuf> {
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let build_root = out_dir
        .ancestors()
        .find(|p| p.file_name().and_then(|s| s.to_str()) == Some("build"))
        .expect("unexpected OUT_DIR layout")
        .to_path_buf();
    let mut result = Vec::new();
    let mut roots = Vec::new();
    if let Ok(entries) = fs::read_dir(&build_root) {
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().starts_with("webview2-com-sys") {
                roots.push(entry.path());
            }
        }
    }
    for root in roots {
        let mut candidates = vec![root.clone()];
        if let Ok(entries) = fs::read_dir(&root) {
            for entry in entries.flatten() {
                if entry.path().is_dir() {
                    candidates.push(entry.path());
                }
            }
        }
        for candidate in candidates {
            let x64 = candidate.join("out").join("x64");
            if x64.join("WebView2Loader.dll.lib").is_file()
                && x64.join("WebView2LoaderStatic.lib").is_file()
            {
                result.push(x64);
            }
        }
    }
    result
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=shim.c");
    println!("cargo:rerun-if-changed=build-info.json");
    println!("cargo:rerun-if-env-changed=GF2XKL_BUILD_OVERRIDE");
    println!("cargo:rerun-if-env-changed=GF2XKL_CHANNEL_OVERRIDE");
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let info: serde_json::Value = serde_json::from_slice(
        &fs::read(manifest.join("build-info.json")).expect("read build-info.json"),
    )
    .expect("parse build-info.json");
    let version = info["version"].as_str().expect("build-info version");
    let cargo_version = env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    assert_eq!(version, cargo_version, "build-info.json version must match Cargo.toml");
    let channel = env::var("GF2XKL_CHANNEL_OVERRIDE")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| info["channel"].as_str().map(str::to_string))
        .expect("build-info channel");
    let build = env::var("GF2XKL_BUILD_OVERRIDE")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| info["build"].as_u64().map(|v| v.to_string()))
        .expect("build-info build");
    build.parse::<u64>().expect("invalid build number");
    println!("cargo:rustc-env=GF2XKL_CHANNEL={channel}");
    println!("cargo:rustc-env=GF2XKL_BUILD={build}");
    let cc = env::var("CC_x86_64_pc_windows_gnu").unwrap_or_else(|_| "gcc".to_string());

    // Compile the small MSVC CRT compatibility layer required by WebView2LoaderStatic.lib.
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let obj = out_dir.join("wv2_shim.o");
    let status = Command::new(&cc)
        .args([
            "--target=x86_64-windows-gnu",
            "-O2",
            "-c",
            manifest.join("shim.c").to_str().expect("shim.c path"),
            "-o",
            obj.to_str().expect("shim object path"),
        ])
        .status()
        .expect("failed to start C compiler for WebView2 shim");
    if !status.success() {
        panic!("failed to compile WebView2 CRT shim");
    }
    println!("cargo:rustc-link-arg={}", obj.display());

    // The upstream crate emits an import library for WebView2Loader.dll on GNU targets.
    // Replace that import archive in the dependency's OUT_DIR with the static loader
    // archive shipped by the same crate, so the final EXE has no WebView2Loader.dll import.
    let dirs = find_webview_out_dirs();
    if dirs.is_empty() {
        panic!("webview2-com-sys output directory not found; run cargo build once after cargo fetch");
    }
    for dir in dirs {
        let static_lib = dir.join("WebView2LoaderStatic.lib");
        let import_lib = dir.join("WebView2Loader.dll.lib");
        let data = fs::read(&static_lib).expect("read WebView2LoaderStatic.lib");
        fs::write(&import_lib, &data).expect("replace WebView2 loader import library");
    }
}
