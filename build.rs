fn main() {
    println!("cargo:rerun-if-changed=assets/perekin.ico");
    println!("cargo:rerun-if-env-changed=PEREKIN_VERSION");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let version = std::env::var("PEREKIN_VERSION")
            .unwrap_or_else(|_| env!("CARGO_PKG_VERSION").to_owned());
        winresource::WindowsResource::new()
            .set_icon("assets/perekin.ico")
            .set("ProductName", "Перекинь")
            .set("FileDescription", "Перекинь")
            .set("ProductVersion", &version)
            .set("FileVersion", &version)
            .compile()
            .expect("Windows application icon");
    }
}
