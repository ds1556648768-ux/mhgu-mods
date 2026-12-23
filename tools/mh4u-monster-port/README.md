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

- [源资源](src/source.rs)按类型分别寻找自身或唯一共享文件。模型与 MRL 配对，指令表和主音库优先匹配本物种。逐个扫描 LMT 数字后缀，例如 `em002` 的库 0–3 来自 `em001`，库 4 属于自己。无骨架的静态对象不生成虚构动作。`Extensions.joint_pose` 仅在指定片段间复制指定骨的常量旋转，供原作由独立回调补姿势的关节使用。动画轨、根运动与事件保持原样。
- `Extensions.icon_tile` 使用原图集从零开始的列、行。每页横向 256 像素，7 格各占 36 像素，余下 4 像素留空。纵向按行连续排列。
- [外观](src/appearance.rs)保留皮肤权重、切线方向、逻辑骨、绘制组和阴影通道。实体材质绑定 `_NM_MIRROR` 时，从右半幅提取法线，用其 Alpha 生成独立高光遮罩。毛发按材质决定透明测试和双面绘制。自动发现同名 `_tail` 的模型与材质，断尾可以单独引用法线图。普通皮肤和法线材质模板取自 GU `em030_00`、`em023_00`。无光照的加色发光纹和半透明自发光层按需读取 GU `stage/m02d/a00.arc` 的 `MaterialConstant`，保留贴图与顶点透明度、原色、深度偏移和双面状态。均不复制模板动画。`Extensions.additive_glow` 按贴图名指定使用 GU 加色混合的发光层，同时将顶点亮度随透明度衰减。
- [材质动画](src/appearance/animation.rs)按 MOD 引用的材质自动转换，保留组号、曲线、自动播放、具名片段和动态贴图。两套 UV 的网格使用 GU `em003_00` 的双贴图材质。单套 UV 的球面贴图可以从空绑定开始，随关键帧切换。状态切换时由插件按组和名称调用 `Character::select_material_animation`。
- [战斗表](../mh4u-resource/src/etd.rs)优先读取自己的 ETD、EMD。两者都缺失时按共享指令表的归属寻找，例如 `em066` 使用 `em065`。保留所有地面碰撞集合的原始索引，包括空集合和不同姿态。EMD `+0x8C` 中类型 1 的骨骼和限值自动写入 DTP。没有追踪记录时保持空表，零权重行保留。追踪目标和启用时机由插件决定。
- [脚本](../mh4u-resource/src/emc.rs)按 4U 物种折叠 `0x46`。GU 没有的第 21、22 表中有内容的脚本追加到宏表，绑定 `EMC_EVENT_表号_槽号`。触发时机需要插件接入。`em026` 的攻击 56–68 引用原表缺失的碰撞组 25–30，转换器报告并保留空组，未还原这些行的碰撞。
- [音效](src/sound.rs)转换主音库的 ADPCM、SBKR、SRQR 和可用的 MSS。动作音效请求偏移 4096。默认从场地库查找主实体的 `bgm_emNNN.mca` 和连续的 `_2` 等曲目。主实体设置 `Extensions.battle_track` 后，改从 `sound/bgm/battle/bgm_bat.stq` 解析指定曲目的波形。两条路径都生成独立 STQR 和 Opus。
- [特效](src/effects.rs)扫描 MEF、LMT 事件和 EFL 依赖，转换可匹配的生成器、贴图和模型。按原绘制组和材质名查找 4U MRL，从 `CBMaterialStd` 取得漫反射、底色、自发光和 Alpha 开关，连同贴图、采样与剔除状态[直接生成 GU 粒子材质](../../crates/mhgu-resource/src/mrl/particle.rs)。保留源顶点 RGB。禁用顶点或贴图 Alpha 时只将对应通道设为不透明，共用图集按 Alpha 开关分开生成。光照、混合和深度沿用 GU 模型粒子的绘制流程。GU `w00.arc` 提供 PEL 记录。
- [绑定](src/bindings.rs)逐实体输出 `SPECIES_*`、`RESOURCES_*`、声音路径和 `SURFACE_SETS_*`。内容插件可用 `MEF_FLAGS[span.route as usize]` 查询原始挂点标志。主实体的骨架、特效和脚本常量在顶层，附属实体在 `entity_<角色名>` 模块。包内命令与 `enemy/<目标名>/main.emc` 一致。

