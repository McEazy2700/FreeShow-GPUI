fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/icon.ico")
            .set("ProductName", "FreeShow GPUI")
            .set("FileDescription", "FreeShow GPUI")
            .compile()
            .expect("embed Windows icon");
    }
}
