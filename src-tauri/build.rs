fn main() {
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=vendor/screen-recorder-native");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let vswhere = std::path::Path::new(r"C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe");
        let output = std::process::Command::new(vswhere).args(["-latest", "-products", "*", "-requires", "Microsoft.VisualStudio.Component.VC.ATL", "-property", "installationPath"]).output().expect("Visual Studio with C++ ATL is required to build the recorder");
        let install = String::from_utf8(output.stdout).expect("Invalid Visual Studio path").trim().to_owned();
        assert!(!install.is_empty(), "Visual Studio with C++ ATL is required to build the recorder");
        let msbuild = std::path::Path::new(&install).join(r"MSBuild\Current\Bin\MSBuild.exe");
        let version = if install.contains(r"\18\") { "v145" } else { "v143" };
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        let outdir = format!("/p:OutDir={}\\", out.display());
        let intdir = format!("/p:IntDir={}\\obj\\", out.display());
        let status = std::process::Command::new(msbuild).arg(r"vendor\screen-recorder-native\ScreenRecorderLibNative.vcxproj").args(["/p:Configuration=Release", "/p:Platform=x64", &format!("/p:PlatformToolset={version}"), &outdir, &intdir, "/m", "/v:quiet"]).status().expect("Could not run MSBuild for the native recorder");
        assert!(status.success(), "Native recorder build failed");
        println!("cargo:rustc-link-search=native={}", out.display());
        println!("cargo:rustc-link-lib=static=ScreenRecorderLibNative");
    }
    tauri_build::build();
}
