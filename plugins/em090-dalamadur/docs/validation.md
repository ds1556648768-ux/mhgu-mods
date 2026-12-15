# 蛇王龙验收记录

[通用资源回放](../../../tools/tests/verify_mh4u_ports.py)使用不含插件扩展的配置，按 4U 原生目录核对参数归属，再执行 GU 的 DTB、DTT 加载和初始索敌。蛇王龙成品回放另验本体两套非空攀爬面（5、4 个骨）、后半身一套（3 个骨）、剥取逻辑骨和追加的四条世界攻击。普通怪物不附带这些攻击。

[同区互推回放](../tests/verify_dalamadur.py)启用低地址读写检查，用 GU `0x538BC` 解析两份成品 DTB。旧资源在同区双实体检查 `0x17CBF0 → 0x17E26C` 中因 `0x712E8` 返回空指针而在 `0x17E35C` 读零地址。回放交换本体和尾部的槽位，分别验证优先级和逐帧标志可以跳过互推，再临时取消两项限制，确认原生路径能读取双方的推挤球。创建和更新回调由测试驱动，未覆盖完整的实机任务加载流程。

[成品回放](../tests/verify_dalamadur.py)遍历 32 份 EFL 的模型、材质、纹理和动画引用，并通过 GU `0x31CC6C` 合并 105 条 PEL 记录，核对实际遮罩和三轴缩放。回放检查两段蓄力、极光第 248 帧发射、头部转向 90° 和上抬 30°、中断与退场。另覆盖陨石从空中落地后切换撞击特效、热焰保持、跨帧单次事件和首次场地破坏后的特效筛选。

跨区回放在 `sScene` 模式 0、5、6、8 下切换营地和 1 区，核对本体及后半身特效、热焰的停止与恢复。另检查极光跨区回收、营地不出现落石和撞击、1 区判定继续落地，返回后不补播。

客机回放经 R1 编解码接收 `7:79` 和 `7:20`。本机在营地时极光正常进入发射阶段，回到 1 区显示当前光束。陨石下落时往返营地，重新显示时高度已经降低，触地后切换撞击特效。回放使用单个虚拟机，未比较双机的实际落点与命中时刻。

粒子的发射、平移、旋转和停止使用记录桩。实机需观察极光的连续性与亮度、陨石落地前后的画面和连续攻击后是否残留。

```text
对象与版本    em090-dalamadur (em090_00 + em091_00) + mh4u-maps (m60), MH4U 3DS -> MHGU 1.4
原版依据      MH4U main.elf (uEm024 0xE66C20 / uEm083 0xE69FAC / 0x76D5A0..0x8A3140 / 0x30E16C / 0xD25968)
              & game_resources/mh4u/{data/em024.arc, data/em083.arc, data/em_data.arc, loc/data/m08.arc, sound/bgm/stage/wav/bgm_em024*.mca}
构建          python3 plugins/mhgu-sdk-runtime/package.py
              python3 plugins/mh4u-maps/package.py game_resources/mhgu --dat game_resources/mh4u
              python3 plugins/em090-dalamadur/package.py game_resources/mhgu --dat game_resources/mh4u
离线          cargo test --release --manifest-path tools/mh4u-resource/Cargo.toml
              cargo test --release --manifest-path tools/mh4u-stage-port/Cargo.toml
              python3 -m unittest tools/tests/test_mh4u_monster.py tools/tests/test_package_release.py
              .venv/bin/python3 plugins/mhgu-sdk-runtime/tests/verify_stage.py
              .venv/bin/python3 plugins/mhgu-sdk-runtime/tests/verify_bgm_and_query.py
              .venv/bin/python3 plugins/mhgu-sdk-runtime/tests/verify_species_variants.py
              .venv/bin/python3 plugins/mhgu-sdk-runtime/tests/verify_monster_rewards.py
              .venv/bin/python3 plugins/mhgu-sdk-runtime/tests/verify_quest_registry.py
              .venv/bin/python3 plugins/mhgu-sdk-runtime/tests/verify_monster_emc.py
              .venv/bin/python3 plugins/mhgu-sdk-runtime/tests/verify_world_sweep.py
              .venv/bin/python3 plugins/mh4u-maps/tests/verify_m60.py
              .venv/bin/python3 plugins/em090-dalamadur/tests/verify_dalamadur.py
安装          更新后核对本地 MHGURecomp 的 0、6、7 三个模组目录与构建成品是否一致。
实机          未执行（仅完成离线构建、资源核查与 ARM32 Unicorn 回放）
双机          未执行（联机状态下双实体同步、动态 SBC 攀爬承载、过热材质视觉与陨石采矿需实机复核）
差异与遗留    1. MH4U 陨石普通矿石（Yoldspar/Gossamite/Cosmicite Ore）在 GU 中映射为等价原生矿石（Carbalite/Fucium/Eltalite），凶星的碎片与 Novacrystal/Purecrystal 保持原样。
              2. 未移植登场过场动画 d0801.arc，任务直接以姿态 0 盘柱待机入场。
              3. 动态 SBC 攀爬承载手感、过热发光层 XfB__m00_ang 的 Switch 着色器亮度及双实体联机同步需实机验收。
```

[成品回放](../tests/verify_dalamadur.py)覆盖原生采集点完整复用、拒绝初始 `1:61` 后尾部保持等待且 `k02` 完好、俯冲中拒绝或接受硬直、双端连续 `7:79`、重复动作包和 `1 → 2 → 1` 交接。三次伤害为 1000、200、100，重放首轮包和末轮包后共享 HP 保持 13700。

极光逐帧核对本体两方向共六个动作和连招 `7:80` 的姿势 3、4。第二方向第 380 帧朝向为 29258，第 448 帧开始抬升，第 506 帧 Y 为 -16969。回放同时检查正常收招和中断后的根坐标与朝向。

[蛇背检查](../tests/verify_surfaces.py)随成品回放运行。读取两份敌人 ARC 内的 MOD、LMT 和 SBC，核对两份动作库相同、42 段后半身动作保留骨 200 且没有重复的骨 0 轨道。将本体骨 0 的世界矩阵应用于相对姿势后，接缝 14 个共用顶点全部重合。取盘柱动作 `1 / 101` 的参考姿势，在 `X = -2200`、`Z = 200..-1200` 每隔 10 单位向下取样，共 141 点。141 点全部命中，六处高度与原版 EMD 三角带相差小于 1 单位。另对成品绘制组 0 和 1 的顶点按权重蒙皮，核对同六点的主躯干与承载面间距均小于 60 单位。该检查排除背刺与破坏覆盖层。

ARM32 回放覆盖两种生成顺序、用 GU 原生挂接、局部矩阵构建和父子矩阵合成检查动作 1、21、41 的参考姿势，要求后半身世界矩阵与父骨逐项误差小于 0.01。本体先销毁时同时检查模型和状态记录解绑。读取成品 BDD，按参考姿势展开接缝两侧四段胶囊，用 GU `0x1680D8` 检查两侧边界内外各 10 单位的接触与分离。该检查没有模拟完整的猎人移动和推回。

ARM32 回放保留 GU 的 `0xC47DEC`、`0xC473C0` 和 `0xC18038`，核对破头、无效骨骼恢复及俯冲回到盘柱后首帧的矩阵队列。实机需另外验证沿后半身走到前半身、破头后登头、俯冲后重新上背和侧面接触，观察是否穿模或跌落。
