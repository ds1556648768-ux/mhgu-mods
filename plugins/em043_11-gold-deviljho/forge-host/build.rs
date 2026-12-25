fn main() {
    if (std::env::var_os("CARGO_FEATURE_ORIGINAL_LEAF10").is_none() && std::env::var_os("CARGO_FEATURE_OFFLINE_NRO").is_none())
       || std::env::var("CARGO_CFG_TARGET_ARCH").as_deref()!=Ok("arm") {return;}
    println!("cargo:rerun-if-env-changed=GU_FORGE_LINKER_SCRIPT");
    let script=std::env::var_os("GU_FORGE_LINKER_SCRIPT").map(std::path::PathBuf::from).unwrap_or_else(||std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../plugins/em090-dalamadur/link/switch32.ld"));
    println!("cargo:rustc-link-arg=-T{}",script.display());
    println!("cargo:rustc-link-arg=--build-id=sha1");
    println!("cargo:rerun-if-changed={}",script.display());
}
