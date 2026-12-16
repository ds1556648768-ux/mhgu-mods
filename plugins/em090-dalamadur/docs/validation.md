# 蛇王龙与蛇帝龙验收记录

## 任务体型与动态接缝

- 旧包对照使用 GU `resident.arc` 的体型表 15、16。两表各有 38 种倍率，范围为 88% 至 125%。盘柱时给两段分别输入 0、99，按 GU 模式 4 合成矩阵后，14 个接缝顶点的最大偏差约为 335 个单位。本体为 110% 时，极光 576 第 81 帧的根骨比 100% 时高约 1764 个单位。实际截图中的随机数未知。
- [成品回放](../tests/verify_dalamadur.py)分别用默认参数与 `--shah` 逐项比对四份任务 ARC 内的 EXT 和独立 EXT，执行 GU `0x37539C → 0x3AA104` 及出生初始化至 `0x6FC98` 的倍率写入。前后身各遍历随机数余数 0 至 99，共 800 次，要求倍率始终为 1.0。另核对四份 DTB 的模型基础倍率。
- [骨骼采样](../tests/verify_surfaces.py)在盘柱待机错帧、两次姿态转场、俯冲、极光及回场各取一组前后身采样，按权重蒙皮后检查 14 个共用顶点。实机复测需重复接取上位与 G 级任务，在 1 区入口观察盘柱时两段身体之间是否露出背景，再观察俯冲和极光回场后蛇身与岩台的相对高度。

## 蛇帝龙专项回放

[成品回放](../tests/verify_dalamadur.py)加 `--shah` 运行全部流程。`--shah --mechanics` 在[专属机制](../tests/verify_shah.py)验证完毕后结束，不含后续的全部双实体动作、联机重发和死亡回收。

- 在同一台 GU 虚拟机登记四个物种，同时创建两对怪物。分别伤害本体和后半身，检查血量分档、父子链接及 16 个攀爬面。销毁其中一对后，另一对继续活动。
- 执行 GU 的 EMC 解释器，核对本体 58 个、后半身 16 个动作，检查确认、等待和三次坍塌。在最大体力 20,000 下验证 3,400 与 3,399 两种入招值、双实体受击、解除保血和第 6 档的选招。固定动作种子，让全部六条转场走完，逐项比对重选前后的赤热位和重复结束帧。检查主控发包、接收快照、肉质及破坏后绘制组。
- 在千剑山成品 `m60a01d-a-g00` 取区域 2、6、5 各一处三角形重心，向回放猎人提供该位置和碰撞区域。覆盖冷爪、赤热爪、`k02` 后的平台、腾空、次接触、防暑、替换及到期。检查冷、热 MEF 选择和三份地面 EFL。地形射线以受控命中值模拟。
- 回放两条攻击通道，核对保持与关闭帧、断尾硬直的主通道开关与中断、摆尾震地的竖直胶囊及镜头请求。测试 15 个吐息动作入口，覆盖直击、撞墙、落地和一处平台缺失的连爆。另在斜射后改变目标位置，核对四次爆炸的旋转偏移。[SDK 独立回放](../../mhgu-sdk-runtime/tests/verify_world_sweep.py)用 GU 原生扫描单测中间段命中、下一轮落空和撤销。陨石模式 4 等待 960 帧后从 Y=10000 开始，检查落地保留一轮判定及缺少地面时的回收。模式 3 对照第二颗的绝对坐标、G 级采矿表、1,800 帧节点回收以及 7,200 帧冷却前后的差异。
- 核对 `14000007` 的七种语言、费用、报酬金、HRP 和两组 REM。GU 原生解码后，对后半身或仅完成本体背部的第一阶段破坏均不完成副目标。背部完全破坏才结算。两段各自的 DTP 经 `0xCB22C` 处理，双爪合并后共有六组部位报酬。

实机仍需复核蛇帝龙体色、赤热发光与冷却、地面特效对位、强吐息在坡面和缺口的表现、震动与音量、采矿和副目标结算。双机需复测主控交接前后的部位、灼热剩余时间、落点和攀爬承载。

## 资源与战斗回放

千剑山的踩地特效使用通用层和干地层（PEL `+76 = 0x03`）。用 GU `0x31CC6C → 0x9BE8C4` 对照四份成品，蛇王龙本体 `e25` 与蛇帝龙本体 `e34` 均从发射器 0–8 收窄到 0–2，后半身 `e02` 同样处理。招式自身的生成器掩码 `+72` 保持原值。

[通用资源回放](../../../tools/tests/verify_mh4u_ports.py)使用不含插件扩展的配置，按 4U 原生目录核对参数归属，再执行 GU 的 DTB、DTT 加载和初始索敌。蛇王龙成品回放另验本体两套非空攀爬面（5、4 个骨）、后半身一套（3 个骨）、剥取逻辑骨和追加的四条世界攻击。普通怪物不附带这些攻击。