## 选招与动作派生

[转换器](src/commands.rs)先折叠源物种条件并执行 `Extensions.edit_commands`，再提取并展开原生 21 表里的派生，最后迁入 4U 额外事件。默认保留原场地和选招分支。

在仓库根目录可单独扫描 4U 物种号。只读取源 ARC 的 EMC、LMT 和本地 ARM32 ELF，无需 GU 资源、插件或反编译导出。ELF 路径依次取 `--elf`、环境变量 `MH4U_ELF`、`research/mh4u/main.elf`。

```sh
cargo run --release --manifest-path tools/mh4u-monster-port/Cargo.toml \
  --bin extract-actions -- --dat "$MH4U_DAT" --species 49
```

[提取器](src/native.rs)从 4U `690228` 工厂按源物种号查构造函数，读取虚表 `+B0` 动作分派和 `+B8` 请求改写。亚种可以与原种共用动作类。它从折叠后脚本的 `00 group slot` 递归跟踪后续动作，沿 `94E350` 的片段、帧条件、落地、`B0709C` 场景计时和 `94EF9C` 请求恢复派生。方向由 `91E130` 的目标槽 0 判断。当前地址和字段布局对应仓库研究的 4U ARM32 版本。

TSV 的 `arguments` 依次为 R1、R2、R3 和首个栈参数。`candidate` 表示候选派生，`521@70` 表示片段 521 的第 70 帧。`resume` 表示返回脚本，`unknown` 和 `unresolved` 分别表示分派入口或退出条件尚未解析。`roll>=51` 表示动作随机值除以 100 的余数至少为 51，`guest=570->574` 表示客机在片段 570 结束后循环 574。未识别的指令和无法合并的分支保留诊断。

[狱狼龙示例](../../plugins/em057_01-stygian-zinogre/assets/src/commands.rs)用 `Extensions.native_handlers` 登记本地播放器已支持的处理函数地址。默认空列表不读取 ELF。构建时沿显式规则继续追踪，生成绑定旁的 `<目标名>.actions.tsv`。`compiled` 表示自动派生，`explicit` 沿用插件规则，`unselected` 表示未启用该函数。显式规则优先。已启用的处理函数遇到未决出口或没有可达派生时，构建报错。报告与 ELF 都留在构建端。

[条件提取](src/native/predicates.rs)沿不同输入分别追踪同一处理函数。独立扫描按条件名报告结果。插件用 `Extensions.native_queries` 将识别出的条件绑定到现有 GU 查询号。启用的处理函数缺少对应绑定时构建失败。狱狼龙的 77 个已接入动作均通过提取生成。

| 源条件 | 转换与播放 |
| --- | --- |
| `WorkAtLeast` | 从物种工作区的半字读取和立即数比较恢复阈值，生成条件帧与未满足时的下一出口 |
| `RankRoll` | 从 4U 等级判断、动作随机值对 100 取余和比较指令恢复分支，生成 `emc_rank_roll`。动画和查询使用同一动作随机值，`emc_at_entry` 处理入场立即派生 |
| `Target` | 识别 `918F70` 的搜索种类和 `FF` 结果。生成 `emc_target_kind`，插件在区主端选定目标并保留结果供脚本和接管路径使用 |

`emc_timer` 的 `FromStart` 从片段开始计时，`AfterEnd` 从结束后的下一次更新开始扣时，`Past` 要求已过场景帧数严格大于阈值。动作中断时清空计时。遇到 4U `status + 473` 控制的等待，提取器分别检查区主和客机路径，确认循环后接管的派生一致，再生成 `emc_guest_wait`。新动作到达即结束等待。

未启用原生提取或需要覆盖特例的插件仍可显式声明派生。

```rust
use mh4u_monster_port::{ActionLink, ActionMarker, Destination, Extensions, single_area};

const LINKS: &[ActionLink] = &[ActionLink {
    from: (7, 16),
    markers: &[ActionMarker { clip: 514, frame: 102, when: None }],
    next: Destination::Query {
        selector: 12,
        cases: &[(0, (7, 186))],
        otherwise: Some((7, 215)),
    },
}];

let extensions = Extensions {
    edit_commands: Some(single_area),
    action_chains: &[&[(7, 14), (7, 15), (7, 16)]],
    action_links: LINKS,
    ..Default::default()
};
```

