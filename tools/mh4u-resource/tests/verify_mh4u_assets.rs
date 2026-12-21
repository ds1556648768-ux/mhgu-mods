use mh4u_resource::{arc, audio, effect, emc, etd, lmd, model, mrl, opus, sbc, sdl, sound, tex};
use std::{fs, path::PathBuf};

fn mh4u_root() -> PathBuf {
    if let Ok(p) = std::env::var("MH4U_DAT") {
        let path = PathBuf::from(p);
        if path.is_dir() {
            return path;
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game_resources/mh4u")
}

#[test]
fn lmt_end_needs_a_complete_clip_outside_the_directory() {
    let mut lmt = [0u8; 16 + 56];
    lmt[..8].copy_from_slice(b"LMT\0C\x00\x02\x00");
    lmt[8..12].copy_from_slice(&16u32.to_le_bytes());
    lmt[24..28].copy_from_slice(&177u32.to_le_bytes());
    assert_eq!(effect::lmt_clip_end(&lmt, 0).unwrap(), 177);
    assert!(effect::lmt_clip_end(&lmt, 1).is_err());
    assert!(effect::lmt_clip_end(&lmt, 2).is_err());
    assert!(effect::lmt_clip_end(&lmt[..71], 0).is_err());
    assert!(effect::lmt_clip_end(&lmt[..15], 0).is_err());
    lmt[4] = 66;
    assert!(effect::lmt_clip_end(&lmt, 0).is_err());
    lmt[4] = 67;
    for offset in [8u32, 12, u32::MAX] {
        lmt[8..12].copy_from_slice(&offset.to_le_bytes());
        assert!(effect::lmt_clip_end(&lmt, 0).is_err());
    }
}

#[test]
fn separates_mef_layers_from_surface_selection() {
    for (surface, expected) in [3, 5, 9, 17, 33, 65].into_iter().enumerate() {
        assert_eq!(effect::surface_mask(0, surface as u8).unwrap(), expected);
        assert_eq!(
            effect::surface_mask(0x1000 << surface, 0).unwrap(),
            expected
        );
    }
    assert_eq!(effect::surface_mask(0x3000, 4).unwrap(), 3);
    assert_eq!(effect::surface_mask(0xe000, 0).unwrap(), 17);
    assert!(effect::surface_mask(0, 6).is_err());

    let entry = effect::PelEntry {
        efl_path: "ground".into(),
        index: 0,
        offset: [0.; 3],
        rotation: [0.; 3],
        scale: [1.; 3],
        generator_mask: 1,
        stage_color: false,
        surface_mask: effect::surface_mask(0x226, 0).unwrap(),
    };
    let pel = effect::encode_gu_pel(&[entry], &[0xff; 160]).unwrap();
    let start = 16 + 1 + "ground".len() + 1;
    assert_eq!(&pel[start + 72..start + 80], &[1, 0, 0, 0, 3, 0, 0, 0]);
}

#[test]
fn converts_actor_push_sphere_without_moving_recognition_into_it() {
    let mut raw = vec![0; 0xc0];
    raw[..4].copy_from_slice(b"emd\0");
    raw[12..16].copy_from_slice(&1.0f32.to_le_bytes());
    raw[0x10] = 8;
    raw[0x11] = 3;
    raw[0x20..0x24].copy_from_slice(&0xc0u32.to_le_bytes());
    raw[0x50..0x54].copy_from_slice(&0xf4u32.to_le_bytes());
    raw[0x58..0x5c].copy_from_slice(&0x128u32.to_le_bytes());
    raw[0x54..0x58].copy_from_slice(&0xc0u32.to_le_bytes());
    raw.extend((1..=13).flat_map(|n| (n as f32).to_le_bytes()));
    raw.extend((14..=26).flat_map(|n| (n as f32).to_le_bytes()));
    raw.extend([8, 7, 0, 0]);
    let emd = etd::EmdFile::parse(&raw).unwrap();
    let dtb = emd.encode_gu_dtb(0);
    assert_eq!(&dtb[25..27], &[8, 3]);
    assert_eq!(&dtb[54..106], &raw[0xf4..0x128]);
    assert_eq!(&dtb[106..158], &raw[0xf4..0x128]);
    assert_eq!(&dtb[17..20], &[2, 1, 1]);
    assert_eq!(&dtb[158..210], &raw[0xc0..0xf4]);
    assert_eq!(&dtb[210..212], &1800i16.to_le_bytes());

    let with_shiny = emd.encode_gu_dtb(3);
    assert_eq!(with_shiny[20], 1);
    assert_eq!(with_shiny[54], 3);
    assert_eq!(&with_shiny[55..], &dtb[54..]);
    raw[0x10] = 9;
    let special = etd::EmdFile::parse(&raw).unwrap();
    assert_eq!(special.encode_gu_dtb(0)[25], 11);
    raw[0xc0..0xc4].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(etd::EmdFile::parse(&raw).is_err());
    raw[0xc0..0xc4].fill(0);
    raw[0xc0 + 48..0xf4].fill(0);
    assert!(etd::EmdFile::parse(&raw).is_err());
    raw[0xc0 + 48..0xf4].copy_from_slice(&100.0f32.to_le_bytes());
    raw.pop();
    assert!(etd::EmdFile::parse(&raw).is_err());
    raw[0x54..0x58].fill(0);
    assert!(etd::EmdFile::parse(&raw).is_err());
}

#[test]
fn resolves_a_subspecies_battle_track_by_its_shared_wave() {
    let path = mh4u_root().join("sound/bgm/battle/bgm_bat.stq");
    if !path.is_file() {
        return;
    }
    let mut raw = fs::read(path).unwrap();
    assert_eq!(sound::battle_wave(&raw, 21).unwrap(), "bgm_em048");
    assert!(sound::battle_wave(&raw, 500).is_err());
    assert!(sound::battle_wave(&raw[..960], 21).is_err());
    let index = 960 + 21 * 100 + 92;
    raw[index..index + 4].copy_from_slice(&26u32.to_le_bytes());
    assert!(sound::battle_wave(&raw, 21).is_err());
}

#[test]
fn parses_all_speartip_crag_and_dalamadur_resources() {
    let root = mh4u_root();
    if !root.join("data/em024.arc").is_file() {
        eprintln!("skipping local MH4U asset test (MH4U_DAT not present)");
        return;
    }

    let arc_paths = [
        "loc/data/m08.arc",
        "loc/data/m08a00.arc",
        "loc/data/m08a01.arc",
        "eng/data/m08_map.arc",
        "eng/data/m08a00_map.arc",
        "eng/data/m08a01_map.arc",
        "data/em024.arc",
        "data/em083.arc",
    ];

    let mut tex_count = 0usize;
    let mut mod_count = 0usize;
    let mut mrl_count = 0usize;
    let mut sbc_count = 0usize;
    let mut sdl_count = 0usize;
    let mut emc_count = 0usize;
    let mut wave_count = 0usize;

    for rel in arc_paths {
        let assets = arc::read_arc(&root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
        for a in &assets {
            match a.kind {
                arc::TEXTURE => {
                    let t = tex::decode(&a.data)
                        .unwrap_or_else(|e| panic!("{rel} TEX {}: {e}", a.name));
                    assert_eq!(t.face_rgba.len(), usize::from(t.faces));
                    assert_eq!(
                        t.face_rgba[0].len(),
                        (t.width as usize) * (t.height as usize) * 4
                    );
                    tex_count += 1;
                }
                arc::MODEL => {
                    let m = model::ModFile::parse(&a.data)
                        .unwrap_or_else(|e| panic!("{rel} MOD {}: {e}", a.name));
                    assert!(!m.meshes.is_empty(), "{rel} MOD {} empty", a.name);
                    if a.name == r"enemy\em024\mod\em024" {
                        assert_eq!(m.bones.len(), 56);
                        assert_eq!(m.meshes.len(), 51);
                        assert_eq!(m.material_names.len(), 8);
                        let uv = m.meshes[0].vertices[0].uv;
                        assert_eq!(uv.to_array(), [0.11199951, 0.59643555]);
                    }
                    if a.name == r"stage\m08d\m08a01d\m08a01d" {
                        assert_eq!(m.group_ids, vec![0, 51, 52]);
                        let v = &m.meshes[0].vertices[0];
                        assert_eq!(v.uv.to_array(), [4.4335938, -1.6132813]);
                        assert_eq!(v.color, [69, 70, 73, 255]);
                    }
                    if a.name == r"stage\m08d\m08a01d\m08a01d-k02\m08a01d-k02" {
                        assert_eq!(m.group_ids, vec![0, 50]);
                    }
                    mod_count += 1;
                }
                arc::MATERIAL => {
                    let mr = mrl::MrlFile::parse(&a.data)
                        .unwrap_or_else(|e| panic!("{rel} MRL {}: {e}", a.name));
                    assert!(!mr.materials.is_empty(), "{rel} MRL {} empty", a.name);
                    if a.name == r"stage\m08d\m08a01d\m08a01d" {
                        assert_eq!(mr.materials[8].uv_scroll.map(|u| u.duration), Some(3000));
                    }
                    mrl_count += 1;
                }
                arc::COLLISION => {
                    let s = sbc::SbcFile::parse(&a.data)
                        .unwrap_or_else(|e| panic!("{rel} SBC {}: {e}", a.name));
                    let gu = s
                        .to_gu_sbc()
                        .unwrap_or_else(|e| panic!("{rel} SBC->GU {}: {e}", a.name));
                    assert!(gu.starts_with(b"SBC\xff"));
                    sbc_count += 1;
                }
                arc::SCHEDULER => {
                    let gu = sdl::convert_v21_to_v22(&a.data, |s| s.replace("m08", "m60"))
                        .unwrap_or_else(|e| panic!("{rel} SDL {}: {e}", a.name));
                    assert!(gu.starts_with(b"SDL\0\x16\0"));
                    if a.name == r"stage\m08d\m08a01d\sdl\m08a01d-k00" {
                        // Verify mpModel resource-path preserves 0x58a15856 rModel prefix and rewritten path.
                        let needle = [0x56, 0x58, 0xa1, 0x58];
                        let pos = gu
                            .windows(4)
                            .position(|w| w == needle)
                            .expect("rModel hash in SDL v22");
                        let path = std::str::from_utf8(
                            &gu[pos + 4
                                ..gu[pos + 4..].iter().position(|&b| b == 0).unwrap() + pos + 4],
                        )
                        .unwrap();
                        assert_eq!(path, r"stage\m60d\m60a01d\m60a01d-k00\m60a01d-k00");
                    }
                    sdl_count += 1;
                }
                arc::ENEMY_CMD => {
                    let e = emc::EmcFile::parse(&a.data)
                        .unwrap_or_else(|err| panic!("{rel} EMC {}: {err}", a.name));
                    assert_eq!(e.tables.len(), 23);
                    let gu = e
                        .encode_gu()
                        .unwrap_or_else(|err| panic!("{rel} EMC->GU {}: {err}", a.name));
                    assert_eq!(u32::from_le_bytes(gu[8..12].try_into().unwrap()), 21);
                    emc_count += 1;
                }
                arc::SOUND_WAVE => {
                    let gu = audio::madp_to_gu_switch_adpcm(&a.data)
                        .unwrap_or_else(|e| panic!("{rel} MADP {}: {e}", a.name));
                    assert_eq!(&gu[..8], &[2, 0, 0, 0, 1, 0, 0, 1]);
                    wave_count += 1;
                }
                _ => {}
            }
        }
    }

    assert_eq!(tex_count, 95);
    assert!(mod_count >= 25);
    assert!(mrl_count >= 25);
    assert_eq!(sbc_count, 8);
    assert!(sdl_count >= 15);
    assert_eq!(emc_count, 3);
    assert_eq!(wave_count, 197);

    // Verify all 5 MCA BGM / ambient streams decode cleanly.
    for mca in [
        "sound/bgm/stage/wav/bgm_em024.mca",
        "sound/bgm/stage/wav/bgm_em024_2.mca",
        "sound/bgm/str_map/m08/wav/m08_a00d.mca",
        "sound/bgm/str_map/m08/wav/m08_a01d.mca",
    ] {
        let raw = fs::read(root.join(mca)).unwrap();
        let pcm = audio::decode_madp_pcm(&raw).unwrap_or_else(|e| panic!("{mca}: {e}"));
        assert_eq!(pcm.channels, 2);
        assert_eq!(pcm.sample_rate, 32728);
        assert_eq!(pcm.samples.len(), (pcm.sample_count as usize) * 2);
        assert!(pcm.loop_end > pcm.loop_start);
    }

    // Verify LMD parsing on core_common.arc.
    let core = arc::read_arc(&root.join("eng/data/core_common.arc")).unwrap();
    let maps = lmd::parse(
        &arc::find_asset(&core, r"eng\msg\common\mapName_eng", arc::LMD)
            .unwrap()
            .data,
    )
    .unwrap();
    assert_eq!(maps[7], "S. Crag");
    let monsters = lmd::parse(
        &arc::find_asset(&core, r"eng\msg\emName_eng", arc::LMD)
            .unwrap()
            .data,
    )
    .unwrap();
    assert_eq!(monsters[24], "Dalamadur");
    assert_eq!(monsters[83], "Dalamadur");

    // Verify 3DS PICA200 RGBA4444 icon sheet decoding (`cmn_micon_BM_MQ_NOMIP`).
    let micon = tex::decode(
        &arc::find_asset(
            &core,
            r"eng\lyt\common\texture\cmn_micon_BM_MQ_NOMIP",
            arc::TEXTURE,
        )
        .unwrap()
        .data,
    )
    .unwrap();
    assert_eq!(
        (micon.width, micon.height, micon.format),
        (512, 512, tex::FMT_RGBA4444)
    );
    // Dalamadur head icon sits at cell (row=10, col=2) -> x=72..108, y=360..396.
    let micon_rgba = micon.rgba();
    let head_opaque = (360..396usize)
        .flat_map(|y| (72..108usize).map(move |x| micon_rgba[(y * 512 + x) * 4 + 3]))
        .filter(|&a| a > 0)
        .count();
    assert!(
        head_opaque > 400,
        "expected opaque Dalamadur icon pixels, got {head_opaque}"
    );

    // Verify em024 & em083 ETD/EMD parsing and GU BDD/HDE/HTS/DTT encoding.
    let em_data = arc::read_arc(&root.join("data/em_data.arc")).unwrap();
    let break_rows = |emd: &etd::EmdFile| {
        emd.breaks
            .iter()
            .map(|row| (row.part, row.count, row.condition))
            .collect::<Vec<_>>()
    };
    let wolf = arc::find_asset(&em_data, r"enemy\em049\data\em049", etd::EMD_KIND).unwrap();
    assert_eq!(
        break_rows(&etd::EmdFile::parse(&wolf.data).unwrap()),
        [(0, 1, 8), (0, 2, 2), (3, 1, 3), (4, 1, 3), (2, 1, 4)]
    );
    let e24_etd = etd::EtdFile::parse(
        &arc::find_asset(&em_data, r"enemy\em024\data\em024", etd::ETD_KIND)
            .unwrap()
            .data,
    )
    .unwrap();
    assert_eq!(e24_etd.base_hp, 17600);
    assert_eq!(e24_etd.attacks.len(), 69);
    assert_eq!(e24_etd.shape_groups.len(), 26);
    assert_eq!(e24_etd.hitzones_normal[0].values[..3], [67, 67, 50]);
    assert_eq!(e24_etd.hitzones_alt[1].values[..3], [80, 80, 90]);
    let hde = e24_etd.encode_gu_hde().unwrap();
    assert_eq!(hde.len(), 16 + 69 * 32);
    let hts = e24_etd.encode_gu_hts().unwrap();
    assert!(hts.starts_with(b"HTS\0"));
    let dtt = e24_etd.encode_gu_dtt().unwrap();
    assert!(dtt.starts_with(b"DTT\0"));

    let e24_emd = etd::EmdFile::parse(
        &arc::find_asset(&em_data, r"enemy\em024\data\em024", etd::EMD_KIND)
            .unwrap()
            .data,
    )
    .unwrap();
    assert_eq!(e24_emd.body.len(), 61);
    assert_eq!(
        break_rows(&e24_emd),
        [
            (0, 1, 8),
            (0, 4, 0),
            (1, 3, 0x83),
            (2, 3, 0x83),
            (3, 1, 8),
            (3, 2, 1),
            (4, 1, 8),
            (4, 2, 2)
        ]
    );
    assert_eq!(e24_emd.camera_body.len(), 34);
    assert_eq!(e24_emd.surface_sets.len(), 3);
    assert_eq!(e24_emd.surface_sets[0].len(), 0);
    assert_eq!(e24_emd.surface_sets[1].len(), 34);
    assert_eq!(e24_emd.surface_sets[2].len(), 28);
    let e24_sbcs = e24_emd.encode_bone_surface_sbcs(1).unwrap();
    assert_eq!(
        e24_sbcs.iter().map(|&(b, _)| b).collect::<Vec<_>>(),
        vec![1, 2, 3, 4, 5]
    );
    for (_, sbc_bytes) in &e24_sbcs {
        assert!(sbc_bytes.starts_with(b"SBC\xff"));
    }
    let bdd = e24_emd.encode_gu_bdd().unwrap();
    assert_eq!(bdd.len(), 16 + 62 * 44);

    let e83_etd = etd::EtdFile::parse(
        &arc::find_asset(&em_data, r"enemy\em083\data\em083", etd::ETD_KIND)
            .unwrap()
            .data,
    )
    .unwrap();
    assert_eq!(e83_etd.attacks.len(), 23);
    assert_eq!(e83_etd.shape_groups.len(), 10);
    let e83_emd = etd::EmdFile::parse(
        &arc::find_asset(&em_data, r"enemy\em083\data\em083", etd::EMD_KIND)
            .unwrap()
            .data,
    )
    .unwrap();
    assert_eq!(e83_emd.surface_sets.len(), 2);
    assert_eq!(break_rows(&e83_emd), [(5, 1, 0), (6, 1, 1), (7, 1, 8)]);
    assert_eq!(e83_emd.surface_sets[1].len(), 7);
    for emd in [&e24_emd, &e83_emd] {
        assert_eq!(emd.push_priority, 9);
        assert_eq!(&emd.push_sphere[4..8], &100.0f32.to_le_bytes());
        assert_eq!(&emd.push_sphere[48..], &100.0f32.to_le_bytes());
    }
    let e83_sbcs = e83_emd.encode_bone_surface_sbcs(1).unwrap();
    assert_eq!(
        e83_sbcs.iter().map(|&(b, _)| b).collect::<Vec<_>>(),
        vec![140, 141, 142]
    );

    // Verify em024_cmd 0x46 folding (361B -> 284B for normal species 24, 207B for sub 110).
    let em024_arc = arc::read_arc(&root.join("data/em024.arc")).unwrap();
    let e24_cmd_raw = &arc::find_asset(&em024_arc, r"enemy\em024\data\em024_cmd", arc::ENEMY_CMD)
        .unwrap()
        .data;
    let mut e24_emc = emc::EmcFile::parse(e24_cmd_raw).unwrap();
    assert_eq!(e24_emc.tables[0][0].len(), 361);
    assert_eq!(e24_emc.fold_species_checks(24).unwrap(), 7);
    assert_eq!(e24_emc.tables[0][0].len(), 284);
    let mut e24_sub = emc::EmcFile::parse(e24_cmd_raw).unwrap();
    assert_eq!(e24_sub.fold_species_checks(110).unwrap(), 7);
    assert_eq!(e24_sub.tables[0][0].len(), 207);

    // Verify SNDB -> SBKR, SREQ -> SRQR, MSS -> MSS lossless conversion on em024.arc.
    let sndb_raw = &arc::find_asset(
        &em024_arc,
        r"sound\se\em\em024\snd_em024",
        sound::MH4U_SNDB_KIND,
    )
    .unwrap()
    .data;
    let (sbkr, waves) =
        sound::sndb_to_gu_sbkr(sndb_raw, |w| w.replace("em024", "em090_00")).unwrap();
    assert!(sbkr.starts_with(b"SBKR\x04\0\0\0"));
    assert_eq!(waves.len(), 73);
    let sreq_raw = &arc::find_asset(
        &em024_arc,
        r"sound\se\em\em024\snd_em024",
        sound::MH4U_SREQ_KIND,
    )
    .unwrap()
    .data;
    let srqr = sound::sreq_to_gu_srqr(
        sreq_raw,
        r"sound\se\em\em090_00\snd_em090_00",
        sound::GU_CUSTOM_CUE_OFFSET,
    )
    .unwrap();
    assert!(srqr.starts_with(b"SRQR\x05\0\0\0"));
    let mss_raw = &arc::find_asset(&em024_arc, r"sound\call\em\em024", sound::MH4U_MSS_KIND)
        .unwrap()
        .data;
    let gu_mss = sound::mss_to_gu_mss(mss_raw, sound::GU_CUSTOM_CUE_OFFSET).unwrap();
    assert_eq!(&gu_mss[..8], &[b'M', b'S', b'S', 0, 0x15, 0x10, 0x13, 0x20]);

    // Verify MEF v9 (70 defs) + LMT event group 2 (312 spans) + 23 EFL conversions.
    let mut mef_defs = Vec::new();
    for name in [r"effect\mef\em\em024_0", r"effect\mef\em\em024_1"] {
        mef_defs.extend(
            effect::parse_mef(
                &arc::find_asset(&em024_arc, name, effect::MEF_KIND)
                    .unwrap()
                    .data,
            )
            .unwrap(),
        );
    }
    assert_eq!(mef_defs.len(), 70);
    let mut spans = Vec::new();
    for (bank, name) in [
        (0u8, r"enemy\em024\mot\em024_0"),
        (2u8, r"enemy\em024\mot\em024_2"),
        (3u8, r"enemy\em024\mot\em024_3"),
    ] {
        spans.extend(
            effect::extract_lmt_effect_spans(
                &arc::find_asset(&em024_arc, name, arc::MOTION_LIST)
                    .unwrap()
                    .data,
                bank,
            )
            .unwrap(),
        );
    }
    assert_eq!(spans.len(), 312);
    let efl_count = em024_arc
        .iter()
        .filter(|a| a.kind == effect::EFL_KIND)
        .map(|a| {
            let (gu, _) = effect::efl_4u_to_gu(&a.data, |_| None).unwrap();
            assert_eq!(
                u32::from_le_bytes(gu[4..8].try_into().unwrap()),
                effect::GU_EFL_VERSION
            );
        })
        .count();
    assert_eq!(efl_count, 23);

    // Verify battle STQR v8 builder against local GU bgm_bt.stqr if available.
    let bgm_bt = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../game_resources/mhgu/nativeNX/sound/bgm/battle/bgm_bt.stqr");
    if bgm_bt.is_file() {
        let tpl = fs::read(&bgm_bt).unwrap();
        let dummy = opus::SwitchOpusMeta {
            data_size: 0x10000,
            total_samples: 480000,
            channels: 2,
            sample_rate: 48000,
            loop_start: 48000,
            loop_end: 480000,
        };
        let stqr = opus::build_battle_stqr_v8(
            &tpl,
            &[
                (1, r"sound\bgm\em\wav\bgm_em090_p1", dummy),
                (2, r"sound\bgm\em\wav\bgm_em090_p2", dummy),
            ],
        )
        .unwrap();
        assert!(stqr.starts_with(b"STQR\x08\0\0\0"));
        assert_eq!(u32::from_le_bytes(stqr[8..12].try_into().unwrap()), 2);
        assert_eq!(u32::from_le_bytes(stqr[12..16].try_into().unwrap()), 2);
    }
}

#[test]
fn stage_masks_and_blended_normals_follow_source_draws() {
    use mhgu_resource::mrl::{StageBlendMode, StageDepth};
    for (area, model_name, slot) in [("m03a08", "m03a08d", 4), ("m04a04", "m04a04d-a03", 0)] {
        let path = mh4u_root().join(format!("loc/data/{area}.arc"));
        if !path.is_file() {
            continue;
        }
        let assets = arc::read_arc(&path).unwrap();
        let data = |kind| {
            assets
                .iter()
                .find(|a| a.kind == kind && a.name.ends_with(model_name))
                .unwrap()
                .data
                .as_slice()
        };
        let model = model::ModFile::parse(data(arc::MODEL)).unwrap();
        let mrl = mrl::MrlFile::parse(data(arc::MATERIAL)).unwrap();
        let mat = mrl.find_by_name(&model.material_names[slot]).unwrap();
        let draws = model
            .meshes
            .iter()
            .filter(|m| usize::from(m.material_index) == slot);
        let surface = mat.stage_surface("renamed", 0, draws).unwrap();
        assert!(!surface.material.unlit);
        if area == "m03a08" {
            let source = mat.standard.unwrap();
            assert_eq!(source.specular_mask_ex, 5);
            assert_eq!(source.specular, [1.; 3]);
            assert!((surface.specular[0] - 0.1255934).abs() < 0.000001);
        } else {
            assert!(mat.normal_tex.is_some());
            assert_eq!(surface.material.blend, StageBlendMode::AlphaBlend);
            assert!(matches!(surface.pass.depth, StageDepth::Test));
            assert!(!surface.material.two_sided);
        }
    }
}

#[test]
fn converts_area_schedules_and_materials_across_maps() {
    let dir = mh4u_root().join("loc/data");
    if !dir.is_dir() {
        return;
    }
    let (mut schedules, mut rigs, mut draws) = (0, 0, 0);
    for file in fs::read_dir(dir).unwrap() {
        let path = file.unwrap().path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(stem) = name.strip_suffix(".arc") else {
            continue;
        };
        let [b'm', a, b, b'a', c, d] = stem.as_bytes() else {
            continue;
        };
        if ![a, b, c, d].iter().all(|x| x.is_ascii_digit()) {
            continue;
        }
        let raw = fs::read(&path).unwrap();
        for entry in arc::entries(&raw).unwrap() {
            if entry.kind == arc::MATERIAL {
                let file = mrl::MrlFile::parse(&entry.unpack().unwrap())
                    .unwrap_or_else(|e| panic!("{}: {e:#}", entry.name));
                for m in file.materials {
                    let surface = m
                        .stage_surface(
                            "anonymous",
                            m.albedo_tex.unwrap_or_default(),
                            std::iter::empty(),
                        )
                        .unwrap_or_else(|e| panic!("{}: {e:#}", entry.name));
                    assert_eq!(surface.material.two_sided, (m.raster_state & 0xfff) >= 0xec);
                    assert_eq!(surface.pass.alpha_ref, m.flags.to_le_bytes()[1]);
                    assert_eq!(
                        surface.pass.bias,
                        u8::try_from((m.flags >> 16) & 15).unwrap()
                    );
                    draws += 1;
                }
                continue;
            }
            if entry.kind != arc::SCHEDULER {
                continue;
            }
            let src = entry.unpack().unwrap();
            let gu = sdl::convert_v21_to_v22(&src, |s| format!("renamed/{s}"))
                .unwrap_or_else(|e| panic!("{}: {e:#}", entry.name));
            assert_eq!(&gu[..6], b"SDL\0\x16\0");
            assert_eq!(&src[8..20], &gu[8..20]);
            let word = |b: &[u8], at: usize| {
                u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize
            };
            // Type 11 in v21 is type 13 in v22. Offset zero clears the
            // active resource. It is not a path at the start of the pool.
            let source_end = word(&src, 20);
            let mut keys = Vec::new();
            for i in 0..u16::from_le_bytes(src[6..8].try_into().unwrap()) as usize {
                let at = 24 + i * 24;
                if src[at] == 11 {
                    let count = u16::from_le_bytes(src[at + 2..at + 4].try_into().unwrap());
                    let data = word(&src, at + 20);
                    keys.extend((0..usize::from(count)).map(|j| word(&src, data + 4 * j)));
                }
            }
            let mut keys = keys.into_iter();
            let rows = u16::from_le_bytes(gu[6..8].try_into().unwrap()) as usize;
            let end = word(&gu, 20);
            let label = |i: usize| {
                gu[end + word(&gu, 24 + i * 32 + 8)..]
                    .split(|&v| v == 0)
                    .next()
                    .unwrap()
            };
            for i in 0..rows {
                let at = 24 + i * 32;
                let n = u16::from_le_bytes(gu[at + 2..at + 4].try_into().unwrap()) as usize;
                if n == 0 {
                    continue;
                }
                let time = word(&gu, at + 24);
                let data = word(&gu, at + 28);
                assert!(time >= 24 + 32 * rows && time + 4 * n <= data && data < end);
                assert_eq!(data % 16, 0);
                match gu[at] {
                    12 => {
                        for j in 0..n {
                            let object = word(&gu, data + 4 * j);
                            assert!(object < rows, "{}", entry.name);
                            if label(i) == b"mpTargetLight" {
                                assert_eq!(label(object), b"PL01-InfiniteLight");
                            }
                        }
                    }
                    13 => {
                        for j in 0..n {
                            let from = keys.next().expect("extra resource key");
                            let to = word(&gu, data + 4 * j);
                            assert_eq!(to == 0, from == 0, "{}", entry.name);
                            if from != 0 {
                                let input = source_end + from;
                                let output = end + to;
                                assert_eq!(word(&src, input), word(&gu, output));
                                let original = src[input + 4..].split(|&v| v == 0).next().unwrap();
                                let renamed = gu[output + 4..].split(|&v| v == 0).next().unwrap();
                                assert_eq!(renamed.strip_prefix(b"renamed/"), Some(original));
                            }
                        }
                    }
                    _ => {}
                }
            }
            assert_eq!(keys.next(), None, "{}", entry.name);
            schedules += 1;
            rigs += usize::from(entry.name.ends_with("-f"));
        }
    }
    assert!(schedules >= rigs && rigs > 0 && draws > 0);
    eprintln!("{schedules} area schedules, {rigs} light rigs, {draws} material rows");
}
