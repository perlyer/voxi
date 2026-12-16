fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        link_clang_rt_osx();
    }
    tauri_build::build()
}

/// Links clang's compiler runtime (`libclang_rt.osx.a`) so ggml-metal's `@available`
/// guards resolve `__isPlatformVersionAtLeast` even when targeting an older macOS SDK.
fn link_clang_rt_osx() {
    let Ok(output) = std::process::Command::new("clang")
        .arg("--print-resource-dir")
        .output()
    else {
        return;
    };
    if !output.status.success() {
        return;
    }
    let resource_dir = String::from_utf8_lossy(&output.stdout);
    let darwin_dir = std::path::Path::new(resource_dir.trim()).join("lib/darwin");
    if darwin_dir.join("libclang_rt.osx.a").exists() {
        println!("cargo:rustc-link-search=native={}", darwin_dir.display());
        println!("cargo:rustc-link-lib=static=clang_rt.osx");
    }
}
