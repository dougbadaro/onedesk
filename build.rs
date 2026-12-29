fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/windows/onedesk.rc");
        println!("cargo:rerun-if-changed=assets/windows/onedesk.ico");
        embed_resource::compile_for(
            "assets/windows/onedesk.rc",
            ["onedesk"],
            embed_resource::NONE,
        )
        .manifest_required()
        .expect("Windows resources must include the OneDesk icon");
    }
}
