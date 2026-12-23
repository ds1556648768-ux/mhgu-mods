# MHGU `rEnemyCmd`（`"EMC\0"`）Opcode 目录

本文记录 MHGU Switch 1.4 `research/mhgu/main.elf` 中 `rEnemyCmd`（`*_cmdtbl`）脚本字节码的完整 opcode 定义、指令长度编码规则、RomFS 出现频次与 GU 解释器的执行语义。

Frontier 移植所需的 Vita 操作码、极吼雷狼龙样本和 GU 对照见 [MHF-Z 怪物行为指令目录](mhfz-monster-opcode-catalog.md)。

## 1. 字节码结构与长度表

- **文件头**：`EMC\0`，包含 21 张脚本表头（`tbl0..tbl20`）。其中 `tbl0` 为思考主表，`tbl1` 为子宏表。
- **指令长度表**：`byte_1732C8C[0x00..=0xA6]`（共 167 个 opcode），由 `sub_50C64` / `sub_50CE0` 解码，主解释器为 `sub_82F80`（跳转表位于 `0x837ac`），通用多分支求值器为 `sub_8E144`。
  - **定长指令（`desc & 0x80 == 0`）**：总字节数为 `1 + desc`。
  - **块结构指令（`desc & 0x80 != 0`）**：第二个字节为子操作码：
    - `0x00`（块开始）：总字节数 `1 + ((desc + 1) & 0x0F)`
    - `0x01`（分支 case）：总字节数按 `desc & 0xF0` 取值：`0x90 -> 4B`，`0xA0 -> 5B`，`0xB0 -> 6B`，其余 `3B`
    - `0x02`（else） / `0xFF`（块结束）：总字节数 `2B`
  - **`0xFF`**：脚本结束标记（`1B`）。

