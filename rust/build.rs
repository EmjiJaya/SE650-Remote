fn main() {
    println!("cargo:rerun-if-changed=assets/se650remote.ico");
    println!("cargo:rerun-if-changed=../web/templates/index.html");
    println!("cargo:rerun-if-changed=../web/static/favicon.png");
    println!("cargo:rerun-if-changed=../web/static/logo-icon.png");
    println!("cargo:rerun-if-changed=../web/static/logo-text.png");
    println!("cargo:rerun-if-changed=../web/static/logo-mix.png");

    if cfg!(target_os = "windows") {
        println!("cargo:rustc-link-lib=advapi32");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/se650remote.ico")
            .set("ProductName", "se650remote")
            .set("CompanyName", "Emji Jaya")
            .set("FileDescription", "Datavideo SE-650 Unofficial Remote Control")
            .set("LegalCopyright", "Copyright Emji Jaya | Developed by thonilux");
        if let Err(err) = res.compile() {
            println!("cargo:warning=winresource skipped: {err}");
        }
    }
}
