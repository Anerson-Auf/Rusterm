fn main() {
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");
    println!("cargo:rerun-if-env-changed=RUSTERM_BUILD_INPUTS");
    println!("cargo:rerun-if-changed=rusterm.rc");
    println!("cargo:rerun-if-changed=assets/rusterm.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("rusterm.rc");
        let version = env!("CARGO_PKG_VERSION");
        let parts = format!(
            "{},{},{},0",
            env!("CARGO_PKG_VERSION_MAJOR"),
            env!("CARGO_PKG_VERSION_MINOR"),
            env!("CARGO_PKG_VERSION_PATCH")
        );
        let icon = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/rusterm.ico").replace('\\', "/");
        let stamp = match std::env::var("RUSTERM_BUILD_INPUTS") {
            Err(std::env::VarError::NotPresent) => String::new(),
            Ok(hash) if hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) => {
                format!(
                    r#"VALUE "Comments", "Rusterm SHA256 {}\0""#,
                    hash.to_ascii_uppercase()
                )
            }
            _ => panic!("Invalid RUSTERM_BUILD_INPUTS"),
        };
        let resource = include_str!("rusterm.rc")
            .replace("@BUILD_STAMP@", &stamp)
            .replace("@ICON@", &icon)
            .replace("@VERSION@", version)
            .replace("@PARTS@", &parts);
        std::fs::write(&out, resource).expect("Write Windows version and icon resource");
        embed_resource::compile(out, embed_resource::NONE)
            .manifest_required()
            .expect("Windows icon resource");
    }
}
