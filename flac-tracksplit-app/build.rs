fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=windows.manifest");
    let target = |name| std::env::var(name).unwrap_or_default();
    if target("CARGO_CFG_TARGET_OS") == "windows" && target("CARGO_CFG_TARGET_ENV") == "msvc" {
        let dir = target("CARGO_MANIFEST_DIR");
        println!("cargo::rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo::rustc-link-arg-bins=/MANIFESTINPUT:{dir}\\windows.manifest");
        // This takes long to load, and the command line doesn't need it.
        println!("cargo::rustc-link-arg-bins=/DELAYLOAD:opengl32.dll");
        println!("cargo::rustc-link-arg-bins=delayimp.lib");
    }
}
