fn main() {
    #[cfg(windows)]
    {
        let ico = std::path::Path::new("../../assets/veil.ico");
        println!("cargo:rerun-if-changed={}", ico.display());
        if ico.exists() {
            let mut res = winresource::WindowsResource::new();
            res.set_icon(ico.to_str().expect("utf8 path"));
            res.set("ProductName", "Veil");
            res.set(
                "FileDescription",
                "Veil — Ghost-Surface Runtime & AI Agent Telemetry Dashboard",
            );
            res.set("LegalCopyright", "MIT OR Apache-2.0");
            if let Err(err) = res.compile() {
                println!("cargo:warning=failed to embed Windows icon resource: {err}");
            }
        }
    }
}
