fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/windows/onedesk.rc");
        println!("cargo:rerun-if-changed=assets/windows/onedesk.ico");
        println!("cargo:rerun-if-changed=assets/windows/onedesk.manifest");
        // Resource 1 selects comctl32 v6 before the loader resolves GetWindowSubclass.
        // The GUI toolkit's runtime activation happens too late for static imports.
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            println!("cargo:rustc-link-arg-bin=onedesk=/MANIFEST:NO");
        }
        embed_resource::compile_for(
            "assets/windows/onedesk.rc",
            ["onedesk"],
            embed_resource::NONE,
        )
        .manifest_required()
        .expect("Windows resources must include the OneDesk icon");
    }
}
