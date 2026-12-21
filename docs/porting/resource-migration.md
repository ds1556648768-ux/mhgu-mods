# 资源转换器迁移

转换器只接受当前配置。维护旧插件时，先核对构建入口，再检查怪物清单。新插件直接参照[公共格式](../../tools/monster-port/README.md)和对应系列的转换器 README。

## 1. 更新工具路径和依赖

从仓库根目录检查插件、自动化脚本和独立的资源构建包。下表中的路径均相对于 `tools/`。

| 旧引用 | 当前入口 | 需要修改的地方 |
| --- | --- | --- |
| `mhfz2mhgu` | [mhfz-weapon-port](../../tools/mhfz-weapon-port/README.md) | 边境武器的 `--manifest-path`、可执行文件名和缓存路径 |
| `mhfz2mhgu/crates/mhf-resource`、`mhfz2mhgu` 的共用模块 | [mhfz-resource](../../tools/mhfz-resource/README.md) | Cargo 路径依赖、Rust 导入和调用 |
| `mhxr2mhgu` | [mhxr-weapon-port](../../tools/mhxr-weapon-port/README.md) | 探险武器转换库由插件的[资源构建包](../../plugins/accel-axe/assets/Cargo.toml)调用，位置参数仍为 `MHXR_DAT MHGU_ROMFS OUT` |
| 探险转换器内的归档、模型、纹理、动作、音频模块 | [mhxr-resource](../../tools/mhxr-resource/README.md) | 导入 `mhxr_resource::{arcc, mod_v5, mrl, tex_v9, lmt, sound}` |

`mhfz-monster-port`、`mh4u-monster-port` 和场地转换器保留各自的入口。共享读取和转换逻辑放在系列资源库，参考 [MH4U 的分层](../../tools/mh4u-resource/README.md)。例如同在 `tools/` 下的边境转换器使用以下依赖。

```toml
[dependencies]
mhfz-resource = { path = "../mhfz-resource" }
```

把 `mhf_resource::` 和 `mhfz2mhgu::effects` 等共用模块引用改为 `mhfz_resource::` 下的对应模块。`effects::mesh_assets` 和 `mesh_bank_assets` 的掩码参数改用 `Option<MeshMask>`，普通网格传 `None`，有掩码时按原资源填写 `Some(MeshMask { ... })`。核对[边境打包脚本](../../tools/frontier_package.py)或[探险打包脚本](../../plugins/accel-axe/package.py)后，对改动的 Cargo 包运行 `cargo check --manifest-path <路径>/Cargo.toml` 并检查对应的锁文件。

## 2. 改写怪物 port.toml

主实体在文件顶层，附属实体在 `[entities.<角色名>]`。每个实体都要填写字符串 `source` 和 GU 数字 `target`，可选 `target_variant` 默认为 0。保留已发布的目标编号。源游戏变种写入该系列的 `source`，不要照搬到 GU 变种号。删除已迁移的旧字段，混写也会报错。

### 边境

[极吼雷狼龙](../../plugins/em057_11-howling-zinogre/port.toml)的旧清单指定了源路径、动作和断尾网格。

```toml
pac = "emmodel/em146_b.pac"
target = 57
target_variant = 11
root_motion = true
empty_area_tables = true

[tail]
object = 1

[quest]
rank = 7
base_hp = 7200
```

当前只保留源文件名主体、目标身份和需要导出的战斗参数。

```toml
source = "em146_b"
target = 57
target_variant = 11

[combat]
rank = 7
base_hp = 7200
```

