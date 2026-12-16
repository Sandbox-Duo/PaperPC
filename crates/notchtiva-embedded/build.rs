fn main() {
    println!("cargo:rerun-if-changed=notchtiva.exe.manifest");
    let manifest = include_str!("notchtiva.exe.manifest");
    let windows = tauri_build::WindowsAttributes::new().app_manifest(manifest);
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
        .expect("failed to configure tauri-build");
}
