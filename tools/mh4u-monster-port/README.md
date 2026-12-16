# MH4U 怪物转换器

从 MH4U 3DS 资源生成 GU 1.4 的敌人 ARC、独立指令表和 Rust 绑定。配置遵循[怪物移植公共格式](../monster-port/README.md)。普通资源转换只需原始 ARC 的文件名主体和 GU 目标号。旧清单请先按[资源转换器迁移指南](../../docs/porting/resource-migration.md)更新。

以下配置可在临时目录检查共享动作的亚种。

```sh
out=$(mktemp -d)
printf '%s\n' 'source = "em002"' 'target = 92' > "$out/port.toml"
cargo run --release --manifest-path tools/mh4u-monster-port/Cargo.toml -- \
  --profile "$out/port.toml" --dat "$MH4U_DAT" --romfs "$MHGU_ROMFS" \
  --output-native "$out/nativeNX" --bindings "$out/bindings.rs"
```

4U 以 `emNNN` 区分原种和亚种。独立物种使用 `90..=99`。已有 GU 基础种的亚种可指定 `target` 和非零 `target_variant`，转换器检查 GU 基础种 ARC 并拒绝覆盖原有资源。参见[狱狼龙](../../plugins/em057_01-stygian-zinogre/port.toml)。试验目录不分配发布编号。

## 基础体力

