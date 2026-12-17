fn main() {
    println!("cargo:rerun-if-changed=third_party/minhook");
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let minhook = std::path::Path::new(&manifest_dir)
        .join("third_party")
        .join("minhook");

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
}
