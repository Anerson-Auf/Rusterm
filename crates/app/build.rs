fn main() {
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");
    println!("cargo:rerun-if-changed=rusterm.rc");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("rusterm.rc");
        let version = env!("CARGO_PKG_VERSION");
        let parts = format!(
            "{},{},{},0",
            env!("CARGO_PKG_VERSION_MAJOR"),
            env!("CARGO_PKG_VERSION_MINOR"),
            env!("CARGO_PKG_VERSION_PATCH")
        );
        let resource = include_str!("rusterm.rc")
            .replace("@VERSION@", version)
            .replace("@PARTS@", &parts);
        std::fs::write(&out, resource).expect("Write Windows version and icon resource");
        embed_resource::compile(out, embed_resource::NONE)
            .manifest_required()
            .expect("Windows icon resource");
    }
}
