fn main() {
    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/brand/loopforge.ico");
        res.set("ProductName", "Loopforge");
        res.set("FileDescription", "Loopforge - Practice Audio Studio");
        res.set(
            "LegalCopyright",
            "Copyright (c) 2026 Loopforge Contributors (MIT)",
        );
        if let Err(err) = res.compile() {
            println!("cargo:warning=failed to embed Windows icon resource: {err}");
        }
    }
}
