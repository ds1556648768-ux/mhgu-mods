fn main() {
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("arm") { return; }
    let script="../../../plugins/em090-dalamadur/link/switch32.ld";
    println!("cargo:rustc-link-arg=-T{script}");
    println!("cargo:rustc-link-arg=--build-id=sha1");
    println!("cargo:rerun-if-changed={script}");
}
