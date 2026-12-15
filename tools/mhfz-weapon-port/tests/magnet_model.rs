use anyhow::{Context, Result, ensure};
use mhfz_resource::{
    fmod::Fmod,
    model::{TextureV, convert, extract_mesh},
    pac,
    rig::Rig,
};

#[test]
#[ignore = "requires MHFZ_DAT and the packaged magnet_spike.arc"]
fn wk451_uses_the_authored_uv_on_both_weapon_halves() -> Result<()> {
    let dat = std::path::PathBuf::from(std::env::var("MHFZ_DAT")?);
    let archive = std::fs::read(dat.join("extend/wk000.abn"))?;
    let weapon = pac::decode(pac::mha_member(&archive, "wk451.bin")?.to_vec())?;
    let mesh = pac::member(&weapon, 0)?;
    let rig = Rig::parse(&pac::member(&weapon, 1)?)?;
    let model = Fmod::parse(&mesh)?;
    for object in model.objects() {
        let converted = extract_mesh(object, Some(&rig), TextureV::Source)?;
        let uv = &object.uvs().unwrap().values;
        assert_eq!(converted.vertices.len(), uv.len());
        for (vertex, source) in converted.vertices.iter().zip(uv) {
            assert_eq!(vertex.uv.to_array(), *source);
        }
    }
    let archive = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "../../plugins/magnet-spike/dist/magnet-spike/romfs/nativeNX/arc/frontier/magnet_spike.arc",
    );
    let bytes = std::fs::read(archive)?;
    let packed = mhgu_resource::arc::entries(&bytes)?
        .into_iter()
        .find(|e| {
            e.kind == mhgu_resource::arc::MODEL && e.name == r"weapon\frontier\magnet_spike\wk451"
        })
        .context("missing packaged trial weapon")?
        .unpack()?;
    ensure!(
        packed == convert(&mesh, &rig, TextureV::Source)?,
        "packaged wk451 mapping differs from source UVs"
    );
    Ok(())
}
