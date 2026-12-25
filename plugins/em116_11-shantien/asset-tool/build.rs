fn main() {
    // Reuse the real team converter at this checkout, with no edits to its
    // crate or lockfile. Strip its leading inner doc comments before include.
    let here=std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let src=here.join("../../../tools/mhfz-stage-port/src/main.rs");
    println!("cargo:rerun-if-changed={}",src.display());
    let text=std::fs::read_to_string(&src).unwrap();
    let raw=text.lines().skip_while(|l|l.starts_with("//!")).collect::<Vec<_>>().join("\n");
    let out=std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out.join("team_stage.rs"),raw).unwrap();

    // The existing m72 converter already ports FZ ColorFog onto the native
    // GU template without replacing the actor-lighting rig. Extract that
    // adapter as-is except for passing the camp/arena choice explicitly.
    let profile=here.join("../local/tower_profile.rs");
    println!("cargo:rerun-if-changed={}",profile.display());
    let src=std::fs::read_to_string(profile).unwrap().replace("\r\n","\n");
    let reader_at=src.find("fn word(").expect("existing tool field readers");
    let reader_end=src[reader_at..].find("fn xyz(").expect("existing readers end")+reader_at;
    let light_at=src.find("fn lighting(").expect("existing ColorFog adapter");
    let light_end=src[light_at..].find("\nfn original_visual(").expect("existing adapter end")+light_at;
    let light=&src[light_at..light_end];
    assert_eq!(light.matches("donor: &[u8])").count(),1);
    assert_eq!(light.matches("stem == \"m72a00d\"").count(),1);
    let light=light.replace("donor: &[u8])","donor: &[u8], camp: bool)")
        .replace("stem == \"m72a00d\"","camp");
    std::fs::write(out.join("project_stage_lighting.rs"),format!("{}\n{}", &src[reader_at..reader_end],light)).unwrap();
}