- `single_area` 适用于所有任务都在单区作战的实体。它沿状态 0 的 `61`、`3F`、`54` 分支识别初始化状态、更新状态与共用路线宏，核对表 20 的复位脚本和全部调用处，再换成 GU 单区指令。入口不匹配、候选不唯一或战斗脚本也调用该路线宏时，构建会报错。
- `action_chains` 声明收招时无条件发生的序列，首项必须在脚本中直接出现。`action_links` 可以从脚本动作或其他派生步骤接出。`Action` 写入 `00 group slot`，`TargetSide` 用 `2E` 按目标槽 0 选方向，`Query` 用 `6F` 匹配物种查询的返回值。`otherwise: None` 让未命中的路径继续原脚本。示例中的查询 12 由狱狼龙提供。
- 每个源动作只有一条规则。转换器在所有匹配的 `00` 后原地展开，允许多个入口共用后续动作。保留外层条件、宏返回栈和 `6E` 读取的前一宏号。遇到环、不可达规则、重复展开、重复查询值或展开后的槽超过有符号 16 位跳过长度时，整次展开失败。GU `82538` 在组 13 执行时禁止续行，因此该组不能作为派生起点。
- `markers` 指定提前交还控制的 LMT 样本，片段号为 `库号 × 256 + 槽号`。空列表沿用动作自身的完成信号。相同片段按帧号递增排列，`when: Some((查询号, 值))` 仅在跨过该帧时检查，最后可以有一个无条件标记。转换器核对动作库、片段和末帧。落地、场景计时和片段内的运动仍由动作回调处理。

