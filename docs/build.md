# 构建、安装与发布

[开发文档](README.md) · [按内容选回归](validation.md) · [核对安装版本](#安装和确认)

开发时构建运行时和目标插件即可。发布整合包还需要六种原生武器风格的开发成品。下面命令都从仓库根目录执行。

## 本地输入和构建

每个游戏的可执行文件、IDA 数据库和反编译导出分别放在 `research/<游戏代号>/` 下，导出目录统一命名为 `out/`。例如探险使用 `research/mhxr/libMHS.so`、`research/mhxr/libMHS.so.i64` 和 `research/mhxr/out/`。新增游戏时直接创建子目录，Git 只跟踪 `research/.gitkeep`。原始资源仍按下表配置，可放在 `game_resources/<游戏代号>/`。

从旧布局升级时，将仓库根目录下已有的 `mh4u`、`mhfz`、`mhgu`、`mhxr` 目录移入 `research/`，同时更新本地 `.env` 或终端里指向旧位置的 `MH4U_ELF`。

| 准备项 | 检查方法 |
| --- | --- |
| Rust 与 Forge | 插件目录的 `rust-toolchain.toml` 选择 nightly 和 `rust-src`。用 `cargo forge --help` 确认命令可用。插件按 ARM32 小端目标构建 |
| Python 3.11 及以上 | [项目依赖](../pyproject.toml)包含 Unicorn 2。可用 `uv sync --frozen` 准备环境，激活后检查 `python3 -c 'import unicorn'` |
| `MHXR_DAT` | 仅[爆速斧](../plugins/accel-axe/README.md)需要。Android 资源根下有 `arc_cmn/` 与 `arc_adrd/`，也支持[展开目录](../tools/mhxr-weapon-port/README.md) |
| `ELDENRING_DAT` | [褪色者的本篇资源目录](../plugins/tarnished/docs/implementation.md#资源输入)，包含 `sd/sd.bdt`。玩家动作和武器部件从 `chr`、`parts` 或 `Data3`、`Data0` 的可读条目加载。宿主工具需要 OpenSSL 开发库，详见 [发行版归档索引](../tools/eldenring-resource/README.md#发行版归档索引) |
| `MH4U_DAT` | [狱狼龙](../plugins/em057_01-stygian-zinogre/README.md)、[蛇王龙与蛇帝龙](../plugins/em090-dalamadur/README.md)和 [MH4U 地图](../plugins/mh4u-maps/README.md)需要。指向 MH4U 3DS 解包 RomFS 根，下含 `data/`、`loc/data/`、`eng/data/` 与 `sound/` |
| `MH4U_ELF` | [4U 原生动作提取](../tools/mh4u-monster-port/README.md#选招与动作派生)和狱狼龙构建读取本地 3DS ARM32 ELF。默认使用 `research/mh4u/main.elf`，其他路径用此环境变量指定。未启用提取的插件无需该文件 |
| `MHFZ_DAT` | 指向本地边境 `dat`，下含 `emmodel/`、`motion/`、`stage/`、`sound/` 与原始表 |
| `MHGU_ROMFS` | 指向 GU 1.4 原版 RomFS 根，下一层为 `nativeNX/` |
| 本地 ELF | `research/mhfz/eboot.bin.elf` 和 `research/mhgu/main.elf`。怪物动作跟踪、部分武器转换与 ARM 回放依赖它们。静态调查另用 `research/mhfz/out/` 和 `research/mhgu/out/` |
| `MHFZ_PYTHON` | 怪物原生动作跟踪使用的 Python 解释器。可通过怪物打包器的 `--python` 覆盖 |

先在当前终端设置 `MHFZ_DAT` 和 `MHGU_ROMFS`。使用项目环境时先执行 `uv sync --frozen` 和 `source .venv/bin/activate`。换终端后重新激活，确认 `python3` 能导入 Unicorn。括号中的命令遇错即停。

```sh
export MHFZ_DAT MHGU_ROMFS
export MHFZ_PYTHON="$(command -v python3)"
(
  set -e
  python3 -c 'import sys, unicorn; assert sys.version_info >= (3, 11)'
  test -f "$MHFZ_DAT/mhfdat.bin"
  test -d "$MHGU_ROMFS/nativeNX"
  test -f research/mhfz/eboot.bin.elf
  test -f research/mhgu/main.elf
  python3 plugins/mhgu-sdk-runtime/package.py
)
```

成功后检查 `plugins/mhgu-sdk-runtime/dist/mhgu-sdk/romfs/nativeNX/plugins/mhgu-sdk.nro`。少数原表回放还要求**解码后的文件路径**。`MHFZ_DECODED_DAT`、`MHFZ_DECODED_EMD`、`MHFZ_DECODED_SDT` 分别对应 `mhfdat.bin`、`mhfemd.bin`、`mhfsdt.bin`。原始目录仍传给打包器。需要从本地数据提取时见[解码原表](#解码原表)。

## 单插件构建

[MHGU 实用插件](../plugins/mhgu-utilities/README.md#构建与安装)单独构建，运行 `python3 plugins/mhgu-utilities/package.py` 即可生成可选目录。伤害数字需要同时更新 SDK 运行时。

选择一条命令验证环境。边境武器脚本的两个位置参数依次为边境数据、GU 资源。爆速斧和褪色者依次传源数据目录、GU 资源目录。省略时先读环境变量，再读仓库根目录的 `.env`。源目录分别由 `MHXR_DAT` 和 `ELDENRING_DAT` 指定，GU 目录用 `MHGU_ROMFS`。怪物与地图先传 GU 资源，再传 `--dat`。

```sh
python3 plugins/great-sword-extreme/package.py "$MHFZ_DAT" "$MHGU_ROMFS"
python3 plugins/accel-axe/package.py
python3 plugins/tarnished/package.py
python3 plugins/em110-supremacy-doragyurosu/package.py "$MHGU_ROMFS" --dat "$MHFZ_DAT"
python3 plugins/frontier-maps/package.py "$MHGU_ROMFS" --dat "$MHFZ_DAT"
python3 plugins/mh4u-maps/package.py "$MHGU_ROMFS" --dat "$MH4U_DAT"
python3 plugins/em057_01-stygian-zinogre/package.py "$MHGU_ROMFS" --dat "$MH4U_DAT"
python3 plugins/em090-dalamadur/package.py "$MHGU_ROMFS" --dat "$MH4U_DAT"
```

- [打包辅助模块](../tools/frontier_package.py)在插件目录内运行 Forge 并组装 `dist/`。武器的中间资源和怪物 `bindings.rs` 留在各自 `target/assets/`。怪物和地图可以分别构建。
- 单独测试时启用 SDK 和 `plugins/<插件>/dist/<插件>/`。插件 README 给出本地资源与专项回放要求。
- 只改 Rust 且缓存资源仍匹配时，可在插件目录运行 `cargo forge build --release`。回放和合包通常读取 `dist`，需同步本次 NRO。更改表、转换器、资源布局或公共接口后，重新运行受影响的打包脚本。

## 整合包与归档

[合包器](../tools/package_release.py)从现有开发成品重新生成 `dist/mods/`。插件需事先编译。基础包需要先构建 SDK 和下列六个风格。

```sh
(
  set -e
  python3 plugins/mhgu-sdk-runtime/package.py
  for plugin in great-sword-extreme dual-blades-extreme long-sword-extreme \
                switch-axe-extreme sword-shield-extreme gunlance-extreme
  do
    python3 "plugins/$plugin/package.py" "$MHFZ_DAT" "$MHGU_ROMFS"
  done
)
```

只组装基础包时运行以下两条命令。任何构建失败先处理，不要沿用旧 `dist`。

```sh
(
  set -e
  python3 tools/package_release.py
  python3 tools/tests/verify_packed_release.py
)
```

需要**当前全部内容**时，在六个风格构建成功后执行下列命令。合包与验证的内容开关保持一致。`--7z` 仅传给打包器。

[边境装备](../plugins/frontier-equipment/README.md)生成 `frontier_equipment.nro`、`relics.arc` 和三份名剑清单。配合同版 SDK 加载。合包用 `--include-frontier-equipment` 选入。

[磁斩锤](../plugins/magnet-spike/README.md)和[穿龙棍](../plugins/tonfa/README.md)分别用 `--include-magnet-spike` 和 `--include-tonfa` 选入。两包各含试作型和一把可独立生产的武器。

```sh
(
  set -e
  python3 plugins/frontier-equipment/package.py "$MHFZ_DAT" "$MHGU_ROMFS"
  python3 plugins/magnet-spike/package.py "$MHFZ_DAT" "$MHGU_ROMFS"
  python3 plugins/tonfa/package.py "$MHFZ_DAT" "$MHGU_ROMFS"
  python3 plugins/accel-axe/package.py
  python3 plugins/mhgu-utilities/package.py
  python3 plugins/frontier-maps/package.py "$MHGU_ROMFS" --dat "$MHFZ_DAT"
  python3 plugins/em057_11-howling-zinogre/package.py "$MHGU_ROMFS" --dat "$MHFZ_DAT"
  python3 plugins/em110-supremacy-doragyurosu/package.py "$MHGU_ROMFS" --dat "$MHFZ_DAT"
  python3 plugins/em111-voljang/package.py "$MHGU_ROMFS" --dat "$MHFZ_DAT"
  python3 plugins/em007_11-varusaburosu/package.py "$MHGU_ROMFS" --dat "$MHFZ_DAT"
  python3 plugins/mh4u-maps/package.py "$MHGU_ROMFS" --dat "$MH4U_DAT"
  python3 plugins/em057_01-stygian-zinogre/package.py "$MHGU_ROMFS" --dat "$MH4U_DAT"
  python3 plugins/em090-dalamadur/package.py "$MHGU_ROMFS" --dat "$MH4U_DAT"
  set -- --include-frontier-equipment --include-magnet-spike --include-tonfa --include-accel-axe \
         --include-frontier-maps --include-howling-zinogre --include-supremacy-doragyurosu \
         --include-voljang --include-varusaburosu --include-mh4u-maps --include-stygian-zinogre --include-dalamadur \
         --include-utilities
  python3 plugins/mhgu-sdk-runtime/tests/verify_weapon_styles.py
  python3 plugins/frontier-equipment/tests/verify_relics.py
  python3 plugins/frontier-equipment/tests/verify_effects.py
  python3 plugins/magnet-spike/tests/verify_magnet_spike.py
  python3 plugins/accel-axe/tests/verify_port.py --all-weapons
  python3 plugins/mhgu-sdk-runtime/tests/verify_item_box.py
  python3 plugins/mhgu-sdk-runtime/tests/verify_equipment_box.py
  python3 plugins/mhgu-sdk-runtime/tests/verify_equipment_manager.py
  python3 plugins/mhgu-sdk-runtime/tests/verify_weapon_views.py
  python3 plugins/mhgu-utilities/tests/verify_damage_numbers.py
  python3 plugins/em007_11-varusaburosu/tests/verify_port.py "$MHGU_ROMFS"
  python3 plugins/em007_11-varusaburosu/tests/verify_tail.py
  python3 plugins/mh4u-maps/tests/verify_m60.py
  python3 plugins/em057_01-stygian-zinogre/tests/verify_stygian.py "$MHGU_ROMFS" --dat "$MH4U_DAT" --family
  python3 plugins/em090-dalamadur/tests/verify_dalamadur.py
  python3 plugins/em090-dalamadur/tests/verify_dalamadur.py --shah
  python3 plugins/em090-dalamadur/tests/verify_surfaces.py
  python3 tools/package_release.py "$@" --7z
  python3 tools/tests/verify_packed_release.py "$@"
)
```

| 模组目录 | 内容和选择条件 |
| --- | --- |
| `0-mhgu-sdk` | 共享运行时，内置[道具箱、猎人装备箱和装备组合扩容](../plugins/mhgu-sdk-runtime/README.md#道具箱扩展) |
| `1-frontier-weapons` | 六个风格、`common.arc` 与各自私有 ARC。`--include-frontier-equipment` 加入三条名剑路线，`--include-magnet-spike` 和 `--include-tonfa` 各加入一套独立装备与插件 |
| `2-frontier-monsters` | `--include-howling-zinogre`、`--include-supremacy-doragyurosu`、`--include-voljang` 或 `--include-varusaburosu` 选择相应怪物与任务 |
| `3-frontier-maps` | 用 `--include-frontier-maps` 加入地图包。怪物开关不影响此目录 |
| `4-xr-weapons` | 用 `--include-accel-axe` 加入探险爆速斧、独立 ARC、图标和装备清单 |
| `5-mhgu-utilities` | 用 `--include-utilities` 加入[实用插件](../plugins/mhgu-utilities/README.md)。伤害数字默认只显示本人的命中，可单独停用该目录 |
| `6-mh4u-monsters` | 用 `--include-stygian-zinogre` 加入[狱狼龙](../plugins/em057_01-stygian-zinogre/README.md)及三条禁足地任务，可单独启用。用 `--include-dalamadur` 加入[蛇王龙与蛇帝龙](../plugins/em090-dalamadur/README.md)两对实体、登场演出、BGM、素材、报酬与三场常规任务 |
| `7-mh4u-maps` | 用 `--include-mh4u-maps`（别名 `--include-speartip-crag`）加入[千剑山](../plugins/mh4u-maps/README.md)地图包。未启用时蛇王龙和蛇帝龙任务因 `required_map: 60` 自动保持锁定 |
| `8-er-weapons` | 用 `--include-tarnished` 加入[褪色者](../plugins/tarnished/README.md)、碎星大剑、独立 ARC、图标和装备清单。默认关闭 |

只更新极吼时，可单用 `--include-howling-zinogre`，保留已安装的地图包。要让整合包同时包含古迹，再加 `--include-frontier-maps`。游戏内未登记古迹时，极吼的三个任务保持锁定。

`--7z` 默认输出 `dist/mhgu边境-YYYYMMDDHHMM.7z`，也可指定文件或目录，并将根目录的 `CHANGELOG.md` 一并写入归档顶层。环境需有 `7zz`、`7z` 或支持 7zip 的 `bsdtar`。验收脚本检查合包目录的依赖、引用和加载顺序。交付压缩包时另解压到空目录，用 `diff -qr -x CHANGELOG.md dist/mods "$EXTRACTED_MODS"` 和 `cmp CHANGELOG.md "$EXTRACTED_MODS/CHANGELOG.md"` 比对文件树与更新日志。新增插件时同步修改合包清单和[验证器](../tools/tests/verify_packed_release.py)。

## 安装和确认

1. 退出游戏，备份原有模组与测试存档。开发散装和整合包选一套。停用旧 `style-registry`、重复 SDK 和同名内容。
2. 在 MHGURecomp 的 Forge 模组目录中整目录更新所需模组。保留 `模组名/romfs/nativeNX/`，避免在中间多套一层 `mods/`。资源变动时一并更新 NRO、ARC、表和地图依赖。
3. 将 `MHGU_MODS` 指向实际启用的模组根。下例逐一核对本次合包中包含的模组。输出为空且退出码为 0 表示这些目录与构建成品一致。另查是否还启用了旧版或同名散装。

```sh
(
  set -e
  test -d "$MHGU_MODS"
  for mod in dist/mods/*; do
    diff -qr "$mod" "$MHGU_MODS/${mod##*/}"
  done
)
```

4. 重启后核对 Forge 初始化、内容登记和本次任务实际加载的资源。确认角色选择、任务依赖和[角色存档](../plugins/mhgu-sdk-runtime/docs/equipment.md#角色存档)。联机使用同一套文件。登记成功后仍要按[验收指引](validation.md)进入任务复现。

## 解码原表

已有匹配的解码文件时直接设置相应变量即可。没有时可在临时目录用仓库的 [pac::decode](../tools/mhfz-resource/src/pac.rs) 逐层解开 ECD、EXF 和 JKR。此例在本机保留副本，原文件不变。

<details>
<summary>用仓库里的 Rust 解析器生成三份解码表</summary>

```sh
tables="$(mktemp -d)"
mkdir "$tables/src"
cat > "$tables/Cargo.toml" <<EOF
[package]
name = "local-tables"
version = "0.1.0"
edition = "2024"
[dependencies]
mhfz-resource = { path = "$PWD/tools/mhfz-resource" }
EOF
cat > "$tables/src/main.rs" <<'EOF'
use std::{env, fs, path::PathBuf};
fn main() {
    let dat = PathBuf::from(env::var_os("MHFZ_DAT").unwrap());
    let out = PathBuf::from(env::args_os().nth(1).unwrap());
    for name in ["mhfdat.bin", "mhfemd.bin", "mhfsdt.bin"] {
        let data = mhfz_resource::pac::decode(fs::read(dat.join(name)).unwrap()).unwrap();
        fs::write(out.join(name), data).unwrap();
    }
}
EOF
cargo run --quiet --release --manifest-path "$tables/Cargo.toml" -- "$tables"
export MHFZ_DECODED_DAT="$tables/mhfdat.bin"
export MHFZ_DECODED_EMD="$tables/mhfemd.bin"
export MHFZ_DECODED_SDT="$tables/mhfsdt.bin"
```

</details>
