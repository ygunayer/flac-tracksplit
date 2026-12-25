use std::{env, error::Error, fs, path::Path, process::Command};

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=windows.manifest");
    let target = |name| env::var(name).unwrap_or_default();
    if target("CARGO_CFG_TARGET_OS") == "windows" && target("CARGO_CFG_TARGET_ENV") == "msvc" {
        let dir = target("CARGO_MANIFEST_DIR");
        println!("cargo::rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo::rustc-link-arg-bins=/MANIFESTINPUT:{dir}\\windows.manifest");
        // This takes long to load, and the command line doesn't need it.
        println!("cargo::rustc-link-arg-bins=/DELAYLOAD:opengl32.dll");
        println!("cargo::rustc-link-arg-bins=delayimp.lib");
    }
    if target("CARGO_CFG_TARGET_OS") == "windows" && target("PROFILE") == "debug" {
        copy_std(&target("TARGET"), &target("OUT_DIR"))?;
    }
    Ok(())
}

/// Copy Rust's standard library next to the program, as debug builds load it
/// dynamically. `cargo run` finds it without this, but starting the program directly doesn't.
fn copy_std(target: &str, out_dir: &str) -> Result<(), Box<dyn Error>> {
    // OUT_DIR is like target/debug/build/flac-tracksplit-app-1234/out.
    let mut dirs = Path::new(out_dir).ancestors();
    let Some(program_dir) = dirs.find(|dir| dir.ends_with("debug")) else {
        return Ok(());
    };
    let output = Command::new(env::var("RUSTC")?)
        .args(["--print", "target-libdir", "--target", target])
        .output()?;
    for entry in fs::read_dir(String::from_utf8(output.stdout)?.trim())? {
        let path = entry?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with("std-") && name.ends_with(".dll") {
            let copy = program_dir.join(&*name);
            if !copy.exists() {
                fs::copy(&path, copy)?;
            }
        }
    }
    Ok(())
}