[生成的绑定](src/bindings.rs)与成品 EMC 使用同一份声明。先处理本帧位移、命中和特效，片段未更换时由 `emc_crossed` 检查提前出口。收招后由主控调用 `emc_step(id, ctx.emc_position())`，用当前动作及[脚本位置](../../crates/mhgu-sdk/docs/monsters.md#播放片段与开关攻击)的表、槽和字节偏移区分三种情况。

- `Continue` 表示脚本正停在该动作的派生入口。只调用 `schedule_emc()`，让 GU 在下次更新执行脚本。
- `Native` 表示正常末招或未声明派生的动作。用 `resume_into_next_action` 走原有完成流程。末招原本就有的独立调用点也会保留。
- `Detached` 表示连段内动作找不到匹配的调用位置。GU 动作包不携带宏返回栈，直接进入或接管时可能出现这种情况。用 `emc_follow_up` 恢复单步派生。无后续动作时由插件选择恢复入口，例如狱狼龙调用 `resume_emc_at_state(0)`，避免把旧分支接到已结束的连段后面。

自定义硬直入场调用 `interrupt_emc_for_reaction()`，由 GU 决定是否丢弃未完成的连段。

## 内容扩展与验收

[世界攻击](src/attacks.rs)通过 `Extensions.world_attacks` 追加球，通过 `world_capsules` 追加胶囊。胶囊第二个球心相对起点使用非零有限偏移。名称在同一实体内唯一，形状按半径和偏移共用。各实体的 `entity_<角色>` 绑定使用独立攻击行、特效和动作区间，主实体直接在根模块取用。

`Extensions.scene` 的构建函数接收 `SceneBuilder` 和绑定输出，复用模型、粒子及声库转换。`sound_bank` 保留直接引用的请求号。预览演员按声库路径选择的替换行写入插件自己的绑定。动态承载绑定同时提供按骨拆分的 SBC 和原始三角带顶点。

`Extensions.break_rewards` 将 EMD `+0x80` 中的条件编号映射到 [GU 部位破坏槽](../monster-port/README.md#部位破坏)。每个实体分别提供映射，阈值直接取 EMD。空映射不生成破坏行。启用后必须覆盖源表中出现的条件，重复或无对应源行的配置会在构建时报告。[狱狼龙](../../plugins/em057_01-stygian-zinogre/assets/src/main.rs)让两只前爪共用 `All(2)`，[蛇王龙](../../plugins/em090-dalamadur/assets/src/main.rs)为本体和后半身分别登记。

场地只有一种地表时，`Extensions.effect_surface` 可指定 4U `C09908` 的地表编号 0–5，供普通、MEF 与自定义特效使用。MEF 显式覆盖优先。未设置时沿用 GU PEL 模板的地表遮罩。按 `EF895C` 解析发射体的库号、槽号与实际 EFL 文件，再按需用 `EffectRoute` 单独选择层。验收时分别检查地表遮罩、层遮罩和挂点高度。

固定地表的实体可开启 `Extensions.stage_dust_color`。GU 从当前地图的 PEC 槽 7 取地面色。干地扬尘与其他粒子共用 EFL 时，转换器用 4U 地表位之外的 `0x80` 单独标记扬尘，按动作掩码生成一条或两条相邻的 PEL 记录，保持逻辑路由号不变。`_NOMIP` 粒子图集保留单层贴图。无光照皮肤材质沿用源 UV 滚动周期，翻转 V 轴时同步反转纵向滚动。

[任务打包](../mh4u_monster.py)支持 GU 原生场地和 MH4U 扩展场地。只给扩展场地声明 `required_map`。`quest.json` 的 `objective` 可取 `hunt`、`capture`、`slay`，省略时为讨伐。捕获任务使用 GU `10706` 的捕获用品和七语言失败条件。可用 `hp_rank` 和 `stat_ranks: [攻击档, 防御档]` 指定三项原始档值，后者与模板增量 `stat_increase` 互斥。这些构建字段不写入运行时任务清单。

[同一插件打包多组实体](../../plugins/em090-dalamadur/package.py)时，`parties` 按出场顺序分组，每个角色必须恰好出现一次。每组首个角色提供任务目标和图标，`required_species` 的顺序必须与分组一致。省略 `parties` 时保留全体一起出场的行为。

[双蛇任务](../../plugins/em090-dalamadur/quest.json)用 `prepare_quests` 在字段校验前[读入原版任务](../../plugins/em090-dalamadur/quests.py)，可设置 `main_rewards`、`second_rewards`、`payout` 和 `supplies`。`second_condition` 取 1 时固定首项，默认 2 按权重抽取。`break_slot` 取本体部位槽 1–5，需同时提供本地化副目标。副目标复用第一组主报酬，从首格起按权重抽取。字段验证后生成 EXT、QDL、REM、SUPP 和 GMD。

独立 CLI 不推测图标格、共享骨架的接缝、剥取位置或原版代码触发的攻击。需要这些内容时，由插件的 `assets/Cargo.toml` 调用 `run_entities`。已有实例见[蛇王龙与蛇帝龙构建代码](../../plugins/em090-dalamadur/assets/src/main.rs)。正式任务打包还要求主实体图标。使用插件打包命令可同时生成扩展和 NRO。

```sh
cargo test --release --manifest-path tools/mh4u-resource/Cargo.toml
cargo test --release --manifest-path tools/mh4u-monster-port/Cargo.toml
python3 plugins/em057_01-stygian-zinogre/package.py "$MHGU_ROMFS" --dat "$MH4U_DAT"
python3 plugins/em090-dalamadur/package.py "$MHGU_ROMFS" --dat "$MH4U_DAT"
python3 tools/tests/verify_mh4u_ports.py --all
python3 plugins/em057_01-stygian-zinogre/tests/verify_stygian.py "$MHGU_ROMFS" --dat "$MH4U_DAT"
python3 plugins/em090-dalamadur/tests/verify_dalamadur.py
python3 plugins/em090-dalamadur/tests/verify_dalamadur.py --shah
```

通用回放需要本地两版 `main.elf` 和 Unicorn 环境。另用临时双实体配置检查独立的体力覆盖。默认抽查十档（含 `em049 → em057_01`），另检查原种和已占用变种的拒绝路径，`--all` 逐档转换，独立按 4U `0xEFC268` 校验参数归属，用 GU `50C64` 独立检查每条指令的长度和引用，再执行 `538BC`、`57740`、`5575C` 和 `BADAC`。逐项比对追踪槽、权重和模式 3 覆盖。[材质回放](../tests/mh4u_materials.py)核对模型使用的每组材质、动画名称、时长、插值、关键帧及贴图，逐顶点比较第二套 UV，并用 GU `B458EC → B0CAC8` 验证加载和自动播放。蛇王龙另验挂接、推挤、掉落和专用招式。资源回读与初始索敌通过后，仍需逐物种验收实际战斗和渲染。