EM 和 EMCASM 都可无损读写 GU 的 21 张表。EM 用状态、函数和事件组织脚本，保留缺少专用语法的原生指令及其操作数。EMCASM 按磁盘顺序列出指令及目录。[三层语法与往返命令](../../crates/mhgu-monster-dsl/README.md#原版怪物的无损导出与装回)

## 2. 全量 Opcode 列表（`0x00..=0xA6`, `0xFF`）

> 频次列统计自 RomFS `nativeNX/arc/enemy/*.arc` 中全部 `*_cmdtbl` 的 `tbl0`（其中块结构指令仅统计 `sub == 0x00` 起始次数）。

| Opcode | 编码格式 | `tbl0` 频次 | 语义与原生依据 |
| --- | --- | ---: | --- |
| `0x00` (0) | FIXED(3B) | 8881 | 执行动作 `ActionId(group, slot)`（`FIXED(2)` -> `00 g s`） |
| `0x01` (1) | FIXED(5B) | 1190 | `self.select_target(slot, filter, mode, arg)`。862CC 以首字节选择目标槽。校验路径对 filter 0 至 4 分别接受玩家或随从、玩家、随从、怪物、以上任一类型。其余路径把同一组实参传给 C6E14。 |
| `0x02` (2) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 19326 | 加权随机分支 `random`（`sub_8E144(mode=1)`，子分支 `02 01 weight`） |
| `0x03` (3) | FIXED(3B) | 135 | 空操作 NOP（Switch 1.4 跳转至 `0x8470c` 直接推进游标） |
| `0x04` (4) | FIXED(2B) | 0 | 内联写脚本局部字节 `*[sp+0x100] = a2[0]`（`0x83dd4` -> `0x84b30`） |
| `0x05` (5) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 4 | `area_transfer { ... }`。8654C 在块首为有效目的区配置换区目标，在块尾按需转换坐标并刷新状态。 |
| `0x06` (6) | FIXED(3B) | 9 | 空操作 NOP（Switch 1.4 跳转至 `0x8470c` 直接推进游标） |
| `0x07` (7) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 104 | `self.area`。83DE0 经栈槽 +BC 间接读 actor+0x1054，以模式 0 比较。 |
| `0x08` (8) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 78 | `self.behavior_mode`。83E10 读取 status+0x5CDC；BA8E0 的状态设置路径同时写入模式和子模式，并重置同一状态的计时。 |
| `0x09` (9) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 23 | `self.behavior_submode`。83E48 读取 status+0x5CDD，与 08 的模式成对更新。 |
| `0x0A` (10) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 157 | `self.phase`，当前怪物阶段（`0x8472c`：读 `status+704` (`0x2c0`) 经 `sub_8E144(mode=0)` 匹配） |
| `0x0B` (11) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 3093 | `self.distance_band(slot)`。8E144 模式 4 计算三维距离，71164 定位四个浮点阈值。case 字节索引阈值并进行 ≤ 比较；地图字段为 100 时取第 2 行，其余取第 0 行。 |
| `0x0C` (12) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 666 | 移动/空间姿态模式判断（`status+442` -> `self.move_mode == MoveMode::{Ground,Air,Float,Hover,Submerged,Wall,Ceiling}`） |
| `0x0D` (13) | FIXED(1B) | 26 | 待机/状态切表命令（`sub_8282C(1)`：清 `actor+5128` bit8，按 `actor+30092`、`status+1436/1444`、`actor+29664==16`、`status+1285==3` 切换 `actor+29436/29432`） |
| `0x0E` (14) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 23 | 区域记录存在性检查（`sub_86668`：查 `sub_492D0`/`sub_492A8`，非空时进入 `then`） |
| `0x0F` (15) | FIXED(4B) | 0 | 追踪/接近目标点移动命令（`sub_86728`：写 `status+23755=a2[0]` 与到达半径 `status+566/568=100*a2[1]`，调 `sub_B6200`/`sub_B6A4C`/`sub_C6E14(10)`/`sub_C46C8`） |
| `0x10` (16) | FIXED(1B) | 0 | 子脚本/块结束控制（`0x83bac`：置 `*[sp+0x188]` bit11，按 `actor+29436` (0..20) 分派并在 `[sp+0x178]==1` 时清零 `status+874`） |
| `0x11` (17) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 328 | 检查目标槽 `slot` 是否有效（`sub_86808`: `status[564 + slot] != 0xFF` -> `self.has_target_slot(slot)`） |
| `0x12` (18) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | 区域记录字段 `+14` 条件分支（`sub_868AC`：查 `sub_492D0`/`sub_492A8` 取 `*(u8*)(v6+14)` 经 `sub_8E144(mode=2)` 求值） |
| `0x13` (19) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 14 | 区域子状态计数/阈值分支（`sub_86970`：按 `a2[1]` 读或对照 `v6+73/75` 更新 `status+23781..23783`，经 `sub_8E144(mode=2/3)` 求值） |
| `0x14` (20) | FIXED(2B) | 131690 | 调用 `tbl1[N]` 并保存续行，EM 调用写作 `name();`，编号 N 由函数声明分配。 |
| `0x15` (21) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | 区域记录字段 `+15` 条件分支（`sub_86AC0`：查 `sub_492D0`/`sub_492A8` 取 `*(u8*)(v6+15)` 经 `sub_8E144(mode=0)` 匹配） |
| `0x16` (22) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 101 | 3D 目标距离阈值（`sub_8E144(mode=5)`: `dist3d <= 100 * thresh` -> `self.target_distance_3d(slot) <= N`） |
| `0x17` (23) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 18 | `sub_8E144` 原生多分支条件块（`0x83fa4`：`sub==0` 设模式后调 `sub_8E144(op=23)`） |
| `0x18` (24) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 0 | 原生多分支条件块（`0x83fcc`：`sub==0` 跳 `0x85708` 求值，其余调 `sub_8E144(op=24, mode=0)`） |
| `0x19` (25) | FIXED(1B) | 32 | `self.run_area_movement`。按区域记录执行默认移动/行为（`sub_86B78`：查 `sub_492D0`/`sub_492A8` 依 `+15` (`0/1/2->1/2/3`) 与 `+16` 调 `sub_C6E14`/`sub_C46C8`） |
| `0x1A` (26) | FIXED(2B) | 0 | `self.save_position`。位置/状态写入命令（`0x84844`：`a2[0]==0` 传 `status+64` 跳 `0x85a30`，`1` 跳 `0x85a24`） |
| `0x1B` (27) | FIXED(7B) | 124 | 配置目标槽边界并选定目标（`0x84870`：写 `status+566+slot` 与半径 `status+568+4*slot=100*pc[5]`，调 `sub_862CC` 并清 `[sp+0x154]`） |
| `0x1C` (28) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 1263 | 疲劳状态判断（`sub_86C34` -> `sub_81744`: `self.fatigued()` / `!self.fatigued()`） |
| `0x1D` (29) | BLOCK(`0x82`, start=4B, case=3B, else/end=2B) | 130 | 目标水平夹角阈值（`sub_86CCC` -> `self.target_angle_test(slot, arg)`） |
| `0x1E` (30) | FIXED(2B) | 23 | 写入 `status+592` (`0x250`) 参数字（`0x84928`：基于 `a2[0]` 与 `100` 计算写入） |
| `0x1F` (31) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 1 | Actor 浮点字段 `actor+29704` 非正检查（`sub_86E48`：`*(f32*)(actor+29704) <= 0.0` 时进入 `then`） |
| `0x20` (32) | FIXED(2B) | 4437 | EMCASM 写作 `op_20 N`。主表中 `run state[N];` 经 8572C 保存当前状态和续行，再由 85794 设置主表槽。宏或事件中 `advance N;` 经 84024 写回 pc+2。 |
| `0x21` (33) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | Status 浮点字段 `status+1436/1444` 正值检查（`sub_86EE8`：`status+1436 > 0 \|\| status+1444 > 0` 时进入 `then`） |
| `0x22` (34) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 13 | `86FA8` 先用 `8E144(mode=13)` 按 actor+29687 匹配区域标签。该字节为 FF 且未命中时，用本轮随机值对分支数取模，按序号分派（`mode=12`）。 |
| `0x23` (35) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | Status 字节条件分支（`0x8404c`：`sub==0` 读 `status` 字节偏移经 `sub_8E144(mode=0, op=35)` 匹配） |
| `0x24` (36) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 1127 | 怒态判断（`sub_87068` -> `sub_816F0`: `self.enraged()` / `!self.enraged()`） |
| `0x25` (37) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 30 | 区域记录字段 `+20` 与当前区一致检查（`sub_87100`：`v6 != 0 && *(u8*)(v6+20) == actor+4180` 进入 `then`） |
| `0x26` (38) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 16 | 区域记录字段 `+9` 条件分支（`sub_871D4`：查 `sub_492D0`/`sub_492A8` 取 `*(u8*)(v6+9)` 经 `sub_8E144(mode=0)` 匹配） |
| `0x27` (39) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 52 | 区域记录字段 `+23` 有效检查（`sub_8728C`：`v6 != 0 && *(u8*)(v6+23) != 255` 进入 `then`） |
| `0x28` (40) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | 状态标志位检查（`sub_87354`：`(*(u8*)(status+424) & 8) != 0` 进入 `then`） |
| `0x29` (41) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 53 | 任务地图 ID 判断（`0x84084` -> `sub_8E144(mode=0)`: 读 `status+23734` -> `quest.map == val`） |
| `0x2A` (42) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 74 | `self.stage`。857DC 调虚表槽 39。8E144 的模式 17 经 49224 作相等比较。 |
| `0x2B` (43) | FIXED(2B) | 0 | `self.sync_position`。同步坐标至 `status+0..8`（`sub_873F0`：`*a2==255` 且距离 > `500.0` 时经 `vtable[39]`/`sub_69E6F0` 更新 `status+64..72` 再拷贝至 `status+0..8`） |
| `0x2C` (44) | FIXED(4B) | 0 | `self.set_rotation`。设置朝向/角度三元组 `status+80/84/88`（`0x84a18`：写入 `pc[1..3] << 8`） |
| `0x2D` (45) | FIXED(2B) | 0 | 空操作 NOP（Switch 1.4 跳转至 `0x8470c`） |
| `0x2E` (46) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 26 | 目标左右方位符号位检查（`sub_87520`：`atan2f` 计算目标槽 `a2[1]` 相对 `status+84` 夹角，bit15 为 0 进入 `then`） |
| `0x2F` (47) | FIXED(2B) | 6 | 结束当前 EMC 解释循环并置位退出标志（`0x840fc`：`[sp+0x178]==1` 时重置状态后置 `*[sp+0x174]=1` 与 `[sp+0x1ff]=1`） |
| `0x30` (48) | FIXED(1B) | 0 | `self.init_movement_distance`。移动/距离与阈值参数初始化（`sub_82CD4`：按 `status+927` 查 `sub_711E8` 传 `sub_BD494`/`sub_BD184`，达 `sub_71078` 阈值调 `sub_BCC04(600)`） |
| `0x31` (49) | BLOCK(`0x82`, start=4B, case=3B, else/end=2B) | 56 | `repeat MODE N { ... }`。84284 保存模式、参数和循环体起点。子码 FF 按模式回跳，0 直接回跳，1 对次数做字节减一，2 在 85DFC 增加 status+0x5CCB 后比较。子码 3 是 `break;`，85A84 禁用当前循环并扫描到块尾。 |
| `0x32` (50) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 24 | 区域子边界碰撞检查（`sub_87604`：`sub_49400(v5, *(u8*)(v5+72), status+64) != 0` 进入 `then`） |
| `0x33` (51) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 0 | 目标俯仰角分支（`sub_876F4` -> `sub_8E144(mode=8)`：按目标槽 `a2[1]` 与自身 Y 差计算 `atan2f` 角度字节求值） |
| `0x34` (52) | BLOCK(`0x82`, start=4B, case=3B, else/end=2B) | 6 | Actor 计时器分:秒阈值检查（`sub_877D4`：`*(f32*)(actor+29700) >= 3600*a2[1] + 60*a2[2]` 进入 `then`） |
| `0x35` (53) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 17 | 濒死/低体力状态检查（`sub_87898` -> `sub_817A4`：`sub_817A4(actor) != 0` 进入 `then`） |
| `0x36` (54) | FIXED(3B) | 145 | 空操作 NOP（Switch 1.4 跳转至 `0x8470c`） |
| `0x37` (55) | FIXED(1B) | 0 | 内联清零局部状态字 `*[sp+0x104] = 0`（`0x842dc`） |
| `0x38` (56) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 1 | Actor 浮点计时器比较检查（`sub_87930`：`*(f32*)(actor+29700) >= *(f32*)(actor+29708)` 进入 `then`） |
| `0x39` (57) | FIXED(1B) | 926 | 空操作 NOP（Switch 1.4 跳转至 `0x8470c`） |
| `0x3A` (58) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 45 | `self.terrain_route_check`。地形/碰撞状态检查（`sub_879DC`：`sub_BF858 == 53` 跳过，否则写 `actor+29436=10` 并调 `sub_48CBA4`/`sub_C6E14`/`sub_C46C8`） |
| `0x3B` (59) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | 无条件跳过 `then` 块（`0x84ad4`：直接调 `sub_50C64`/`sub_8E044(59,0)`/`sub_50CE0`） |
| `0x3C` (60) | FIXED(2B) | 0 | `script.state_parameter = value;`。835F4 计算 actor+0x7304 并把地址保存在栈槽 +15C。84B28 取出该指针并把立即数写入怪物实例。 |
| `0x3D` (61) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | `script.state_parameter`。84B54 通过与 3C 相同的指针读一个字节，交给 8E144 模式 0 比较。 |
| `0x3E` (62) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 15 | 区域记录字段 `+12` 条件分支（`sub_87B44`：查 `sub_492D0`/`sub_492A8` 取 `+12` 经 `sub_8E144(mode=0)` 匹配） |
| `0x3F` (63) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 91 | `self.has_area_change_request()`。87BFC 测试 actor+29683。B75B0 同时登记请求、类型与目的区；B75CC 等路径选定目的区时置位。 |
| `0x40` (64) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 2 | `self.area_route_type`。84B88 经栈槽 +144 读 actor+47698，进入换区路线时从换区请求类型 actor+29685 复制。 |
| `0x41` (65) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 19 | 部位/状态检查（`sub_87C94`：`sub_A1FC8(actor,32)==1` 或 `*(u16*)(status+1288) > 10*a2[1] && !sub_816D0` 进入 `then`） |
| `0x42` (66) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | 状态标志检查（`sub_87D68`：`sub_81FB0(actor) != 0` 进入 `then`） |
| `0x43` (67) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 37 | 环境/陷阱状态检查（`sub_87E00`：`sub_C79E0(actor) != 0 \|\| sub_C7C94(actor) != 0` 进入 `then`） |
| `0x44` (68) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 7 | 内联条件分支（`0x84bd0`：`sub==0` 跳 `0x85878` 求值，其余调 `sub_8E144(mode=0)`） |
| `0x45` (69) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | 区域记录字段 `+13` 条件分支（`sub_87EA8`：查 `sub_492D0`/`sub_492A8` 取 `+13` 经 `sub_8E144(mode=2)` 求值） |
| `0x46` (70) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | 空操作 NOP（Switch 1.4 跳转至 `0x8470c`） |
| `0x47` (71) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | 战斗/警戒模式判断（`0x84338`：读 `*(u8*)(status+442)` 经 `sub_8E144(mode=0)` 匹配，与 `0x0C` 同源） |
| `0x48` (72) | FIXED(1B) | 1028 | `self.check_current_target` 置位栈变量 `*[sp, #0x154] = 1`（`0x84c10`，供 `0x01`/`0x1B` 目标选择使用） |
| `0x49` (73) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 2 | `self.next_area`。84C24 经栈槽 +98 读 actor+29688，8F004 按目的区和当前区域计算下一站。 |
| `0x4A` (74) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 25 | `random saved_roll`。85898 取 actor+0x7414 的半字，取模 100，送 8E144 的模式 1 按累计权重比较。 |
| `0x4B` (75) | BLOCK(`0x83`, start=5B, case=3B, else/end=2B) | 1288 | 目标状态/属性复合检查（`sub_87F6C`：按 `a2[2]` 分派，校验 `status+564+slot != 255`、调 `sub_979CC` 与读 `actor+4197` 等） |
| `0x4C` (76) | BLOCK(`0x82`, start=4B, case=3B, else/end=2B) | 2 | 自身与目标/坐标点间射线遮挡检测（`sub_88938`：按 `a2[1]` 取坐标叠加高度偏移调 `sub_49CC4 != 1` 进入 `then`） |
| `0x4D` (77) | FIXED(2B) | 108 | 空操作 NOP（Switch 1.4 跳转至 `0x8470c`） |
| `0x4E` (78) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 210 | 动作/状态前置标志检查（`sub_88B00`：`*(u32*)(actor+29656) != 0 \|\| *(i8*)(actor+29651) < 0` 进入 `then`） |
| `0x4F` (79) | FIXED(1B) | 0 | `self.run_species_callback`。调用怪物虚表 `vtable[256]`（`+0x400`）无参虚函数（`0x84c94`） |
| `0x50` (80) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | 原生状态检查（`sub_88BA8`：`sub_C0DD4(actor) != 0` 进入 `then`） |
| `0x51` (81) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 5 | 读取栈变量 `*[sp, #0xac]` 经 `sub_8E144(mode=0)` 多分支匹配（`0x843b4`） |
| `0x52` (82) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | 读取栈指针 `*[sp, #0x120]` 指向字节（空跳 `0x85ad4`）经 `sub_8E144(mode=0)` 匹配（`0x84cb0`） |
| `0x53` (83) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | 状态标志检查（`sub_88C40`：`sub_81FC8(actor) != 0` 进入 `then`） |
| `0x54` (84) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 81 | `self.has_cross_area_route()`。88CD8 检查 actor+29684 是否非零。8F004 在目的区与下一站均有效且下一站不同于当前区时置位；进入路线时若没有有效的跨区目标则清零。 |
| `0x55` (85) | FIXED(2B) | 0 | 写目标槽 0 字段 `*(u8*)(status+564) = cmd[1]`（`0x843fc`） |
| `0x56` (86) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | `self.destination_area`。84D04 经栈槽 +A0 读 actor+29689。8F004 从换区请求拷入目的区，actor+29688 另存下一站。 |
| `0x57` (87) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 441 | `self.distance_band_xz(slot)`。84D34 选择 8E144 模式 14，取怪物距离表第 0 行及目标槽水平距离。 |
| `0x58` (88) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 157 | 2D XZ 平面距离阈值（`sub_8E144(mode=15)`: `dist2d <= 100 * thresh` -> `self.target_distance_xz(slot) <= N`） |
| `0x59` (89) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 5 | 同区玩家全局状态检查（`sub_88D70`：遍历同区 4 名玩家 `sub_274CE4`，存在 `vtable[377]`/`+1508` 非零者进入 `then`） |
| `0x5A` (90) | FIXED(3B) | 269 | `self.script_vars[index] = value;`。84430 写 actor+0x7305+index。 |
| `0x5B` (91) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 27 | `self.script_vars[index]`。84450 读与 5A 相同的怪物实例字节，供 `if` 比较或 `match` 分支使用。 |
| `0x5C` (92) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | 内联 `sub_8E144` 多分支条件块（`0x84d84`：`sub==0` 设模式后调 `sub_8E144(op=92)`） |
| `0x5D` (93) | FIXED(1B) | 0 | 84488 经栈上的指针写 actor+0x733F = 1。 |
| `0x5E` (94) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 1 | `self.at_next_area()`。88F50 比较 actor+29688 的下一站与 actor+4180 的当前区域。最终目的区保存在相邻的 actor+29689。 |
| `0x5F` (95) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 34 | `self.health_ratio() <= 40%` 中阈值 40 对应字节 0x28。858DC 用 status+880 除以 +884，乘 100 后向零取整。8E144 模式 2 匹配 ≤ 阈值，阈值以百分数直接编码。 |
| `0x60` (96) | FIXED(2B) | 0 | `script.repeat_counter = value;`。84DD4 写 status+0x5CCB，31 的模式 2 在循环尾递增并比较该计数。 |
| `0x61` (97) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 87 | 行为标志 `actor+29680` 检查（`sub_88FF0`：`*(u8*)(actor+29680) != 0` 进入 `then`） |
| `0x62` (98) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 0 | 空操作 NOP（Switch 1.4 跳转至 `0x8470c`） |
| `0x63` (99) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 5 | 读 `*(u8*)(status + r1)` 经 `sub_8E144(mode=0)` 多分支匹配（`0x84e0c`） |
| `0x64` (100) | FIXED(2B) | 539 | `script.local_value = value;`。84E44 把一个字节的立即数写入栈临时值 +14C，供 65 读取。 |
| `0x65` (101) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 530 | `script.local_value`。84E58 读取由 64 写入的栈临时值 +14C，取低字节后以模式 0 比较。 |
| `0x66` (102) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 1 | 状态标志 `status+23756` 检查（`sub_89088`：`*(u8*)(status+23756) != 0` 进入 `then`） |
| `0x67` (103) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 4 | 区域/状态检查（`sub_89128`：`sub_BFE08(actor,0,0,1) != 0 \|\| sub_BFF48(actor,0,0,0,1,0) != 0` 进入 `then`） |
| `0x68` (104) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 86 | 状态标志检查（`sub_89208`：`sub_82020(actor, 1) != 0` 即 `status+1319` bit0 非零进入 `then`） |
| `0x69` (105) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 10 | 无条件跳过 `then` 块的条件分支（`sub_892A4`：`*a2==0` 恒跳过 `then`，`*a2==2` 跳块尾） |
| `0x6A` (106) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 482 | 任务字段阈值判断。84ED4 调 49938，85918 传值给 8E144 的模式 26，匹配 `quest.emc_value() >= r`。3A8D68 读取任务数据 +15，返回 0、1、3 或 5 |
| `0x6B` (107) | FIXED(1B) | 11 | `self.reset_phase()` 重置阶段及关联状态（`0x84ef8`：清零 `status+588..=591` 并调 `sub_BCB9C(actor, 0)` 置 `status+704/708 = 0`） |
| `0x6C` (108) | BLOCK(`0x83`, start=5B, case=3B, else/end=2B) | 8 | 目标朝向角扇区检查（`sub_8932C`：目标槽 `a2[1]` 相对 `status+84`/`sub_C21C8` 朝向夹角在 `[a2[2]<<8, a2[3]<<8]` 进入 `then`） |
| `0x6D` (109) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 405 | `self.target_kind(slot)`。84F34 读 status+560+slot。87F6C 的目标分派中，1 为玩家，2 通过 C2F88 查 sOtomo，3 通过 C7F5C 查怪物管理器。 |
| `0x6E` (110) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 5 | `script.previous_function`。84F84 读取 actor+0x73B2。856E4 在进入宏时把 +0x73B0 中的宏号复制到该字段，再保存新的宏号。 |
| `0x6F` (111) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 1073 | `self.query(selector)`。844FC 读取第 3 字节，84504 调 81FF8，保留 r1 传入怪物虚表槽 133。uEm001_00 的 CF4740 和 uEm011_00 的 D71044 对选择号 2 有不同实现。 |
| `0x70` (112) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 3 | 自身与目标 Y 轴高度比较（`sub_894A8`：`*(f32*)(status+68) > *(f32*)(status+16*a2[1]+468)` 进入 `then`） |
| `0x71` (113) | BLOCK(`0x82`, start=4B, case=3B, else/end=2B) | 0 | 地形/视线探测条件分支（`sub_89554`：调 `sub_49C68` 检测 `status+64` 与 `status+464+16*slot` 间地形碰撞并按 `a2[2]` 标志过滤） |
| `0x72` (114) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 55 | 怪物状态条件分支（`sub_89794`：调 `sub_B71F8(actor, a2[1]) != 0` 进入 `then`） |
| `0x73` (115) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 150 | 目标 Y 轴高度差阈值（`sub_8E144(mode=19)` -> `self.target_height_difference(slot) <= N`） |
| `0x74` (116) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 118 | 85944 将目标槽交给 8E144 模式 20，比较目标位置向下探测结果与自身地面高度之差的绝对值，阈值为 100 × case 字节。 |
| `0x75` (117) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 32 | Actor 标志位掩码检查（`sub_89830`: `actor+4200` -> `self.actor_flag_mask(mask)`） |
| `0x76` (118) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 17 | `self.status_flag_mask(mask)`。898CC 检查 status+2392 与单字节操作数的按位与结果是否非零。 |
| `0x77` (119) | BLOCK(`0x82`, start=4B, case=3B, else/end=2B) | 524 | `self.distance_band_3d_profile(slot, profile)`。85958 将第二操作数交给 8E144 模式 21，71164 按 profile 取四项距离表，首操作数选择目标槽。 |
| `0x78` (120) | BLOCK(`0x82`, start=4B, case=3B, else/end=2B) | 16 | `self.distance_band_xz_profile(slot, profile)`。8596C 使用模式 22，与 77 共用距离表，按 XZ 平面距离匹配。 |
| `0x79` (121) | BLOCK(`0x90`, start=2B, case=4B, else/end=2B) | 192 | 位掩码多分支条件块（`0x85084` / `0x85980`：`sub_b72a8` + `sub_8E144(mode=11)` 位掩码匹配） |
| `0x7A` (122) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 0 | 原生多分支条件块（`0x850ac`：`sub==0` 经 `0x859a0` 求值后交由 `sub_8E144(op=122)` 匹配） |
| `0x7B` (123) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | 目标槽 1 状态校验分支（`sub_8996C`：读 `status+561/563/565` 调 `sub_C6BE4 != 0` 进入 `then`） |
| `0x7C` (124) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | `sub_8E144` 原生多分支条件块（`0x8454c` -> `0x8559c`：`sub==0` 设模式后调 `sub_8E144(op=124)`） |
| `0x7D` (125) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 0 | 目标实体水平夹角阈值分支（`sub_89A2C`：经 `sub_C2F88`/`sub_C2EB4` 取目标计算 `atan2f` 夹角 `<= a2[1]<<8` 进入 `then`） |
| `0x7E` (126) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 0 | 部位状态条件分支（`sub_89C94`：调 `sub_C0200(actor, a2[1], 1) != 0` 进入 `then`） |
| `0x7F` (127) | FIXED(4B) | 0 | 目标槽/类型扩展处理命令（`0x845a4`：`insn[2..3]` 非零时调 `sub_C6F64` 按 `status+560+slot` 及位掩码更新目标） |
| `0x80` (128) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 81 | C9B58 的块首调用 8DFFC，扫描至同级分支标记并跳过 then 段；子码 2 跳到块尾。 |
| `0x81` (129) | FIXED(4B) | 0 | 配置目标槽导航标志与距离并刷新（`0x85104`：写 `status+566+slot` 与 `status+568+4*slot` 后调 `sub_C46C8(actor,0,0)`） |
| `0x82` (130) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 107 | 目标槽至向下地形探测点的高度差阈值。模式 25 从目标槽取坐标并调用 49B4C，EM 使用 `self.target_ground_clearance(slot) <= N`，原生阈值字节乘 100 |
| `0x83` (131) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 30 | Actor flag `actor+4200` bit6 检查（`sub_89D34` -> `script.condition(131)`） |
| `0x84` (132) | BLOCK(`0x82`, start=4B, case=3B, else/end=2B) | 0 | 地面与方向路径可达性探测分支（`sub_89DCC`：验 `status+424` bit0 后按 `100*a2[1]` 与偏角 `a2[2]` 调 `sub_49CC4 != 0` 进入 `then`） |
| `0x85` (133) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 2 | 疲劳恢复/后疲劳状态分支（`sub_89F58`：调 `sub_81774` 检查 `status+1304 == 2` 进入 `then`） |
| `0x86` (134) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 6 | `self.target_counter_clear()`。89FF0 经 49420 调 65758。主目标类型为 0 或 1、目标编号在 0 至 3 且匹配怪物种类记录时，检查该编号的有符号计数是否小于 1。其余情况返回真。657F4 和 65894 分别增加和减少这份计数。 |
| `0x87` (135) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 82 | 目标同区且地面有效检查分支（`sub_8A088`：经 `sub_C2F88`/`sub_C2EB4` 与 `vtable[34]` 校验同区 `actor+4180` 及 `sub_497AC != 0` 进入 `then`） |
| `0x88` (136) | FIXED(1B) | 0 | 清除状态标志 `status+1319` bit4（`0x851fc` -> `sub_C267C(actor, 0x10)`：`*(u8*)(status+1319) &= ~0x10`） |
| `0x89` (137) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 2 | 状态标志/计时条件分支（`sub_8A1CC`：调 `sub_A7724(actor, (a2[1]&1)<<27, 0) != 0` 进入 `then`） |
| `0x8A` (138) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | 区域编号为零判断分支（`sub_8A278`：`*(u8*)(actor+4180) == 0` 进入 `then`） |
| `0x8B` (139) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | 区域编号为零判断分支（`sub_8A310`：`*(u8*)(actor+4180) == 0` 进入 `then`，逻辑同 `0x8A`） |
| `0x8C` (140) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | 恒假/跳过 `then` 块分支（`sub_8A3A8`：`sub==0` 无条件调 `sub_8E044(140)` 跳过 `then`） |
| `0x8D` (141) | FIXED(1B) | 0 | 空操作 NOP（Switch 1.4 跳转至 `0x8470c`） |
| `0x8E` (142) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 44 | 全局标志检查分支（`sub_8A430`：调 `sub_4991C(1, 1) != 0` 进入 `then`） |
| `0x8F` (143) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 0 | 高度差余量阈值分支（`sub_8A4CC`：`status+2372 != 0 && (status+2432 - status+1460 - *(f32*)(sub_7135C+12)) <= 100*a2[1]` 时跳过，否则进入 `then`） |
| `0x90` (144) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 81 | 玩家目标状态条件分支（`sub_8A5C0`：`status+560==1` 且 `sub_C2EB4` 目标玩家满足 `sub_2A702C(player,0) != 0` 进入 `then`） |
| `0x91` (145) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 84 | `self.sub_kind`。852BC 经栈槽 +A4 读 actor+0xB5F4，模式 0 按值匹配。 |
| `0x92` (146) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 204 | `self.variant`。845F8 经栈槽 +A8 读相邻的 actor+0xB5F5，模式 0 按值匹配。 |
| `0x93` (147) | BLOCK(`0x81`, start=3B, case=3B, else/end=2B) | 4 | 同区其他活跃实体存在检查分支（`0x852ec`：调 `sub_B710C` 枚举 `sub_5CEB4` 前 10 实体并验 `vtable[253]` 与同区 `actor+4180`，结果交 `sub_8E144(op=147)`） |
| `0x94` (148) | FIXED(3B) | 98 | `self.init_area_route`。区域路线/换区移动初始化（`sub_8F004`：初始化 `actor+47684/47584/47600/29680/29689/29690` 等换区目标点与巡航标志） |
| `0x95` (149) | FIXED(3B) | 98 | `self.enter_area_route`。跨区移动/路径状态机跳转（`sub_8A690`：校验 `actor+29688/29689` 与 `actor+4180`，需换区时保存 `actor+29508` 调 `sub_8D418`） |
| `0x96` (150) | FIXED(3B) | 102 | `self.update_area_route`。换区移动/路径追随更新（`0x8534c` -> `sub_8A7FC(actor, a2)`） |
| `0x97` (151) | FIXED(2B) | 99 | `self.finish_area_route`。换区/路径完成处理与续行控制（`0x85364`：传 `[sp, #0x17c]` 调 `sub_8B2B8`，返回非零挂起游标推进） |
| `0x98` (152) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 23 | 任务/全局状态多分支条件（`0x85380`：调 `sub_499EC()` -> `sub_3A8DA8(dword_188AD90)` 后交 `sub_8E144(op=152)`） |
| `0x99` (153) | FIXED(3B) | 10 | 当前区域目标坐标设置（`0x853b8`：`insn[1]==1` 时置 `actor+5124` bit24 并调 `sub_B2C34` 写入坐标至 `status+464`） |
| `0x9A` (154) | FIXED(3B) | 10 | `self.build_area_route`。区域/路径导航合成脚本（`sub_8C8D4`：保存 `actor+29508` 并按 `actor+5124` bit24 查 `sub_B50F0` 路径点写入 `actor+47668`） |
| `0x9B` (155) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 3 | Actor 状态字节非零条件分支（`sub_8CC84`：`*(u8*)(actor+46880) != 0` 进入 `then`） |
| `0x9C` (156) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | AI 阶段与标志复合条件分支（`sub_8CD1C`：`status+704 != 1 && (actor+47684 & 2) == 0` 进入 `then`） |
| `0x9D` (157) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 1 | 基于 `status+584` 算术变换值的多分支条件（`0x8544c`：读 `*(u8*)(status+584)` 变换后交 `sub_8E144(op=157)`） |
| `0x9E` (158) | FIXED(3B) | 87 | `9E 00 00` 导出为 `run area_route;`，其他操作数组合导出为 `run area_route A B;`。该指令执行 `tbl2` 路径状态机（`0x8549c`：置 `[sp, #0x184]` bit10、保存续行 PC/原表号并设 `actor+29436=2` 调 `sub_8D418`） |
| `0x9F` (159) | FIXED(3B) | 0 | 空操作 NOP（Switch 1.4 跳转至 `0x8470c`） |
| `0xA0` (160) | FIXED(3B) | 0 | `self.apply_area_position`。特殊区域位置/状态预设（`sub_8CDC8`：验 `actor+5124` bit8 与 `actor+30244+10` 区域掩码，置 `actor+29648/29651/29653` 并写入 `actor+47584`） |
| `0xA1` (161) | FIXED(2B) | 0 | 条件宏跳转与状态重置（`sub_8D0E4`：`actor+29651==130` 时压栈跳转 `tbl1[sub_B4E58(17,1)]` 并清 `actor+47684`/`actor+5124` 标志） |
| `0xA2` (162) | BLOCK(`0x80`, start=2B, case=3B, else/end=2B) | 0 | 基于 `status+865` 字节的多分支条件（`0x85568`：`sub==0` 读 `*(u8*)(status+865)` 交 `sub_8E144(op=162)` 匹配） |
| `0xA3` (163) | FIXED(3B) | 256 | `self.species_command`。调用怪物虚表 `vtable[134]`（`+0x218`）原生命令（`0x855d8`：以 `insn[1]`, `insn[2]` 为参调用 `(*(*actor + 536))(actor, arg1, arg2)`） |
| `0xA4` (164) | FIXED(1B) | 0 | 空操作 NOP（Switch 1.4 跳转至 `0x8470c`） |
| `0xA5` (165) | FIXED(2B) | 72 | 空操作 NOP（Switch 1.4 跳转至 `0x8470c`） |
| `0xA6` (166) | FIXED(1B) | 104 | 空操作 NOP（Switch 1.4 跳转至 `0x8470c`） |
| `0xA8` (168) | BLOCK(SDK 扩展, start=10B, else/end=2B) | 0 | 第三方自定义谓词块（`A8 00 pred_id:u32 arg:u32` ... `A8 02` ... `A8 FF`），由 `mhgu-sdk-runtime` 的 `82F80` 钩子分发 |
| `0xA9` (169) | FIXED(9B, SDK 扩展) | 0 | 第三方自定义效应指令（`A9 effect_id:u32 arg:u32`），由 `mhgu-sdk-runtime` 的 `82F80` 钩子分发 |
| `0xFF` (255) | END(1B) | 2612 | 脚本结束标记（在 `0x00..0xA6` 块内则为 `op 0xFF` 2 字节块结束标记） |
