# mh4u-monster-port

Converts MH4U 3DS large-monster archives (`emXXX.arc`, `em_data.arc`, `core_common.arc`, `core_quest.arc`, and `.mca` battle BGM streams) into Switch MHGU 1.4 enemy ARCs, icons, battle BGM `STQR v8`/`.opus`, and generated Rust `bindings.rs`.

## Usage

```bash
cargo run --release --manifest-path tools/mh4u-monster-port/Cargo.toml -- \
  --profile plugins/em090-dalamadur/port.toml \
  --dat "$MH4U_DAT" \
  --romfs "$MHGU_ROMFS" \
  --output-native plugins/em090-dalamadur/dist/em090-dalamadur/romfs/nativeNX \
  --bindings plugins/em090-dalamadur/target/assets/bindings.rs
```

## Outputs

- `arc/enemy/emXXX_YY.arc` (primary and optional companion entity):
  - Skinned `MOD 0xD4` preserving 56-bone logical IDs and sparse draw groups (`[0..13, 15..25, 100..108]`)
  - `MRL 0x22` with cutout alpha and additive superheated glow (`XfB__m00_ang`)
  - Optional severed `TailModel` (`em024_tail`)
  - Native LMT v67 motion banks (`Motion0`, `Motion2`, `Motion3`). The companion uses the body's joint 0 tracks as the parent of joint 200. [Surface checks](../../plugins/em090-dalamadur/tests/verify_surfaces.py) verify the packaged tracks and the join between the two actors.
  - Lossless `ADPCM` + `SBKR v4` + `SRQR v5` + `MSS 0x20131015` (shifted `+4096` to stay clear of GU `0x4F1974` low-ID material remap table)
  - Converted `EFL 0x20120306` + `MOD`/`MRL`/`TEX`/`EAN` dependencies + `PEL v15`
  - Converted `BDD`, `CameraBody BDD`, `HDE` (including shell beam/meteor rows), `HTS`, `DTB`, `DTT`, `DTP`, `Carve0..4`, 5 GU area tables, and GU 21-table `EMC` (folding MH4U `0x46` species branches)
  - Per-bone dynamic walkable surface `SBC\xff` resources (`EMD +0x28`)
- `GUI/mh4u/species/emXXX_YY.tex` (128×128 RGBA8 upscaled from 3DS `cmn_micon_BM_MQ_NOMIP`)
- `sound/bgm/em/bgm_emXXX_YY.stqr` + `sound/bgm/em/wav/*.opus` (48 kHz CBR Switch Opus)
- Rust `bindings.rs` exporting species IDs, resource slot lists, audio/effect/BGM paths, surface SBC paths, and extracted `MEF` animation effect spans.
