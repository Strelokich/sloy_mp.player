fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("assets/icon.ico");
        r.set("ProductName", "Sloy");
        r.set("FileDescription", "Sloy");
        r.set_language(0x0409);
        if let Err(e) = r.compile() {
            println!("cargo:warning=icon not added: {e}");
        }
    }
}
