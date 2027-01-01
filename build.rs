fn main() {
    println!("cargo::rerun-if-changed=assets/asciiris.ico");
    // Icon and version shown by Windows
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("assets/asciiris.ico")
        .set("FileDescription", "Asciiris")
        .set("ProductName", "Asciiris")
        .set("LegalCopyright", "AxolotLP")
        .compile()
        .expect("the resources are valid");
}