[同区互推回放](../tests/verify_dalamadur.py)启用低地址读写检查，用 GU `0x538BC` 解析两份成品 DTB。旧资源在同区双实体检查 `0x17CBF0 → 0x17E26C` 中因 `0x712E8` 返回空指针而在 `0x17E35C` 读零地址。回放交换本体和尾部的槽位，分别验证优先级和逐帧标志可以跳过互推，再临时取消两项限制，确认原生路径能读取双方的推挤球。创建和更新回调由测试驱动，未覆盖完整的实机任务加载流程。

[成品回放](../tests/verify_dalamadur.py)遍历蛇王龙本体 32 份、蛇帝龙本体 41 份 EFL 的模型、材质、纹理和动画引用，并通过 GU `0x31CC6C` 合并成品 PEL 记录，核对实际遮罩和三轴缩放。回放检查两段蓄力、极光第 248 帧发射、头部转向 90° 和上抬 30°、中断与退场。另覆盖陨石从空中落地后切换撞击特效、热焰保持、跨帧单次事件和首次场地破坏后的特效筛选。

跨区回放在 `sScene` 模式 0、5、6、8 下切换营地和 1 区，核对本体及后半身特效、热焰的停止与恢复。另检查极光跨区回收、营地不出现落石和撞击、1 区判定继续落地，返回后不补播。

客机回放经 R1 编解码接收 `7:65`、`7:79` 和 `7:20`，检查俯冲坐标、极光跨帧转向与抬升，以及中断时恢复原点。本机在营地时极光正常进入发射阶段，回到 1 区显示当前光束。客机在陨石下落时往返营地，返场时陨石高度已降低，触地后切换撞击特效。另测蛇王龙模式 4，在目标与地面 Y 均为 0 时，每次推进 4 帧。首颗从 9000 下落 100 帧触地，下一次更新撤销判定。第二颗在首颗落地前从 10000 开始下落，回营后继续推进至第 112 帧触地，返场不补播撞击。回放使用单个虚拟机，未比较双机的实际落点与命中时刻。

两种本体动作 21、41 覆盖八段接触以及循环回绕，3、769、770 核对主副通道。GU `0x19148 → 0x1CE9C` 接收转场与破岩震动，检查姿态转换不受距离衰减、营地过滤及两次破岩各三处尾骨坐标。相机类型和设备预设由测试提供。音效回放用成品 SRQR 经 `0xB68280` 查找声音，`0x4EEAA4` 写入原生队列。蛇帝龙的吐息、赤热预警、落石和矿点声音检查归属、混音组和位置。

粒子的发射、平移、旋转和停止使用记录桩。实机需观察极光的连续性与亮度、陨石落地前后的画面和连续攻击后是否残留。

```text
对象与版本    em090-dalamadur (em090/091_00, em090/091_01) + mh4u-maps (m60), MH4U 3DS -> MHGU 1.4
原版依据      MH4U main.elf (uEm024 0xE66C20 / uEm083 0xE69FAC / 0x76D5A0..0x8A3140 / 0x30E16C / 0xD25968)
              & game_resources/mh4u/{data/em024.arc, data/em083.arc, data/em110.arc, data/em111.arc, data/em_data.arc, loc/data/m08.arc, sound/bgm/stage/wav/bgm_em024*.mca}
构建          python3 plugins/mhgu-sdk-runtime/package.py
              python3 plugins/mh4u-maps/package.py game_resources/mhgu --dat game_resources/mh4u
              python3 plugins/em090-dalamadur/package.py game_resources/mhgu --dat game_resources/mh4u
离线          cargo test --release --manifest-path tools/mh4u-resource/Cargo.toml
              cargo test --release --manifest-path tools/mh4u-stage-port/Cargo.toml
              cargo test --release --manifest-path tools/mh4u-monster-port/Cargo.toml
              cargo test --release --manifest-path crates/mhgu-sdk/Cargo.toml
              python3 -m unittest tools/tests/test_mh4u_monster.py tools/tests/test_monster_rewards.py tools/tests/test_package_release.py
              .venv/bin/python3 tools/tests/verify_mh4u_ports.py --all
              .venv/bin/python3 plugins/mhgu-sdk-runtime/tests/verify_monster_services.py
              .venv/bin/python3 plugins/mhgu-sdk-runtime/tests/verify_stage.py
              .venv/bin/python3 plugins/mhgu-sdk-runtime/tests/verify_bgm_and_query.py
              .venv/bin/python3 plugins/mhgu-sdk-runtime/tests/verify_species_variants.py
              .venv/bin/python3 plugins/mhgu-sdk-runtime/tests/verify_monster_rewards.py
              .venv/bin/python3 plugins/mhgu-sdk-runtime/tests/verify_quest_registry.py
              .venv/bin/python3 plugins/mhgu-sdk-runtime/tests/verify_monster_emc.py
              .venv/bin/python3 plugins/mhgu-sdk-runtime/tests/verify_world_sweep.py
              .venv/bin/python3 plugins/mh4u-maps/tests/verify_m60.py
              .venv/bin/python3 plugins/em090-dalamadur/tests/verify_dalamadur.py
              .venv/bin/python3 plugins/em090-dalamadur/tests/verify_dalamadur.py --shah
              .venv/bin/python3 plugins/em090-dalamadur/tests/verify_surfaces.py
安装          此次蛇帝龙移植未更新本地游戏目录。
实机          未执行（仅完成离线构建、资源核查与 ARM32 Unicorn 回放）
双机          未执行（联机状态下双实体同步、动态 SBC 攀爬承载、过热材质视觉与陨石采矿需实机复核）
差异与遗留    1. MH4U 陨石普通矿石（Yoldspar/Gossamite/Cosmicite Ore）在 GU 中映射为等价原生矿石（Carbalite/Fucium/Eltalite），凶星的碎片与 Novacrystal/Purecrystal 保持原样。
              2. 蛇王龙与蛇帝龙都从姿态 0 盘柱待机入场，未接入各自的独立登场演出 d0801.arc、d0802.arc。
              3. 动态 SBC 攀爬承载手感、过热发光层 XfB__m00_ang / XfB__m00_add 的 Switch 着色器亮度及双实体联机同步需实机验收。
```