- `pac` 去掉目录和扩展名，保留 `_b` 等源变种后缀。若原先拆写了 `source_variant`，按实际 PAC 文件名合并。
- `[quest]` 中选择 EMD 的 `rank` 和基础体力移到 `[combat]`。已有 `quest.json` 的 `combat.body` 或 `combat.<角色名>` 也按实体迁入 `port.toml`，删除旧 `combat` 节点。任务倍率留在任务配置。边境导出战斗数据需提供 `--vita` 和 0–11 的 `rank`，省略 `base_hp` 时读取 EMD。
- `[combat]` 同时启用根位移提取和空区域表。仅做模型、动作预览时可以省略该节。删除 `motion_groups`，[动作转换器](../../tools/mhfz-monster-port/docs/model.md#动作通道与空槽)自动按通道配对并合并动作。原先只导出指定组时，重新核对插件使用的动作槽和音轨。
- 删除 `[tail].object`。保留 `gathering.json` 的 `tail` 掉落，转换器按骨架和权重查找独立网格。找不到唯一对象时检查源模型和掉落归属。

### MH4U

[蛇王龙](../../plugins/em090-dalamadur/port.toml)的旧清单使用数字来源、显式 ARC 路径和固定角色名。以下摘录只显示实体身份。

```toml
source = 24
target = 90
arc = "data/em024.arc"

[companion]
source = 83
target = 91
arc = "data/em083.arc"
```

按源 ARC 文件名改为字符串。蛇王龙的目标基础号已从 90、91 移至 96、97。原后半身使用角色名 `tail`，其他组合按用途命名。

```toml
source = "em024"
target = 96

[entities.tail]
source = "em083"
target = 97
```

- 删除 `arc`、手工资源清单和 `[bgm]`。[4U 转换器](../../tools/mh4u-monster-port/README.md)按源 ARC 的内容和命名规则查找关联资源与音乐。
- 对照[蛇王龙构建入口](../../plugins/em090-dalamadur/assets/src/main.rs)，通过 `run_entities` 按角色提供图标格、相对根节点、剥取几何、断尾条件和特效路由。迁移 `icon_tile`、`relative_root`、`[effect_routes]` 等参数时先核对源数据，再移除旧字段。
- 4U 默认读取 ETD。只有要覆盖基础体力时才填 `[combat]` 下的 `base_hp`。附属实体单独使用 `[entities.tail.combat]`，不会继承主实体参数。4U 不填 `rank`。构建代码从 `Extensions` 移除 `look_joints`、`material_animations` 字段，追踪骨和材质动画随源文件自动转换。无需在 `port.toml` 增加对应配置。

## 3. 核对多实体任务和掉落

- `required_species` 使用 GU 编号 `(target_variant << 8) | target`。单实体填数字，多实体默认按主实体在前、其余角色名字典序排列。一个插件包含多组怪物时，用 [`parties`](../../plugins/em090-dalamadur/package.py) 指定每项任务的实体组合和顺序。蛇王龙为 `[96, 97]`，蛇帝龙为 `[352, 353]`。同步核对任务槽位、部位报酬和每个角色的资源绑定。
- `gathering.json` 只保留主实体掉落。附属实体使用 `gathering.<角色名>.json`。蛇王龙把原 `rear` 移成 [gathering.tail.json](../../plugins/em090-dalamadur/gathering.tail.json) 的 `body`，把断尾掉落移成该文件的 `tail`。`joint`、`radius` 和 `object` 不属于掉落表。

## 4. 检查和验证

以下命令定位旧入口和常见旧字段。排除文档示例与拒绝旧配置的测试后，逐个检查实际调用点。

```sh
rg -n 'mhfz2mhgu|mhxr2mhgu|mhf_resource::|crates/mhf-resource' tools plugins -g 'Cargo.toml' -g '*.rs' -g '*.py' -g '*.sh'
rg -n '^[[:space:]]*(source[ ]*=[ ]*[0-9]|(pac|source_variant|arc|root_motion|empty_area_tables|motion_groups|icon_tile)[ ]*=|\[(companion|tail|quest|effect_routes|bgm)\])' -g port.toml
rg -n '"combat"[[:space:]]*:' -g quest.json
```

```sh
for tool in monster-port mhfz-monster-port mh4u-monster-port; do
  cargo test --release --manifest-path "tools/$tool/Cargo.toml" || exit 1
done
python3 -m unittest tools/tests/test_mh4u_monster.py tools/tests/test_monster_rewards.py tools/tests/test_package_release.py
```

用相同的源数据和插件构建入口输出到临时目录，核对 ARC 成员、绑定、动作槽、剥取点和战斗参数。仅迁移写法时可逐文件比对。涉及通道选择或多实体行为变化时，按[怪物移植验收](monsters.md)复核任务加载、联动与剥取。
