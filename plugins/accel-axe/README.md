# 爆速斧

[操作手册](src/manual.txt) · [动作值与能量](docs/moves.md) · [接入与验收](docs/implementation.md) · [资源转换](../../tools/mhxr2mhgu/README.md)

原作者为 B 站 **knivesphere**。本插件将《怪物猎人 探险》的爆速斧接入当前 GU 1.4 框架，保留原插件的霸玉动作与 V5 平衡。源码与转换工具按 [MIT 许可证](LICENSE) 使用，详见[致谢](CREDITS.md)。

## 取得装备

在商店或工房选择「爆速斧」，在扩展装备箱换装。六把斧均可购买或生产。购买价 300z，生产消耗 150z 和回复药 ×1，每级强化再消耗回复药 ×1 和对应费用。强化从工房首页「扩展装备强化」进入。

| 名称 | 装备 ID | 源模型 | 等级 | 最终攻击 |
| --- | ---: | --- | ---: | ---: |
| 试作型爆速斧 | 4609 | acaxe001 | 7 | 330 |
| 豪火爆速斧 | 4610 | acaxe002 | 3 | 310 |
| 迅雷爆速斧 | 4611 | acaxe003 | 3 | 320 |
| 霸玉･冰牙爆速斧 | 4865 | acaxe007 | 2 | 310 |
| 霸玉･极炎爆速斧 | 4866 | acaxe006 | 2 | 340 |
| 霸玉･天翔爆速斧 | 4867 | acaxe005 | 2 | 350 |

## 操作

| 状态 | 输入 | 动作 |
| --- | --- | --- |
| 收刀 | X / X+A / R+X / R+X+A | 拔刀纵斩 / 爆破连斩 / 突进斩 / 喷射起步。单按 A 保留交互 |
| 持刀 | X → X → X，A → A | 三连斩，爆破连斩接上捞喷射斩 |
| 持刀 | R+X 或 R+Y | 地面冲刺斩 |
| 持刀 | 0.5 秒内同向双推摇杆，中间回中 | 喷射冲刺。按住 R 双推进入蓄力冲刺 |
| 冲刺 | X / A / 点按 R | 突进斩 / 连续回旋斩 / 变向。蓄力冲刺中点按 R 可接自动蓄力 |
| 持刀 | 摇杆定向，R+A / R+B | 喷射后跳 / 喷射起跳。被击飞落地且 GU 恢复操作后可尝试后跳受身 |
| 空中 | X / A / R+X 或 R+Y | 纵斩 / 下落回旋 / 空中冲刺斩 |
| 持刀 | 长按 X+A，或连段中长按 X、A | 消耗 30 燃料蓄力，松键释放 |
| 爆速满 | 可自由行动时按特殊攻击 | 发动 Full Accel |
| 爆发中 | X+A | 消耗爆速槽发动霸玉大回旋 |
| 满蓄且爆速满或爆发中 | 按住 R 或 ZR 至少 0.5 秒 | 转为霸玉大回旋 |

上方弧形槽显示燃料，上限 100，每秒回复 2，冲刺时暂停。下方细槽显示爆速，由爆破命中积累，常态每秒衰减 0.8，获得爆速后暂停 20 秒，满槽保持。爆发期间攻击判定获得 15% 物理补正、动作速度乘 1.1、命中爆速收益翻倍。机动起步免费，攻击和蓄力冲刺的持续消耗仍需燃料。

## 构建与验证

按[本地环境](../../docs/build.md)准备 Forge、Unicorn、GU 1.4 RomFS 和本地 MHXR 资源。Android 原始归档另需能解码 FWSE 的 FFmpeg。打包优先使用位置参数，然后读取已导出的环境变量，最后读取仓库根目录的 `.env`。文件内的相对路径以仓库为基准。

```dotenv
MHXR_DAT="game_resources/mhxr"
MHGU_ROMFS="game_resources/mhgu"
```

构建默认使用仓库内的 [Plan D 双槽图集](../../tools/mhxr2mhgu/hud_plan_d_atlas.rgba)。常态燃料为青色，爆速为橙色。Full Accel 期间主槽变为橙红边框，左侧六角晶变红。自定义图集的格式和覆盖路径见[资源转换](../../tools/mhxr2mhgu/README.md)。

```sh
python3 plugins/mhgu-sdk-runtime/package.py
python3 plugins/accel-axe/package.py
python3 plugins/accel-axe/tests/verify_port.py
```

显式路径写法为 `python3 plugins/accel-axe/package.py "$MHXR_DAT" "$MHGU_ROMFS"`。已构建其余八把武器时，执行 `python3 plugins/accel-axe/tests/verify_port.py --all-weapons` 追加混合加载顺序检查。每次修改资源或路由后要重新打包，首次构建需要生成 `target/assets/routes.bin` 和 `routes.rs`。

散装使用当前 SDK 与 `plugins/accel-axe/dist/accel-axe/`。合包时给[打包和验证命令](../../docs/build.md#整合包与归档)都加 `--include-accel-axe`，对应 `4-xr-weapons/`。升级前备份存档，停用旧版 `9-accel-axe`、重复的 SDK 和同名插件。联机各端使用相同版本。
