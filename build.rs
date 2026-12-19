//! Keep the packaged build identifier in the launcher and Windows properties.

fn main() {
    println!("cargo:rerun-if-env-changed=STR_BUILD_REVISION");
    let revision = std::env::var("STR_BUILD_REVISION").unwrap_or_else(|_| "local".into());
    let version = format!("{}-{revision}", env!("CARGO_PKG_VERSION"));
    println!("cargo:rustc-env=STR_BUILD_VERSION={version}");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        println!("cargo:rerun-if-changed=assets/icon.ico");
        winresource::WindowsResource::new()
            .set("ProductName", "STR Launcher")
            .set("FileDescription", "Skyrim Together Reborn Launcher")
            .set("ProductVersion", &version)
            .set("FileVersion", &version)
            .set_icon("assets/icon.ico")
            .compile()
            .expect("failed to embed assets/icon.ico into the Windows executable");
    }
}
