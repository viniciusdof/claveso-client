//! Embeds the Windows application icon and version metadata into `claveso-desktop.exe`.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../packaging/icons/claveso.ico");
    #[cfg(windows)]
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut res = winresource::WindowsResource::new();
        res.set_icon_with_id("../../packaging/icons/claveso.ico", "1");
        res.set("ProductName", "Claveso");
        res.set("FileDescription", "Claveso desktop music client");
        res.set("OriginalFilename", "claveso-desktop.exe");
        if let Err(err) = res.compile() {
            panic!("failed to compile Windows resources: {err}");
        }
    }
}
