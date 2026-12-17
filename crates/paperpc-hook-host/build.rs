use std::path::{Path, PathBuf};

fn windows_sdk_include_dirs() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(sdk) = std::env::var("WindowsSdkDir") {
        roots.push(PathBuf::from(sdk).join("Include"));
    }
    roots.push(PathBuf::from(
        r"C:\Program Files (x86)\Windows Kits\10\Include",
    ));
    let mut versions: Vec<PathBuf> = Vec::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir()
                && path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("10.0."))
            {
                versions.push(path);
            }
        }
    }
    versions.sort();
    let Some(latest) = versions.pop() else {
        return Vec::new();
    };
    let mut dirs = Vec::new();
    for sub in ["cppwinrt", "winrt", "um", "shared"] {
        let candidate = latest.join(sub);
        if candidate.is_dir() {
            dirs.push(candidate);
        }
    }
    dirs
}

fn main() {
    println!("cargo:rerun-if-changed=third_party/minhook");
    println!("cargo:rerun-if-changed=cpp");
    println!("cargo:rerun-if-changed=include");
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let crate_dir = Path::new(&manifest_dir);
    let minhook = crate_dir.join("third_party").join("minhook");

    let compat = minhook.join("compat_include.h");
    let mut build = cc::Build::new();
    build
        .flag(&format!("/FI{}", compat.display()))
        .include(minhook.join("include"))
        .include(minhook.join("src"))
        .define("WIN32_LEAN_AND_MEAN", None)
        .define("NOMINMAX", None)
        .warnings(false)
        .file(minhook.join("src").join("buffer.c"))
        .file(minhook.join("src").join("hook.c"))
        .file(minhook.join("src").join("trampoline.c"))
        .file(minhook.join("src").join("hde").join("hde32.c"))
        .file(minhook.join("src").join("hde").join("hde64.c"));
    build.compile("minhook");

    // Tema nativo Taskbar Styler (adaptado do mod GPL-3.0, ver NOTICE).
    let include_dir = crate_dir.join("include");
    let mut styler = cc::Build::new();
    styler
        .cpp(true)
        .include(&include_dir)
        .include(crate_dir.join("cpp"))
        .static_crt(true)
        .flag("/std:c++latest")
        .flag("/bigobj")
        .flag("/utf-8")
        .flag("/EHsc")
        .flag("/wd4068")
        .flag("/wd4518")
        .flag("/wd4502")
        .flag(&format!(
            "/FI{}",
            include_dir.join("windhawk_api.h").display()
        ))
        .define("UNICODE", None)
        .define("_UNICODE", None)
        .define("NOMINMAX", None)
        .define("WIN32_LEAN_AND_MEAN", None)
        .warnings(false)
        .file(crate_dir.join("cpp").join("paperpc_taskbar_styler.cpp"))
        .file(crate_dir.join("cpp").join("paperpc_wh_shim.cpp"));
    for dir in windows_sdk_include_dirs() {
        styler.include(dir);
    }
    styler.compile("paperpc_taskbar_styler");

    for lib in [
        "gdi32",
        "ole32",
        "oleaut32",
        "runtimeobject",
        "shlwapi",
        "d2d1",
        "user32",
        "advapi32",
    ] {
        println!("cargo:rustc-link-lib=dylib={lib}");
    }
    // COM TAP do taskbar styler precisa destas exportacoes na DLL do motor.
    println!("cargo:rustc-cdylib-link-arg=/EXPORT:DllGetClassObject");
    println!("cargo:rustc-cdylib-link-arg=/EXPORT:DllCanUnloadNow");
    println!("cargo:rustc-cdylib-link-arg=/EXPORT:PaperPcEngineInit");
    println!("cargo:rustc-cdylib-link-arg=/EXPORT:PaperPcEngineShutdown");
}
