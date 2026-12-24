# 武器与共享入口排查

先记下版本、武器和风格 ID、输入顺序、起始状态与地图。复现前核对[安装文件](build.md#安装和确认)。单把武器的故障从[插件索引](../plugins/README.md#武器)进入。

[装备箱、交易与存档](../plugins/mhgu-sdk-runtime/docs/equipment-troubleshooting.md) · [注册与命令](#注册输入和状态) · [换区](#加载换区和收刀) · [地形](#动作方向和地形) · [命中](#命中和骑乘积蓄) · [音画](#声音和渲染) · [联机](#联机)

## 构建和启动

| 现象 | 已有案例与排查方法 |
| --- | --- |
| 出发后闪退，日志末尾为 `2002-6905` | 对照日志中的 `nn::fs::OpenFile` 和加载路径。旧 SDK 在怪物首次更新时用 `romfs:/` 探测行为脚本，GU 通常挂载在 `app:`，打开文件时会因挂载名不存在而中止。更新 `0-mhgu-sdk` 后，脚本探测使用 Forge 返回的挂载名。 |
| 挥空正常，首次打中怪物时在特效和伤害数字出现前闪退 | 若加载了伤害数字插件，检查实机所用 SDK 的属性会心挂点。旧版挂在 `17729C`，Switch Forge 写入的第二个字覆盖了普通命中的跳转目标 `1772A0`。大剑接触红莲狮子的离线回放可在此复现无效指令。修订版改挂 `177290`，保留原版跳转目标。核对实际覆盖的 SDK 哈希，跨伤害服务版本升级时配套更新实用插件和武器插件。见[伤害入口](../plugins/mhgu-sdk-runtime/docs/combat.md)和[伤害数字回放](../plugins/mhgu-utilities/tests/verify_damage_numbers.py)。 |
| IDE 或命令行报 `.json target specs require -Zjson-target-spec` | 从插件目录运行构建，确认 Cargo 读到了该插件的 `.cargo/config.toml` 和 `[unstable] json-target-spec`，并使用对应 nightly。 |
| 代码已改，回放或游戏里还是旧行为 | 比对插件根目录、`dist` 及游戏模组目录里的 NRO 哈希。离线脚本通常加载 `dist` 中的成品。改了动作程序、音库或粒子等资源时，重新打包相关插件并同步配套资源。 |
| 褪色者构建时找不到玩家动作包或武器部件 | 检查 `ELDENRING_DAT` 是否指向游戏资源根目录。展开文件优先于归档中的同名文件。使用归档时检查索引与数据文件是否成对、版本是否一致。见[资源输入](../plugins/tarnished/docs/implementation.md#资源输入)和[资源验证](../tools/eldenring-resource/README.md#验证)。 |
| 从暂停菜单打开使用说明书时闪退 | GU 的两种提示栏分别写入第 1 组的子控件 13 和第 9 组的子控件 1。若日志调用栈依次经过 `5CB780 → 642B6C → 547564`，核对实际提示栏虚表和子控件数量。运行时通过当前布局的虚方法写提示，控件不足时仍可按 A 阅读。[说明书回放](../plugins/mhgu-sdk-runtime/tests/verify_manual.py) |
| 暂停菜单操作手册返回时或启动期间崩溃 | 核对风格注册器 NRO 及故障栈是否经过 GU `65F7A4`。该入口第二条指令有 PC 相对取值，Forge 的旧 trampoline 复制后会读错位置。当前关闭钩子直接走原生对话框关闭和移除入口。用[共用武器验收](../plugins/mhgu-sdk-runtime/tests/verify_weapon_styles.py)检查无对话框、已有对话框、两个手册入口和返回。 |

## 注册、输入和状态

| 现象 | 已有案例与排查方法 |
| --- | --- |
| Switch 装备箱只出现部分极之型 | Forge 的插件初始化顺序可能随环境变化。武器入口通过 `registry::when_ready` 登记完整初始化函数。用[整合包启动回放](../plugins/mhgu-sdk-runtime/tests/verify_weapon_styles.py)验证注册器最先、按 NRO 文件名排序和最后启动两种情况。 |
| 褪色者能预览模型却没有专属招式 | 检查 `w100` 清单中实际穿戴武器的 `traits`。确认 `tarnished:moveset` 的 `set` 对应[已登记动作集](../plugins/tarnished/src/equipment.rs)，并确认动作库与 NRO 来自同一次构建。见[换装回放](../plugins/tarnished/tests/verify_port.py)。 |
| 碎星大剑的动作、外观或声音不对 | 核对[本篇资源输入](../plugins/tarnished/docs/implementation.md#资源输入)。构建日志应显示玩家部件 `wp_a_0454.flver`、普通重攻击 `a026_030505`、蓄力重攻击 `a026_030500`、唤星 `a832_040000` 和唤星追击 `a832_040010`。对照[动作槽表](../plugins/tarnished/docs/implementation.md#动作与判定)确认男女共 36 段，`tarnished.arc` 与 `tarnished.nro` 来自同一次构建。 |
| 拔刀唤星时崩溃，日志出现 `no function at 0 (lr=2251dc)` | 检查唤星第 90 帧、唤星追击第 0 帧的双剑特效是否经 `Character::particle_parent()` 取到粒子父对象。直接传猎人地址会覆盖虚表，随后相机更新调用空函数。见[唤星的粒子挂点](../plugins/tarnished/docs/implementation.md#唤星的粒子挂点)。 |
| 独立模式抢不到控制权或结束后没恢复 | 确认运行时与内容 NRO 已一起重建。检查组 ID 与优先级、组内成员 ID、独立槽和报文组冲突，再查 `matches`、`enter` 与 `resume` 返回值。检查猎人是否已换区、力尽、换装或进入 GU 受制动作。用[多组回放](../plugins/mhgu-sdk-runtime/tests/verify_controllers.py)检查回滚及暂停中失效。 |
| 装备箱没显示自定义风格 | 检查注册器和当前武器的 NRO 是否都已加载、`when_ready` 回调是否执行、自定义风格编号是否冲突。注册器按当前 GU 武器筛选列表。未注册的编号或武器不匹配时会沿用原版。更新后在装备箱重新选择，并在 GU 保存游戏。详细配置见[注册器 README](../plugins/mhgu-sdk-runtime/README.md)。 |
| 队友状态仍显示原版风格 | 核对双方 SDK 是否支持装备资料同步，以及查看方是否已注册对方的编号和武器。用 `verify_menu.py` 回放 `netPlData` 收发和状态页。GU 的装备风格字节始终保留原版值。 |
| 装备箱能选极之型，但操作指南缺页或找不到该风格 | 检查该武器 NRO 是否带有最新的 `src/manual.txt` 并成功调用 `manual::bind`。核对空行分页、操作页的制表符和行数。用同一套安装包分别走猎人笔记和暂停菜单。见[手册格式](../plugins/mhgu-sdk-runtime/docs/styles.md#武器风格)及[手册回放](../plugins/mhgu-sdk-runtime/tests/verify_manual.py)。 |
| 选中极之型还出现勇气纳刀或勇气槽 | 核对 `independent`、实际选中的本地武器风格，以及引擎的内部表索引。菜单预览、状态页、实际动作和已创建的 HUD 有不同的查询点。自定义 ID 由注册器保存，GU 装备里的原版风格字段仍供原版路径使用。 |
| 装备扩展武器后仍显示回退武器的专用槽 | 在 `544CC8` 核对当前任务猎人的装备记录和 SDK 实际选中的扩展武器。由 `544E44` 登记到布局的控件全属于原版武器专用 HUD 时，`544DB8` 跳过绘制。回放覆盖共用布局和斗技大会固定装备的恢复路径。[磁斩锤战斗回放](../plugins/magnet-spike/tests/verify_battle.py) |
| 任务结算时穿龙棍或磁斩锤 HUD 残留 | 在 GU 状态栏 `64571C` 更新后检查主组 10 的可见位及原生状态门 `666380(0)`。任一关闭时，SDK 隐藏所有自定义槽、准星和临时提示。布局仍交给原生绘制。[磁斩锤战斗回放](../plugins/magnet-spike/tests/verify_battle.py) |
| 附加肩键在奔跑中失灵，或交换键位后打开聊天 | 先用 GU `65FA04` 核对当前附加肩键。奔跑过滤前的按键在任务角色 `+5124`，常规已过滤按键在 `+5112`。聊天入口在 UI 按键流上暂时屏蔽同一个键，手动菜单、触屏事件和猎人指令各自检查。见[聊天回放](../plugins/mhgu-sdk-runtime/tests/verify_chat_shortcut.py)。 |
| 收刀、奔跑或长按时招式串了 | 从 GU 已接受的请求查起，区分普通拔刀、拔刀防御、拔刀上挑和切招。大剑的原生拔刀防御路由有独立的入口。双剑的 `X` 是斩下，`A` 是回旋斩，极鬼人时的 `A` 有专属派生。用实际 GU 命令位核对 `X+A`、按下和长按，避免先后两套输入逻辑争用。见[武器路由](../plugins/mhgu-sdk-runtime/src/weapon/style/routes.rs)。 |
| 不能预输入、派生延迟，或同一次按键出两招 | 先查 GU 是否已写入另一个目标槽，再查 FZ 派生的接收和执行帧。大剑翻滚的四蓄上挑需要让 GU 先完成 `X+A` 判定，双剑和斩斧的翻滚也需要核对原版表抢占。复现时分别试单键、两键同帧、错开一帧及肩键组合。见[命令表绑定](../plugins/mhgu-sdk-runtime/src/weapon/style/commands.rs)。 |
| 混入 GU 滑步、跳步或风格专属派生 | 公共组派发器 `2CBFCC` 将 `1:55–63/159–160` 交给武器虚表 +1916，`1:64–67/204` 交给 +1936；空战、武士道与勇气也有独立分支。检查 `2E9B7C` 是否在消耗缓冲前整理命令表，`2AB670` 是否同时拒绝直接请求。组 32 由 `2C4EEC` 派发，扩展武器需显式登记普通防御，或实际结算精确防御。联机检查 `1FF308` 是否根据已识别装备资料应用同一规则，并验证普通队友仍可使用 GU 派生。[双刀回放](../plugins/mhgu-sdk-runtime/tests/verify_deflection.py)、[联机回放](../plugins/magnet-spike/tests/verify_peer.py) |
| 扩展武器被击飞后混入 GU 防御动作 | 核对 `64:6/7`、候选防御组 32 和已选装备。命令绑定及直接切招只在 `guard::bind_stance` 登记后放行回退武器的举盾槽。检查 R 和 B 同时按下时，公共受身输入仍保留。切回原版装备后核对原版命令表和请求结果。[磁斩锤回放](../plugins/magnet-spike/tests/verify_inputs.py)、[固定配装回放](../plugins/great-sword-extreme/tests/verify_menu.py) |
| 太刀按组合键后松 R 误出气刃，或铳枪持盾按 X＋A 变成防御突刺 | R 已按住时，`27CA28` 可能只标记 X＋A（`0x40`）。同时检查 GU 肩键长按位和武器专属映射。太刀应消费本次 R，铳枪应进入龙击炮派生。分别回放三键同按、R 先保持多帧及两种肩键布局。见[太刀离线回放](../plugins/long-sword-extreme/tests/verify_fidelity.py)和[铳枪离线回放](../plugins/gunlance-extreme/tests/verify_port.py)。 |
| 攻击接侧向回避变成普通翻滚 | GU 接受动作 `1:6` 后在阶段 0 编码动作 28。分别检查转入翻滚前和原生起手时的映射，并覆盖松杆和退出后的下一次普通翻滚。见[单手剑交接回放](../plugins/sword-shield-extreme/tests/verify_lifecycle.py)。 |
| 大剑精防反击或太刀气刃放出斩朝向与设置不一致 | 用不同的镜头和猎人朝向测试两种指定方向类型。核对执行帧读取 `attack_turn_yaw`，大剑反击按目标方向转身，太刀有侧向输入时偏转 22.5°。见[大剑回放](../plugins/great-sword-extreme/tests/verify_style.py)和[太刀回放](../plugins/long-sword-extreme/tests/verify_fidelity.py)。 |
| 方向加单键在组合键确认前回中，出招退回无方向派生 | 在原生输入回放中记录按下沿、确认帧与执行帧。太刀、斩斧、铳枪、双剑和片手剑的相关方向单键用 `DeferredAttack` 保存选招输入。穿龙棍的空中回避和炮击后跳步用 B 按下时的方向。见[太刀回放](../plugins/long-sword-extreme/tests/verify_fidelity.py)和[穿龙棍回放](../plugins/tonfa/tests/verify_port.py)。 |
| 收刀后有 A 提示，按键却无法采集 | 记录最后一招、当前动作组和槽及其结束标志。对比收刀后直接按 A 与先移动一步再按 A，确认是否已回到 GU 的地面公共动作。若仍停在拔刀、收刀或回避的恢复动作，检查是否观察到片段实际结束。[公共动作回放](../plugins/mhgu-sdk-runtime/tests/verify_ground_recovery.py)检查收刀最后一帧的 GU 退出条件，采集本身需要实机复现。 |
| 狩技槽满却不亮、武器狩技无动作或卡在最后一帧 | 分开核对装备槽位、GU 蓄积和显示、`HUNTER_ART` 派生窗口、武器专属起手与续段。血风陀螺的原生处理器依赖层结束位切换到下一段。只在确认指定层的前后两次播放位置都到片段末端时补结束信号，继续由原生处理器收尾。见[双剑动作适配](../plugins/dual-blades-extreme/src/motion.rs)。 |
| 骑乘成功后小刀不出招 | 骑乘小刀属于 GU 武器组 `16`，槽 `803..=805` 和 `810` 由公共骑乘动作处理器负责。自定义风格过滤原版武器招式时需统一放行这些槽，大剑也要保留对应的原生切换收尾。见[原生槽解析](../plugins/mhgu-sdk-runtime/src/weapon/style/routes.rs)。 |

## 加载、换区和收刀

磨刀火星或完成闪光异常时，核对 GU 右腕关节 8 的当前姿势。MHF-Z 的摩擦声 72 位于第 100、146、192、240 帧，移植用这四个时点发射共用火星。第 274 帧的族 21 闪光在 w11 片段 1210 由 MOT 触发，在公共片段 413 由 Vita `817BEDEC` 触发。原版共用一个随机旋转，沿摄像机局部 Z 轴偏移 30，最后一层延迟两个 30 Hz 刻。[穿龙棍回放](../plugins/tonfa/tests/verify_port.py) · [磁斩锤回放](../plugins/magnet-spike/tests/verify_battle.py)

磨刀时刀刃朝向异常，先核对猎人与武器是否在播放配对的动画。GU `2D6634` 请求 5255，磁斩锤对应 FZ `817E09CE` 选用的公共动作 413 和 `8121E3EA` 选用的部件动作 18。GU 装备事件 30 的有效范围是第 20 至 323 帧，FZ 武器关键帧在第 21 至 339 帧使用左腕，其余帧使用无额外偏移的胸骨挂点。捂耳时则核对 GU 公共动作 1011、1012、1085、1086 的装备事件 2，即使战斗标志仍为拔刀也应背负。[磁斩锤部件回放](../plugins/magnet-spike/tests/verify_battle.py)

| 现象 | 已有案例与排查方法 |
| --- | --- |
| 压缩资源版进任务后缺动作、特效或声音 | 检查同次构建的 `0-mhgu-sdk/` 和 `1-frontier-weapons/`（含 `common.arc` 与各武器 ARC）是否完整安装，并确认武器完成归档路由及粒子渲染器注册。首次资源请求应先读取共用 ARC，再读取武器 ARC。档内贴图应早于 MRL，模型应早于 EFL，EFL 应早于 PEL，音频样本应早于 SBKR 和 SRQR。用[发布包回放](../tools/tests/verify_packed_release.py)核对顺序和引用。 |
| 任务加载页短暂停顿，或第一次拔刀才卡 | 检查 GU `29B7D4` 后本地风格预读传给 `BCAD18` 的加载标志。LMT 和私有 HTS 用 `1` 同步准备。PEL、SRQR 和 HUD TEX 用 `2` 提交给原生加载线程。核对资源 `+80` 的完成位，确认后台未就绪时消费方会跳过且不会重复读盘。穿龙棍和磁斩锤在本地任务初始化绑定 GU 的空闲槽。其他风格可在首次播放时绑定。升级后若拔刀或攻击仍走 GU 动作，核对武器 NRO 和同包的 `0.lmt`、`2.lmt`、`4.lmt` 是否一起安装。见[共用武器验收](../plugins/mhgu-sdk-runtime/tests/verify_weapon_styles.py)。 |
| 固定配装任务的专属狩技消失 | 在 GU `29B7D4` 返回后核对猎人的实际装备记录。只有该记录属于本地角色且已选择扩展武器时，SDK 才调用 `286318` 按扩展武器校验狩技。任务配发记录沿用 GU 的狩技配置。[固定配装与扩展武器狩技回放](../plugins/great-sword-extreme/tests/verify_menu.py) |
| 联机结算后猎人防具或脸发缺失 | 检查队友装备包写入后、`26FC24` 重算前，已占用房间装备的 `+1292` 是否仍指向使用它的猎人。`26E964` 依靠这个引用登记防具变更。`27B9C8` 每帧先运行 `2861F0`，再运行 `288954`。目标部件忙时应保留猎人 `+9344` 的变更位。脸发由 `276478` 直接请求，等身体通过阶段 3 后再准备。回放统计各部件实际进入 `2899FC` 的次数。[人物部件回放](../plugins/magnet-spike/tests/verify_lobby_model.py) |
| 返回集会所后扩展武器缺失，或仍显示原版底座 | 已知装备应在 `288D10` 等到所需模型就绪后才离开阶段 3。核对 `289670` 首次绑定的主副手模型。若队友资料晚到，检查新身份是否登记了一次装备变更。房间槽位复用时，即使旧猎人仍在加载，新装备也应绑到 `26FD90` 登记的新猎人。[集会所模型回放](../plugins/magnet-spike/tests/verify_lobby_model.py) |
| 换区途中仍看到队友的武器特效 | 同时核对猎人的区域与 GU 当前显示的区域。场景模式 5、6、8 读取场景偏移 73，其余模式读取 77。位置包可以继续同步武器状态，发射粒子前单独检查可见性。穿龙棍的持续棍影还要在动作退出时释放已生成的粒子。见[猎人区域查询](../crates/mhgu-sdk/src/hunter.rs)与[穿龙棍回放](../plugins/tonfa/tests/verify_port.py)。 |

## 动作、方向和地形

- **持刀刹停结束当刻吞掉双推**：分别把第二推放在刹停结束前、结束当刻和结束后，核对普通刹停回持刀自由态与磁斩锤 42→41 / 46→45 / 40 / 44 起跑（详见[刹停续跑](reference/weapon-runtime.md#刹停续跑)与[刹停续跑回放](../plugins/mhgu-sdk-runtime/tests/verify_sprint_restart.py)）。
- **空中被队友上挑后受身异常**：核对 GU `2EE508`（槽 141/142）与 `2BB164`（片段 1034 的 15 单位着地计时后转 48）是否将同一个 10 刻受身窗口应用在着地后的 48，并受 FZ 受击锁定约束。
- **连段过早接受输入或触发事件**：分别记录片段起播帧、混合倒计时、循环号和四个派生门槛，确认当前循环在混合结束后才检查动作帧门槛（详见[逐行对照](reference/weapon-runtime.md#fz-动作时序逐行核对)）。

| 现象 | 已有案例与排查方法 |
| --- | --- |
| 攻击或回避方向错误，必须松开再推摇杆才会转向 | 对照 GU 世界朝向、摇杆目标朝向、源相对角和片段根位移。分别检查预输入帧和执行帧的方向，覆盖持续推杆、转相机及提前回中。斩斧沿用 GU 原生死区，通过 `live_relative_stick_yaw` 修正按住输入时锁住的相机角。回放缓冲按键时也要覆盖 GU 到下一帧才确认单键的情况。见[GU 移动接口](../crates/mhgu-sdk/src/weapon/style/movement.rs)。 |
| 斜坡上松杆刹停时身体突然前倾或侧倾 | GU `282FD8` 启用动作根位移时也会设置 `+9488 & 0x100000`。原生步行 `2E5810` 和待机 `2CD7A4` 关闭此位。比较冲刺、刹停、待机和普通攻击经过 `2E91FC` 后的俯仰 `+4072` 和侧倾 `+4080`。需保留刹停的根位移和普通攻击的随坡倾斜。[坡面姿态回放](../plugins/mhgu-sdk-runtime/tests/verify_slope.py) |
| 地面回避卡进台阶或滑到边缘提前悬空 | 对照 GU 翻滚 `2CF8A4` 的地形标志。检查 `2E7AA0` 的身体扫掠是否包含台阶立面层 `0x400`，再检查 `2E846C` 是否在脚下失去支撑时才切换动作。正撞和斜擦台阶需要分别检查法向和切向位移。[地形回放](../plugins/switch-axe-extreme/tests/verify_routes.py) |
| 走向较高台阶时卡在起爬或收尾 | 收刀中台阶从 `1:5` 进入。核对 `26FD90` 绑定后的任务装备是否为大剑行和公会风格，再核对 `29B514` 的命令目录及 `2CE768` 的台面出口。回放以片手剑作原版装备，验证换上扩展武器后连续通过两层台阶。[台阶回放](../plugins/mhgu-sdk-runtime/tests/verify_climbing.py) |
| 冲刺爬台阶后变成走路 | 检查 GU 攀爬和落地动作、持刀状态及摇杆位移，确认落地后是否应恢复冲刺。[大剑战斗控制](../plugins/great-sword-extreme/src/battle.rs) |
| 能爬墙但按不出壁上小刀，或按住 R 时输入丢失 | 从 `com_m0.arc` 公共表 1015 的 `16:801` 跟到表 1030、1031 的后续刀，再检查 `2AB670` 是否允许这些公共槽。磁斩锤的 R 组合键只应在武器、持刀翻滚和地面起手时消费 GU 指令 0、31。用同一回放对照 SDK 单独加载和八种风格的贴墙、四向移动、脱墙与翻顶。[攀爬回放](../plugins/mhgu-sdk-runtime/tests/verify_climbing.py) |
| 攀爬或受击后卡在原地 | 记录卡住时的动作组、槽、阶段和墙面接触位。墙面反应 `64:64/65/86–90` 应按接触转到 `1:9` 或 `4:5`。若停在地面吼叫或风压反应末段，检查 `2C181C` 拿到的举防路线是否与 `2AB670` 的许可一致。回放分别覆盖普通武器、穿龙棍和磁斩锤。[受击恢复回放](../plugins/mhgu-sdk-runtime/tests/verify_reaction_recovery.py) |
| 空中下劈原地落下或距离偏短 | 空中 X 终结的前进速度与空舞连斩、普通终结分别配置。核对水平速度写入、角色面向、开始及落地时机，GU 按轨迹和地形计算实际距离。同一个速度在不同落差下有不同位移。见[双剑空中动作参数](../plugins/dual-blades-extreme/src/program.rs)。 |

### 恢复自由移动后转身 GP 仍被正面击中

先让第一次防御成功动作收完，回到持刀待机或步行。在同一次更新内反推摇杆并重新起手，再测转完身松杆后起手。记录猎人实际朝向 `+4076`、防御朝向 `+5280` 和来袭角 `+12824`。GU 的步行处理 `2E5810` 通常会调用 `27F678` 更新目标朝向，风格控制器先接管动作时会跳过这一步。

大剑、太刀、斩斧和磁斩锤在持刀自由态用 [ground_facing](../crates/mhfz-sdk/src/weapon.rs) 读取 GU 行走方向，摇杆在死区内则取猎人当前朝向。进入防御时同步两个朝向，起手后推杆不再改变防御方向。核对正面可防、背后不可防，并分开测试成功动作内直接派生的转向规则。

### 扩展武器偶尔播放底层武器动作

- **GP 后跳到大剑防御、掉斩味或扣耐力**：核对 `2F2BA0` 可防结果、`2F0670` 结算与 `2AB670` 切招，确认 GP 返回 `Decision::InPlace`（规则见[注册与动作交接](reference/weapon-runtime.md#注册与动作交接)）。用[大剑](../plugins/great-sword-extreme/tests/verify_style.py)、[太刀](../plugins/long-sword-extreme/tests/verify_fidelity.py)、[斩斧](../plugins/switch-axe-extreme/tests/verify_port.py)与[铳枪](../plugins/gunlance-extreme/tests/verify_port.py)回放检查 GP 与普通格挡。
- **GP 成功后被连续爆点击飞**：沿 GU `16B15C` 核对后续接触序号与猎人 `+11072` 的保护余量（4 刻格挡保护 + 下一次武器更新的 7 刻入场保护，见[受击恢复](reference/weapon-runtime.md#受击后的公共恢复)），并对照[极吼接触日志](../plugins/em057_11-howling-zinogre/docs/validation.md#实机复现)与[斩斧回放](../plugins/switch-axe-extreme/tests/verify_port.py)。
- **私有动作误播原版片段**：检查 `29B7D4` 后私有 LMT 是否绑定至空闲槽 8–15，缺片或槽满时应返回 `0xffff`（`action::NO_MOTION`）而非误落入原生库（见[扩展动作库预读](reference/weapon-runtime.md#扩展动作库预读)与[双武器回放](../plugins/mhgu-sdk-runtime/tests/verify_expanded_motion.py)）。

## 命中和骑乘积蓄

**能眩晕却按斩肉质扣血**时，同时检查命中 `+64` 的部位标记、`+86` 的基础眩晕和 GU `16DC6C` 收到的两个权重。用斩 20 打 60 与斩 60 打 20 两组肉质分别测伤害和弱点特效。若只在队友或切招后出错，核对提交时的风格、刀身槽、命中编号及独立判定的归属。见[原表对照](../tools/mhfz-weapon-port/README.md#武器的斩打权重)和[肉质回放](../plugins/mhgu-sdk-runtime/tests/verify_strike_hitzones.py)。

挥空正常而打中后节奏不同，沿 GU `16DB68` 检查攻击者的全停与减速计时器，并对照该刀身或独立判定的 FZ SDT 第 29 字节。来源为 FZ 的 1 刻应对应 2 个 GU 时钟单位，零停顿光波或追击应继续以原速完成动作。[双剑空舞和拔刀回放](../plugins/mhgu-sdk-runtime/tests/verify_draw_attacks.py)

- **选对模板，写回却未执行。** 跟到虚表调用点核对参数。双剑 `11BAD38` 是 `2B76CC` 调用的命中调整虚函数，实参为猎人、接触对象、HDP 行指针和标志。此前把第三个实参当作攻击类别比较，导致处理提前返回。另一个武器修正的虚表入口参数不同，应逐个确认。
- **拔刀斩延迟或命中阶段不对。** 区分事件到达帧、模板自带的延迟以及本次有效区间。事件触发后只传入剩余延迟，跨帧时扣掉已经过去的有效时间。大剑后退、横扫或蓄力接出的攻击应按当前片段与招式选择行。
- **拔刀攻击吃不到拔刀术。** 从拔刀起手追到释放动作和命中构造。大剑与斩斧的拔刀蓄力通过 GU `2AB670` 为本次释放保留拔刀标记，普通切招会清掉该标记。命中构造须启用会心计算。拔刀术【力】还要求 HDP 第 34 字节为负的条件眩晕值，具体数值按 GU 对应武器的命中模板核对。回放时分别核对拔刀、持刀与后续连段，并单独验证会心和眩晕。见[大剑回放](../plugins/great-sword-extreme/tests/verify_style.py)及[双剑、片手、斩斧和铳枪回放](../plugins/mhgu-sdk-runtime/tests/verify_draw_attacks.py)。
- **加成未消费、同一招多次扣斩味、精准防御数值偏差。** 兽魂附身在首个有效大剑命中构造时进入原生修正，起手或空阶段保留。多段独立判定逐段声明斩味策略。精准防御按碰撞确认、受击反应、斩味和无敌计时分别对照，避免从看见回正动作推断所有伤害处理。见[大剑原生修正](../plugins/mhgu-sdk-runtime/src/weapon/style/routes.rs)、[防御接入](../plugins/mhgu-sdk-runtime/src/weapon/style/guard.rs)和[大剑命中数据](../plugins/great-sword-extreme/src/combat.rs)。
- **精准防御有动作却挡不住攻击。** 分开检查 GP 窗口、来袭角、GU 命中标记和防御强化资格。注册器使用风格声明的半角补判时仍遵守 GU 的攻击排除规则。对需要防御强化的攻击，分别用有技能和无技能的装备验证。见[防御接入](../plugins/mhgu-sdk-runtime/src/weapon/style/guard.rs)。

## 声音和渲染

移植武器的镜头有反馈、手柄感觉不到时，用明确含手柄事件的招式复现，例如极之型大剑蓄力纵斩空挥。核对武器的 `feedback.vib`、游戏震动开关及本地猎人归属，再检查 `sVibration` 更新后左右播放器是否仍在播放。只观察 `VibrationPlayer::Play` 会漏掉下一帧两侧都被清掉的情况。[震动回放](../plugins/mhgu-sdk-runtime/tests/weapon_feedback.py)

有粒子提交却看不到主光，或主光与刀刃分离时，核对可见网格实际受哪个关节驱动、挂点是否已转换到该关节的局部坐标，以及光效网格的轴心和范围。铳枪将 FZ 的主光和光晕挂点映射到 GU 当前型号的刃轴，再通过逆绑定矩阵挂到 GU `455EB8` 选定的枪管关节。FZ `8171A364` 保持枪刃轴向，只绕该轴转动主光平面。回放固定武器根节点，单独改变枪管与相机，检查实际绘制坐标和朝向，并与 Vita ELF 对照缩放和颜色曲线。点火音也需检查状态和特效回调。铳枪的生效音由 FZ `81FC9E0A` 发出，补接后在 GU 回放中检查成品音库的请求是否在生效时入队。

| 现象 | 已有案例与排查方法 |
| --- | --- |
| 空挥无声，或只有最后一段蓄力有声 | 先核对合成包的 SRQR/SBKR/ADPCM 是否和 NRO 一起安装，再查片段编号、事件标记、跨帧和循环触发。各蓄力阶段的事件单独检查。挥刀声应在空挥时可触发，命中和弹刀声由 GU 处理。 |
| 长音已入队，下一次脚步或挥击就停了 | 从 `0x4EEAA4` 追到 `0xBF3070`。按[请求表](reference/sound-requests.md#gu-请求与声部)核对新请求的匹配模式、三键、优先级和平级策略、上限。另查音区重播保护和停声命令。炎角龙主吼 49 和脚步 1 应在同一组共享 22 个名额，89 与 49 共用录音但分组不同。运行[原生回放](reference/sound-requests.md#验证)后在客户端复核[实际采样数](../plugins/em007_11-varusaburosu/docs/research.md#开场与重燃)。 |
| 爆速斧动作和声音错位、开盖音高异常或半途被打断后仍有持续音 | 核对 NRO 的 `sounds.rs` 和 ARC 来自同一批构建。武器 0 为空操作，公共 0 是停声，开合由公共 2、3 的请求变调控制。核对换片起始帧、同帧顺序和声音所有者。见[爆速斧音频回放](../plugins/accel-axe/docs/implementation.md#音频)。 |
| 动作有音轨但部分音效无声 | 对每条可播放音轨核对成品 SRQR 请求、SBKR 音区和波形增益，并解码 ADPCM 检查有效信号。铳枪参考音库的 20、28 缺音区，3、12、13 有音区却指向仅 91 个采样的近静音波形。也要分别回放每个发射方向和动作阶段。全弹由原版状态函数提交声音，GU w09 炮弹的 FUP 音轨为空。见[铳枪离线回放](../plugins/gunlance-extreme/tests/verify_port.py)。 |
| 地面烟尘或水花在场景交界处有硬边，穿过地面时突然被切掉 | 核对安装的 EFL 是否带 `FZF` 标记及正深度淡化阈值、模型路径位于 `effect/frontier_<tag>/` 且风格注册器已加载；主通道检查 `tDepthMap`、`CBMaterial+28` 与 `DSZTest`，无深度图时检查回退绘制。参数定义见[粒子转换与换模验证](../tools/mhfz-resource/README.md#粒子转换与换模验证)与[片手粒子回放](../plugins/sword-shield-extreme/tests/verify_particles.py)。 |
| 粒子过亮、过淡或透明度失效 | 依次核对贴图/顶点色、MRL 技法（`CBPrimEflEmu`）、FMOD 光照/固定白色染色开关、混合状态、双采样回退与叠层次数。编码规则见[粒子转换与换模验证](../tools/mhfz-resource/README.md#粒子转换与换模验证)与[大剑材质检查](../plugins/great-sword-extreme/tests/verify_native_material.py)。 |
| 远景电罩泛白或遮掉背景 | 对照同一姿势的近远景，先查模型 35、36、37 的无雾标志及深度写入，再查减法层和透明贴图。运行[极吼绘制回放](../plugins/em057_11-howling-zinogre/tests/verify_thunderbugs.py)检查提交状态。实机另查地面交界、远景颜色、细纹闪烁及后续场景雾的恢复。 |
| 粒子有资源却缺少闪光、换模停在首帧或交界帧过亮 | 对照源父组的全部控制器、子编号、挂点和寿命，验证跨帧发射与回收。换模时核对整数键的倍率、GU 第一次绘制的年龄和上一层的最后一帧，运行[逐帧回放](../tools/tests/verify_frontier_mesh_tracks.py)。 |
| 极吼出场后背光持续露出三角尖角 | 先查[本体绘制组 14](../plugins/em057_11-howling-zinogre/docs/presentation.md#常驻背光)。材质 36 即使用了 `BSAddAlpha`，仍须读取贴图 09 的 Alpha。用[成品检查与部位回放](../plugins/em057_11-howling-zinogre/docs/validation.md#常驻背光)分别核对着色器和材质动画。 |
| 蓄力边缘发黑或图块可见 | 检查源层的混合方式、透明遮罩、图集 UV 及 mipmap 的跨图块采样。先分清该层的压暗用途、遮罩轮廓和颜色通道。遮罩修正按粒子层处理，辉烈剑及上挑雾气各自核对。 |
| 某些区发动特效后整屏亮、蓝或地形不可见 | 对照发生前后的模型粒子绘制状态，特别是后续地图雾需要的绑定。注册器在已注册的模型粒子绘制期间保存并恢复 GU 绘制状态。若换区才出现，记录地图区域并检查后续绘制包。见[粒子绘制钩子](../plugins/mhgu-sdk-runtime/src/weapon/style/effect.rs)。 |
| 刀光反向、拖在原地或与挥刀错帧 | 从源片段的当前帧和下一帧确认是否触发，检查 GU 的混合、回绕和动作变速。定位 FZ 节点、映射后的 GU 节点及发射模式，区分挂点更新和一次性世界坐标取样。复验至少两种猎人朝向。双剑左右刀光分别核对路由和关节，独立光波核对粒子与碰撞的生成位置。见[动作特效游标](../crates/mhfz-sdk/src/effects.rs)及[武器风格移植流程](porting/weapons.md)。 |

## 联机

| 现象 | 已有案例与排查方法 |
| --- | --- |
| 队友的极之型私有动作没有回放 | 先查武器插件是否报 `remote action playback unavailable`。再从[联机派发入口](../plugins/mhgu-sdk-runtime/src/weapon/style/multiplayer.rs)核对队员是否仍在 GU 任务名册、装备武器是否匹配，以及该武器是否只有一个对应的回放绑定。 |
| 队友的冲刺收刀偶尔显示为普通收刀 | 核对双方的注册器与武器 NRO 版本，以及 `1:2` 动作包是否带收刀标记。旧版依赖接收端的上一动作。用[收刀联机回放](../plugins/mhgu-sdk-runtime/tests/verify_sheathe_multiplayer.py)分别跳过冲刺和刹停，检查选片、末帧收尾及队员之间的隔离。 |
| 队友动作正常，片手却少真空波或铳枪少打炮弹 | 核对收发两端的注册器、该武器 NRO 和资源版本。片手查动作包里的风格标记、狩技等级与发波帧。铳枪查动作起手弹数、爆龙轰炮与极龙灭炮包里的追加装填数，以及跨帧时各发炮击是否按帧创建接触。若特效正常但伤害不对，再查形状、猎人槽和 GU 结算。见[片手与铳枪联机回放](../plugins/mhgu-sdk-runtime/tests/verify_sns_gl_multiplayer.py)。 |

复现时记录双方模组版本及 NRO 哈希、武器模型、地图区域、房主与受影响的队员、当前动作组和槽，以及触发前后的输入。修复后按[文档同步流程](development.md#文档同步)补充对应的原版调用点、动作行号、资源组槽或回放断言，并标明实机观察到哪一步。

## Recomp 帧时间

记录整合包版本、Recomp 版本、帧率上限、渲染分辨率及复现动作。启动时设置 `MHGU_FPS=1`，日志会输出帧时间的 p50、p95、p99 和最大值。区分首次读图或特效的单次尖峰、整屏持续掉帧，以及只暂停猎人动作的命中或格挡停顿。

GU 的 `5CEB4` 读取怪物管理器从 `+28` 开始的 10 个槽，`5D410` 和 `5D4FC` 在任务中登记和移除实例。SDK 直接读取原生槽表，磁缚积蓄和特效共用当前碰撞回调的活体名单。离线回放核对新增和移除槽位、逐槽 getter 调用降为零，以及两处共用一次 `7E11C` 活体资格检查。实际帧时间仍需在反馈场景测量。[战斗回放](../plugins/magnet-spike/tests/verify_battle.py)

风格注册在 `forge_onInit` 执行，SDK 后加载时会在初始化结束前处理等待队列。碰撞、联机观察和粒子释放按绑定时收集的订阅名单派发。回放在增加 32 个无回调风格前后分别统计三个入口执行的 SDK 指令数，并检查回调顺序和重新绑定。[注册回放](../plugins/mhgu-sdk-runtime/tests/verify_weapon_styles.py)
