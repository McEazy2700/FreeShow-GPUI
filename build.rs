fn main() {
    // Cargo otherwise watches the whole package, including new CI logs and
    // screenshots. Only a change of the embedded Windows icon needs a rerun.
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/icon.ico")
            .set("ProductName", "FreeShow GPUI")
            .set("FileDescription", "FreeShow GPUI")
            .compile()
            .expect("embed Windows icon");
    }
}
