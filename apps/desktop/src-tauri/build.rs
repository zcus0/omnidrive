//! Build script: tauri_build + WebView2Loader.dll placement.
//!
//! With the `x86_64-pc-windows-gnu` toolchain the loader DLL is NOT linked
//! into the exe the way MSVC does, so the app needs `WebView2Loader.dll`
//! next to the binary (dev) and inside the installer (release). The bundler
//! ships it via `bundle.resources`; this script makes local runs work too.

fn main() {
    tauri_build::build();
    copy_webview2_loader();
}

/// Copy `WebView2Loader.dll` from the webview2-com-sys crate source into the
/// target directory next to the binary.
fn copy_webview2_loader() {
    if !cfg!(windows) {
        return;
    }
    let Some(dll) = find_loader_dll() else {
        println!("cargo:warning=WebView2Loader.dll not found in the cargo registry — copy it next to the exe manually");
        return;
    };
    let out_dir = std::path::PathBuf::from(
        std::env::var("OUT_DIR").expect("OUT_DIR is set by cargo"),
    );
    // OUT_DIR = <target>/<profile>/build/<pkg>-<hash>/out -> walk up to <profile>
    let target_profile = out_dir
        .ancestors()
        .nth(2)
        .map(|p| p.to_path_buf())
        .expect("target profile dir");
    let dest = target_profile.join("WebView2Loader.dll");
    if let Err(e) = std::fs::copy(&dll, &dest) {
        println!("cargo:warning=failed to copy WebView2Loader.dll: {e}");
    } else {
        println!("cargo:rerun-if-changed={}", dll.display());
    }
}

fn find_loader_dll() -> Option<std::path::PathBuf> {
    let cargo_home = std::env::var("CARGO_HOME").unwrap_or_else(|_| {
        let home = std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .expect("home directory");
        format!("{home}\\.cargo")
    });
    let src_root = std::path::PathBuf::from(&cargo_home).join("registry").join("src");
    let entries = std::fs::read_dir(&src_root).ok()?;
    for registry in entries.flatten() {
        let packages = std::fs::read_dir(registry.path()).ok()?;
        for pkg in packages.flatten() {
            let name = pkg.file_name().to_string_lossy().to_string();
            if !name.starts_with("webview2-com-sys-") {
                continue;
            }
            // x64 for 64-bit targets, arm64/x86 as fallbacks
            for arch in ["x64", "arm64", "x86"] {
                let candidate = pkg.path().join(arch).join("WebView2Loader.dll");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}
