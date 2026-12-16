# 极吼雷狼龙 · 验收与定位

[返回极吼雷狼龙首页](../README.md)

## 离线验证

先按[构建与使用](../README.md#构建与使用)生成运行时、古迹与怪物插件。以下命令从仓库根目录执行。[本地输入](../../../docs/build.md#本地输入和构建)列出各解码文件的来源。

```sh
base=plugins/em057_11-howling-zinogre/dist/em057_11-howling-zinogre/romfs/nativeNX
export EM057_11_PLUGIN="$base/plugins/em057_11_howling_zinogre.nro"
export EM057_11_ARC="$base/arc/enemy/em057_11.arc"
export MHGU_SDK_NRO=plugins/mhgu-sdk-runtime/dist/mhgu-sdk/romfs/nativeNX/plugins/mhgu-sdk.nro
```

### 任务、图标与选招

完成打包后，在可导入 Unicorn 2 的环境运行。音轨对照使用解码后的 `mhfdat.bin` 和本次 Forge 构建的 `bindings.rs`。

```sh
python3 plugins/em057_11-howling-zinogre/tests/verify_motion_audio.py "$MHFZ_DECODED_DAT" plugins/em057_11-howling-zinogre/target/assets/bindings.rs
python3 plugins/em057_11-howling-zinogre/tests/verify_identity.py "$MHGU_ROMFS"
python3 plugins/em057_11-howling-zinogre/tests/verify_hunt.py "$MHGU_ROMFS" "$MHFZ_DECODED_EMD"
python3 plugins/em057_11-howling-zinogre/tests/verify_quest_icon.py
python3 plugins/em057_11-howling-zinogre/tests/verify_notes.py
python3 plugins/em057_11-howling-zinogre/tests/verify_selection.py "$MHFZ_DECODED_EMD"
```

`verify_notes.py` 验证首次讨伐、翻页、图标、记录及角色切换。感知用例由 `verify_identity.py` 调用，怪物耐性由 `verify_hunt.py` 调用。双猎人回放检查开场远处识别、背后 1001 与 1000 的边界、计时过期、离区、随从猫保留及再次接战时仅补一次仇恨。

身份与完整狩猎回放启用[低地址读写检查](../../../docs/porting/monsters.md#按功能验收)。在古迹核对物种槽 40–44 和地图巡逻回退，保持初始 EMC 表号 0，检查 600、1000、1600、2400 及范围外的仇恨增量。

`MHFZ_DECODED_EMD` 指向经 ECD、JKR 解码的原版 `mhfemd.bin`。Vita 回放在九个距离上枚举全部 32 个随机值，覆盖四条阈值的边界和子脚本 41 的二次水平距离判断。源动作另以两个朝向、两种特殊阶段状态运行 25 个请求，共 100 条跟踪。

[回调对照](../tests/verify_callbacks.py)由 `verify_selection.py` 和 `verify_identity.py` 分别调用。Vita 侧执行怒态续时、九组阶段判断、第 314 帧状态写入、四条移动目标换位、56 次挂点请求以及片段 193 两个起播帧的 30 枚飞虫与首尾角度。GU 侧覆盖重复帧、跨帧、非零起播、挂点寿命、落穴中存活与死亡的特效差别。`verify_hunt.py` 检查三档怒态攻击倍率、醒后与麻痹解除后的咆哮、地面和落穴死亡及剥取点。每档都在本地首帧前连续进入 `10:29`、`10:30`，另在片段 110 和 112 的结束信号后交接主控，核对睡眠时长和恢复选招。落穴回放直接注入接触，分别检查睡眠、麻痹、气绝在 115 结束后开始计时。古迹的禁放记录由 `verify_identity.py` 单独核对。另以客机身份加载成品 EMC，接管后在宏 1 的片段 131 通过 GU 头部伤害触发硬直。恢复时检查宏栈已清空、游标回到主表 1，并确认不再直接接片段 130。`verify_quest_icon.py` 从当前任务清单加载 11000001–11000003，检查两条原生绘制路径和原有图标恢复。

GU 成品回放可用 `verify_identity.py "$MHGU_ROMFS" --selection-only` 单独运行选招相关检查，从成品 EMC 以有理数计算每个子脚本的概率，并在固定追踪随机值时向 GU 解释器输入每条分支两端的随机序列，并执行四种前爪请求的左右分支，核对换片时点、追转和逐拍落雷。

### 技能雷光虫与离体判定

联机回归将怪物 `+29728` 设为 0。身份回放检查客机第 72 帧只开一次主通道，结束时不推进 EMC，并验证独立绑骨攻击在接管 AI 后保留命中序号。雷光虫回放让第二个猎人槽进入八发齐射的外侧弹道，用 GU `16B15C` 检查无敌期间免伤、无敌结束后命中和控制权交接后的去重。客机缺少 EMC 和换位后坐标时，回放六种换位前摇、墙体回退和地面查询失败，在下一动作包到达前核对本体落点、虫列和延迟雷击。另测未收到前摇、无效落点、重复和过期动作。分支 52、58 首程各有 16、13 个虫点，第二程各有 6、1 个虫点。

身份回放覆盖等待点校正、零位移起扑、漏收首个通知、重复与乱序倒计时。蓄雷回放检查两端血量分处门槛两侧时的跳过或起播、目标换边时的转身和中途加入时的特殊肉质。先按低血量估算再收到未放电的动作包时，肉质恢复，空中猎人不再触发追雷。收到已放电的动作包后，同一猎人能再次触发追雷。核对片段 37 的中间朝向、177 的后撤位置、199 的收招信号跨主控交接，以及开场等待期间移动目标的起扑轨迹。回放控制数据包投递顺序，未测量实机网络延迟。

`verify_thunderbugs.py` 核对 151 生成当刻的实际球心、156 和 164 的三组轨迹、193 两个入口各 12 批的数量与方向，以及旧动作在换区后不会继续发射。音效请求按基础库和 plus 库分别记录。`verify_callbacks.py` 保留原版 `817333AA` 和 `81733142`，直接检查两个入口的批次和方向。

技能雷光虫的独立回放使用成品 NRO 或 ARM release 的 `.so`、匹配的 ARC 和绑定。它通过公开行为注册表驱动动作，在 GU 猎人碰撞入口检查移动球、雷抗和扣血，并回放地面虫列的间距与延后子粒子。雷球子层另走 GU 的 EFL 加载、UV 更新与绘制参数提交路径，检查四格透边、mip 层数、逐帧采样及每层的绘制提交次数。若绑定就在 ARC 旁，可省略 `--bindings`；`package.py` 会将本次生成的绑定保留在 `plugins/em057_11-howling-zinogre/target/assets/bindings.rs`。

```sh
python3 plugins/em057_11-howling-zinogre/tests/verify_thunderbugs.py "$EM057_11_PLUGIN" "$EM057_11_ARC" --bindings plugins/em057_11-howling-zinogre/target/assets/bindings.rs
```

离体回归使用同次转换生成的 ARC 与同名 `.bindings.rs`，以及匹配的 ARM release 物种插件和 SDK runtime（支持 ELF 或 NRO）。`MHFZ_DECODED_SDT` 指向解码后的原版 `mhfsdt.bin`。回归先执行 Vita 分派、壳体初始化和原生形状函数，再通过 GU 插件公开的更新回调核对 25 次接触。155 的九条胶囊覆盖水平和非零俯仰，另验证了重复采样、跳过完整窗口与 SDK 单独加载时的原生碰撞路径。

```sh
python3 plugins/em057_11-howling-zinogre/tests/verify_detached.py "$MHFZ_DECODED_EMD" "$MHFZ_DECODED_SDT" "$EM057_11_PLUGIN" "$EM057_11_ARC" --sdk "$MHGU_SDK_NRO" --bindings plugins/em057_11-howling-zinogre/target/assets/bindings.rs
```

### 身体攻击、雷击与伤害

单独运行 `python3 plugins/em057_11-howling-zinogre/tests/verify_body_callbacks.py` 可从本地 Vita ELF 回放[31 个身体窗口](combat.md#已接入的身体攻击)、两个 b 包空槽回调及 128/149 的落点调用，输出开始帧和原生持续时间。

[成品身份回放](../tests/verify_identity.py)还使用同次 Forge 构建的带符号 ELF 和生成绑定，核对 GU 的开放帧、持续时间（含首刻扣减后的活跃帧数与 `(now - sample) / clip_speed` 补偿）、场景时钟通道（`7DC2C a4=5`）、动作倍速（`B0870`）、`177` 前置 `1:0` 转向、属性、防御与击退字段（`HDE +8/+9/+11`）、`POUNCE_WAVE` 短震反应 `18`、形状组、断尾条件和关闭。回放还在模式 8 窗口内实际切换 GU 动作，核对骨骼移动、同一猎人的命中记录、满 64 槽时的碰撞和 `16919C` 场景时钟到期。

| 雷击回放项目 | 核对内容 |
| --- | --- |
| 爆点和雷墙 | 连续爆点保留旧落点。199 两轮各 24 波，从 `age = 2` 开始扇形扩散。将模型和模拟位置分开，逐波核对第二轮四条射线的坐标。192 第 20 帧及中断时回收雷墙和电罩 |
| 跨区和挂点 | `sScene` 四种模式下不提交异区粒子并释放已有特效，保留怪物所在区的世界攻击。检查 20 个落雷的父子层跟随与触地回收。第一道第 9 刻离地 2480，第 43 刻离地 15，第 44 刻触地 |
| 判定与追雷 | 首次蓄雷中途降至半血以下、客机跟随与中断、特殊肉质切换、`THUNDERBUG_BOLT`（SDT 8）的半径 800、`y..y+1000` 胶囊，175 片段 0.90 倍速下的对空追雷及冷却 |
| 移动 | 173(0) 零前冲，`27→148` 与 156、164、183、198、25、190 的位移，126、127、189、194、199 逐场景帧追转，`3:40`、`3:41`、`3:43`、`3:44` 在前摇保存目标，到 182 按最新朝向落地 |
| 生命周期 | SDT 14（`ATTACK_STEP_BURST`）的场景时钟，SDT 9 布设音效 `plus(31)`，GU 64 个形状槽已满时的猎人命中和缓冲区恢复。地形和骨骼使用固定夹具 |

回放覆盖两种加载顺序、17 个资源槽、任务解码和独立物种记录。GU 原生 DTB 与 DTT 读取器直接解码成品，之后通过成对绑定入口写入个体，读得基础缩放 1 和任务倍率前的体力 7200。动作回放从个体的 GU 逐帧虚方法进入，检查模拟暂停、恢复、动作播放和完成续行。

碰撞用静止骨骼矩阵和一个猎人目标；实际运行 GU 的空间相交、肉质查询、部位结算和双方体力更新。测试射击威力 100，命中头部后体力从 7200 降至 7183，头部耐久从 1300 降至 1283。再次命中并越过阈值后，GU 标记头部硬直并重置其耐久；GU 的硬直动作切换会关闭进行中的攻击。

在固定攻击倍率为 1 的碰撞夹具中，极吼威力 80 的身体攻击对防御 0、80 的猎人分别造成 80、40 点伤害，移出范围后双方均无命中。实机动画姿势下的判定位置、联机同步和完整狩猎流程仍待验证。

[猎人异常与免疫技能](status.md#受击回放)

## 部位与断尾

`EM146_FMOD` 指向解包后的 `em146_b.pac` 成员 `0 → 0`。`EM057_11_PREVIOUS_ARC` 指向单独保存的旧版 ARC，供断尾回放对照。

离线回放直接执行两作的 ARM 程序，输入解码后的 `mhfemd.bin` 和上述 FMOD 成员。它在倍率 1 下逐点跨越耐久边界，核对原版登记、GU 剩余耐久、GU 绘制掩码及对应网格。断尾回放还检查 111 在重复和跳帧采样下仅按序提交 15 条基础音效。回放覆盖所有 40 个本体绘制项，含断面与尾尖互换，并以同一初始随机数对照原版眼睑计时、暂停和跨刻采样。两个独立的 GU 实例通过 `CB330` 和 `CC154` 交换后腿硬直动作。部位 5 从计数 12 开始，第 13 次硬直播放片段 100，第 14–17 次均读到 14 并播放片段 103。每次收包前清空客机的剩余耐久，第 15 次后交换主控。双方耐久均恢复为 1150，动作扩展中没有部位进度。

同一回放加载成品 DTP，验证两只前爪同时破坏只登记一次。另用两个实例交换 `CB330` 动作包与 `CBF10` 破坏通知，分别先送通知、先送动作，再重复投递通知。两端各有三项报酬，每项次数为 1。客机接管后再破另一只爪，队列不增加。

```sh
python3 plugins/em057_11-howling-zinogre/tests/verify_breaks.py \
  "$EM057_11_PLUGIN" "$EM057_11_ARC" "$MHFZ_DECODED_EMD" "$EM146_FMOD"
```

```sh
python3 plugins/em057_11-howling-zinogre/tests/verify_tail.py \
  --arc "$EM057_11_ARC" --plugin "$EM057_11_PLUGIN" --sdk "$MHGU_SDK_NRO" \
  --baseline "$EM057_11_PREVIOUS_ARC"
```

## 常驻背光

[成品检查](../tests/verify_identity.py)核对绘制组 14、材质 36、贴图 09 的绑定与透明度通道。[部位回放](../tests/verify_breaks.py)把成品的材质动画交给 GU `B0B5EC`、`B0B718` 和 `B0EA4C` 读取、复制和插值，逐个对照 Vita `81B41DAA` 的 61 个采样点以及回绕后的取值。回放验证曲线和周期，实际起播时刻与最终合成需在游戏中观察。

## 实机复现

极吼出场后先从正面观察[常驻背光](presentation.md#常驻背光)，以暗色山体为背景，再绕到侧面看它转身。检查光晕随时间明暗变化、边缘没有整片青绿色三角形，单独移动的虫点仍可见。换区返回后重复观察。

进任务后看不到极吼时，按顺序检查 MHGURecomp 的 `log.txt`。古迹主目标应出现在 1 区。

| 日志关键词 | 能确认的事实 |
| --- | --- |
| `em057_11 created`、`em057_11 active` | 出场槽与区域，首次更新的坐标、模型绑定、三轴缩放和体力 |
| `em057_11 entry hunter`、`em057_11 thunderbugs` | 触发开场的猎人，GU 接受的首批虫群粒子数 |
| `em057_11 motion`、`em057_11 frame=` | 前 32 次换片的朝向和双方坐标。第 1、60、180 个有效模拟帧的动作、EMC 状态、片段和采样，区分静止和待机 |
| `em057_11 detected hunters`、`em057_11 combat macro` | 首次进入战斗子脚本前的发现掩码变化与首次战斗调用 |

排查吸收防御后被击飞时，`em057_11 contact` 记录每只极吼前 64 次进入猎人受击处理的接触，含当前片段、动作采样、猎人动作、GU 回避无敌剩余时间、接触序号、攻击威力、反应编号、来袭方向、猎人朝向和坐标。`em057_11 burst` 同时记录升空爆点球心和当时的目标坐标，每只极吼最多 44 条。该记录表示进入受击处理，最终扣血与格挡结果还需结合猎人动作核对。

实机曾记录片段 173 第 58 帧斧吸收防御成功，第 73 帧另一序号的爆点在旧版保护已到期时命中。斩斧插件现在按原版顺序执行成功动作的保护事件，SDT 14 按 `81E1B136` 计入生成时消耗的一刻。离线检查覆盖原版壳体退休、GU 最后一个爆点的寿命及斩斧重叠时的受击资格。

[怪物移植验收](../../../docs/porting/monsters.md#按功能验收)