默认按原始 ETD `+0x10` 写入 DTT。需要调整时在 `port.toml` 的 `[combat]` 中写 `base_hp`，附属实体可在 `[entities.<角色名>.combat]` 独立覆盖。原始表没有边境的 `rank` 选择器。`hp_rank` 和 `stat_increase` 按任务留在 `quest.json`。参见[战斗参数](../monster-port/README.md#战斗参数)。

## 资源发现

- [源资源](src/source.rs)按类型分别寻找自身或唯一共享文件。模型与 MRL 配对，指令表和主音库优先匹配本物种。逐个扫描 LMT 数字后缀，例如 `em002` 的库 0–3 来自 `em001`，库 4 属于自己。无骨架的静态对象不生成虚构动作。
- [外观](src/appearance.rs)保留皮肤权重、切线方向、逻辑骨、绘制组和阴影通道。实体材质绑定 `_NM_MIRROR` 时，从右半幅提取法线，用其 Alpha 生成独立高光遮罩。毛发按材质决定透明测试和双面绘制。自动发现同名 `_tail` 的模型与材质，断尾可以单独引用法线图。普通皮肤和法线材质模板取自 GU `em030_00`、`em023_00`。无光照的加色发光纹和半透明自发光层按需读取 GU `stage/m02d/a00.arc` 的 `MaterialConstant`，保留贴图与顶点透明度、原色、深度偏移和双面状态。均不复制模板动画。
- [战斗表](../mh4u-resource/src/etd.rs)优先读取自己的 ETD、EMD。两者都缺失时按共享指令表的归属寻找，例如 `em066` 使用 `em065`。保留所有地面碰撞集合的原始索引，包括空集合和不同姿态。
- [脚本](../mh4u-resource/src/emc.rs)按 4U 物种折叠 `0x46`。GU 没有的第 21、22 表中有内容的脚本追加到宏表，绑定 `EMC_EVENT_表号_槽号`。触发时机需要插件接入。`em026` 的攻击 56–68 引用原表缺失的碰撞组 25–30，转换器报告并保留空组，未还原这些行的碰撞。
- [音效](src/sound.rs)转换主音库的 ADPCM、SBKR、SRQR 和可用的 MSS。动作音效请求偏移 4096。默认从场地库查找主实体的 `bgm_emNNN.mca` 和连续的 `_2` 等曲目。主实体设置 `Extensions.battle_track` 后，改从 `sound/bgm/battle/bgm_bat.stq` 解析指定曲目的波形。两条路径都生成独立 STQR 和 Opus。
- [特效](src/effects.rs)扫描 MEF、LMT 事件和 EFL 依赖，转换可匹配的生成器、贴图和模型。按原绘制组和材质名查找 4U MRL，从 `CBMaterialStd` 取得漫反射、底色、自发光和 Alpha 开关，连同贴图、采样与剔除状态[直接生成 GU 粒子材质](../../crates/mhgu-resource/src/mrl/particle.rs)。保留源顶点 RGB。禁用顶点或贴图 Alpha 时只将对应通道设为不透明，共用图集按 Alpha 开关分开生成。光照、混合和深度沿用 GU 模型粒子的绘制流程。GU `w00.arc` 提供 PEL 记录。
- [绑定](src/bindings.rs)逐实体输出 `SPECIES_*`、`RESOURCES_*`、声音路径和 `SURFACE_SETS_*`。内容插件可用 `MEF_FLAGS[span.route as usize]` 查询原始挂点标志。主实体的骨架、特效和脚本常量在顶层，附属实体在 `entity_<角色名>` 模块。包内命令与 `enemy/<目标名>/main.emc` 一致。

## 内容扩展与验收

场地只有一种地表时，`Extensions.effect_surface` 可指定 4U `C09908` 的地表编号 0–5，供普通、MEF 与自定义特效使用。MEF 显式覆盖优先。未设置时沿用 GU PEL 模板的地表遮罩。按 `EF895C` 解析发射体的库号、槽号与实际 EFL 文件，再按需用 `EffectRoute` 单独选择层。验收时分别检查地表遮罩、层遮罩和挂点高度。

`Extensions.edit_commands` 接收已经按源物种折叠的 EMC，在事件表迁入宏表前执行。[狱狼龙](../../plugins/em057_01-stygian-zinogre/assets/src/main.rs)只替换禁足地不适用的跨区入口。未设置回调时直接保留折叠结果。

[任务打包](../mh4u_monster.py)支持 GU 原生场地和 MH4U 扩展场地。只给扩展场地声明 `required_map`。`quest.json` 的 `objective` 可取 `hunt`、`capture`、`slay`，省略时为讨伐。捕获任务使用 GU `10706` 的捕获用品和七语言失败条件。可用 `hp_rank` 和 `stat_ranks: [攻击档, 防御档]` 指定三项原始档值，后者与模板增量 `stat_increase` 互斥。这些构建字段不写入运行时任务清单。

独立 CLI 不推测图标格、共享骨架的接缝、剥取位置或原版代码触发的攻击。需要这些内容时，由插件的 `assets/Cargo.toml` 调用 `run_entities`。已有实例见[蛇王龙构建代码](../../plugins/em090-dalamadur/assets/src/main.rs)。正式任务打包还要求主实体图标。使用插件打包命令可同时生成扩展和 NRO。

```sh
python3 plugins/em057_01-stygian-zinogre/package.py "$MHGU_ROMFS" --dat "$MH4U_DAT"
python3 plugins/em090-dalamadur/package.py "$MHGU_ROMFS" --dat "$MH4U_DAT"
python3 tools/tests/verify_mh4u_ports.py --all
python3 plugins/em057_01-stygian-zinogre/tests/verify_stygian.py "$MHGU_ROMFS" --dat "$MH4U_DAT"
python3 plugins/em090-dalamadur/tests/verify_dalamadur.py
```

通用回放需要本地两版 `main.elf` 和 Unicorn 环境。另用临时双实体配置检查独立的体力覆盖。默认抽查十档（含 `em049 → em057_01`），另检查原种和已占用变种的拒绝路径，`--all` 逐档转换，独立按 4U `0xEFC268` 校验参数归属，实际执行 GU `538BC`、`57740` 和 `BADAC`。蛇王龙另验挂接、推挤、掉落和专用招式。资源回读与初始索敌通过后，仍需逐物种验收实际战斗和渲染。