[成品回放](../tests/verify_dalamadur.py)覆盖原生采集点完整复用、拒绝初始 `1:61` 后尾部保持等待且 `k02` 完好、俯冲中拒绝或接受硬直、双端连续 `7:79`、重复动作包和 `1 → 2 → 1` 交接。三次伤害为 1000、200、100，重放首轮包和末轮包后共享 HP 保持 13700。

[动作回放](../tests/verify_motion.py)由成品回放调用，保留 GU `0xADB3C` 的逐帧清标志、地形校正、速度计算和 `0xA8138` 的模型矩阵生成。切回原生空回调的对照组在测试地面上把模型抬到 Y=260。启用物种回调后，`7:65` 的 573 和 `7:79` 的 576 在地面命中、未命中、旧地面高度残留三种情况下分别保持 Y=-14539 和 -17949，模型矩阵与模拟坐标一致，前向量与朝向一致，没有额外速度。地面返回值、无关场景和角色系统用桩提供。

[成品骨骼采样](../tests/verify_surfaces.py)用 GU `0xAFE6B4 / 0xAFE6D4` 对实际 LMT 解码并按 MOD 父子关系计算位置。573 第 197 帧与 576 第 81 帧的局部根高度都超过 16000。533 末帧直接回 21 时，头骨 5 相差约 6308 个单位，接 535 首帧相差约 2 个单位，535 末帧与 21 首帧重合。还检查三姿态倒地、起身及后半身两种摆尾收招。

动作回放覆盖全部 `7:65..85` 的双实体片段、等待帧、位移、回场、6 条姿态转场、硬直与起身、60 帧轮询、握手重试与 1800 帧超时。检查 GU `0xB0170` 两层提交及 `0x726DC` 权重写入，按 4U `0x948800` 的目标坐标样本核对结果，另测单层模型回退。动作提交以记录桩代替绘制，采样结果不能代替实机画面。

待机错帧用例由 GU `0x951A80` 推进两个实际循环。每刻 4 帧，俯冲 `7:70` 从前后身采样 `216/220`、`220/216`、`0/340` 开始。独立等结束位时相差 636、636、300 帧。修复后本体先更新时，三组都在同一刻进入 573 / 673。极光 `7:74` 交换更新顺序，从 `96/100` 开始，后半身在本体出招后的下一刻进入 676。回放随后打断本体，检查后半身复位。

极光逐帧核对本体两方向共六个动作和连招 `7:80` 的姿势 3、4。第二方向第 380 帧朝向为 29258，第 448 帧开始抬升，第 506 帧 Y 为 -16969。回放同时检查正常收招和中断后的根坐标与朝向。

[蛇背检查](../tests/verify_surfaces.py)随成品回放运行。读取两份敌人 ARC 内的 MOD、LMT 和 SBC，核对两份动作库相同、42 段后半身动作保留骨 200 且没有重复的骨 0 轨道。将本体骨 0 的世界矩阵应用于相对姿势后，接缝 14 个共用顶点全部重合。取盘柱动作 `1 / 101` 的参考姿势，在 `X = -2200`、`Z = 200..-1200` 每隔 10 单位向下取样，共 141 点。141 点全部命中，六处高度与原版 EMD 三角带相差小于 1 单位。另对成品绘制组 0 和 1 的顶点按权重蒙皮，核对同六点的主躯干与承载面间距均小于 60 单位。该检查排除背刺与破坏覆盖层。

ARM32 回放覆盖两种生成顺序、用 GU 原生挂接、局部矩阵构建和父子矩阵合成检查动作 1、21、41 的参考姿势，要求后半身世界矩阵与父骨逐项误差小于 0.01。本体先销毁时同时检查模型和状态记录解绑。读取成品 BDD，按参考姿势展开接缝两侧四段胶囊，用 GU `0x1680D8` 检查两侧边界内外各 10 单位的接触与分离。该检查没有模拟完整的猎人移动和推回。

ARM32 回放保留 GU 的 `0xC47DEC`、`0xC473C0` 和 `0xC18038`，核对破头、无效骨骼恢复及俯冲回到盘柱后首帧的矩阵队列。实机需另外验证沿后半身走到前半身、破头后登头、俯冲后重新上背和侧面接触，观察是否穿模或跌落。
