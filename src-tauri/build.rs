use std::{env, path::PathBuf, process::Command};

fn build_recorder() {
    let target = env::var("TARGET").expect("Cargo did not provide TARGET");
    assert_eq!(
        target, "x86_64-pc-windows-msvc",
        "The native recorder currently supports only the x86_64-pc-windows-msvc target (got {target})"
    );

    let program_files = env::var_os("ProgramFiles(x86)")
        .expect("ProgramFiles(x86) is not set; install Visual Studio Build Tools with C++ and ATL");
    let vswhere =
        PathBuf::from(program_files).join(r"Microsoft Visual Studio\Installer\vswhere.exe");
    let output = Command::new(&vswhere)
        .args([
            "-sort",
            "-utf8",
            "-products",
            "*",
            "-requires",
            "Microsoft.Component.MSBuild",
            "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
            "Microsoft.VisualStudio.Component.VC.ATL",
            "-property",
            "installationPath",
        ])
        .output()
        .unwrap_or_else(|e| panic!("Could not run {}: {e}", vswhere.display()));
    assert!(
        output.status.success(),
        "Visual Studio discovery failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let installs = String::from_utf8(output.stdout)
        .expect("Visual Studio returned an invalid installation path");
    // Honor a selected Developer Command Prompt when it has the required components;
    // otherwise use the newest complete installation. This keeps Rust's linker and
    // the native project on the same toolchain when several VS versions are installed.
    let configured = env::var("VSINSTALLDIR").ok();
    let paths: Vec<_> = installs
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let install = configured
        .as_deref()
        .and_then(|selected| {
            paths.iter().copied().find(|path| {
                path.trim_end_matches(['\\', '/'])
                    .eq_ignore_ascii_case(selected.trim_end_matches(['\\', '/']))
            })
        })
        .or_else(|| paths.first().copied())
        .expect(
            "Install Visual Studio or Build Tools with MSBuild, MSVC x64 C++ tools, and C++ ATL",
        );
    let msbuild = PathBuf::from(install).join(r"MSBuild\Current\Bin\MSBuild.exe");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo did not provide OUT_DIR"));
    let outdir = format!("/p:OutDir={}\\", out.display());
    let intdir = format!("/p:IntDir={}\\obj\\", out.display());
    let status = Command::new(&msbuild)
        .arg(r"vendor\screen-recorder-native\ScreenRecorderLibNative.vcxproj")
        .args([
            "/p:Configuration=Release",
            "/p:Platform=x64",
            &outdir,
            &intdir,
            "/m",
            "/v:quiet",
        ])
        .status()
        .unwrap_or_else(|e| panic!("Could not run {}: {e}", msbuild.display()));
    assert!(status.success(), "Native recorder build failed ({status})");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=ScreenRecorderLibNative");
}

fn main() {
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=vendor/screen-recorder-native");
    println!("cargo:rerun-if-env-changed=ProgramFiles(x86)");
    println!("cargo:rerun-if-env-changed=VSINSTALLDIR");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        build_recorder();
    }
    tauri_build::build();
}
