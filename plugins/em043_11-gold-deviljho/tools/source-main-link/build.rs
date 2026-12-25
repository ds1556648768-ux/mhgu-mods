use std::{env,fs,path::PathBuf};
fn main() {
    // Same inclusion pattern as the shared port-kit (these two helpers are private
    // in the team's crate). Fail rather than substitute an approximate RNG.
    let path=env::var_os("GU_TEAM_BEHAVIOR_RS").map(PathBuf::from)
        .unwrap_or_else(||PathBuf::from("../../../../tools/mhfz-monster-port/src/behavior.rs"));
    println!("cargo:rerun-if-env-changed=GU_TEAM_BEHAVIOR_RS");
    println!("cargo:rerun-if-changed={}",path.display());
    let src=fs::read_to_string(path).unwrap().replace("\r\n","\n");
    let start=src.find("fn weighted_selector(").expect("shared weighted_selector");
    let end=start+src[start..].find("\n}").unwrap()+2;
    fs::write(PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("weights.rs"),&src[start..end]).unwrap();
}
