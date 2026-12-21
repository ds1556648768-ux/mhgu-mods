# 怪物移植的公共配置

[边境](../mhfz-monster-port/README.md)和 [MH4U](../mh4u-monster-port/README.md) 使用同一套 `port.toml`。旧清单请先按[资源转换器迁移指南](../../docs/porting/resource-migration.md)更新。

普通怪物只需声明一次源资源和目标身份。

```toml
source = "em158"
target = 111
```

- `source` 是非空字符串。公共层原样传递，系列转换器解释含义。边境的 `"em146_b"` 对应 `emmodel/em146_b.pac`，4U 的 `"em024"` 对应 `data/em024.arc`。
- `target` 和可选的 `target_variant` 是 GU 的数字编号。变种默认 0，取值 0–15。使用前按[编号约定](../../docs/content-ids.md)核对号段、原生资源和已发布内容。极吼沿用 `target = 57` 和 `target_variant = 11`。
- 目标路径、SDK 槽、区域空表和 ARC 回读使用同一套 GU 代码。路径与 MT 类型共同标识一个成员。同路径的 MOD 和 MRL 可以共存。同一槽绑定两个成员会报错。

## 战斗参数

影响怪物 ARC 的参数跟随实体写在 `port.toml`。主实体用 `[combat]`，附属实体用 `[entities.<角色名>.combat]`。每个实体独立选择，省略时不继承主实体的值。单个任务的倍率和难度调整留在任务侧。资源转换器独立运行时不读取 `quest.json`。

| 参数 | 边境 | MH4U |
| --- | --- | --- |
| `rank` | 导出战斗数据时必填，选择 EMD 的 0–11 级原表 | 不适用，ETD 已按物种提供 |
| `base_hp` | 可选，省略时从 EMD 读取 | 可选，省略整个 `[combat]` 时从 ETD 读取 |

`base_hp` 为施加 GU 任务倍率前的基础体力。示例见[红莲狮子](../../plugins/em111-voljang/port.toml)和[蛇王龙](../../plugins/em090-dalamadur/port.toml)。

## 多实体

[蛇王龙](../../plugins/em090-dalamadur/port.toml) 使用两个实体。主实体名固定为 `body`，其他角色使用小写字母开头的名称，后续可以用数字和下划线。

```toml
source = "em024"
target = 96

[entities.tail]
source = "em083"
target = 97
```

按需增加 `[entities.角色名]`，每个实体都独立定位资源和生成 ARC。主实体排第一，其余按角色名字典序排列。目标编号组合必须唯一。

[打包器](../monster_port.py)按相同的顺序核对 `required_species`、部位报酬和资源路径。单实体沿用一个数字，多实体使用数组。当前单区讨伐模板保留主实体为目标，附属实体复用出生点和难度参数。模板 10334、10701、11408 在 EXT +100 起有五条 13 字节记录，对应 QDL 前五槽。超过五个实体或目标槽已占用时停止构建。模板能容纳的记录数不能证明实机能让五个对象同时活动。

构建插件通过 `run_entities` 按角色选择扩展。运行时的挂接、血量关联、姿态、联机和销毁由插件实现。仅声明一个附属实体不会自动启用这些行为。

## 部位破坏

每个实体的 [DTP](../../crates/mhgu-resource/src/dtp.rs) 记录何时破坏。`rewards.json` 决定对应槽产出的素材，`gathering.json` 决定剥取和掉落。三者分别处理。

GU `5575C` 读取 77 字节头。偏移 8 是破坏行数，偏移 77 起每行 4 字节，依次为部位号、两种任务模式的硬直次数、报酬条件。当前移植的两档阈值相同。破坏行之后才是剥取点和离体对象。普通硬直部位为 0–7，次数为 1–14。切断另走 DTT 的第二耐久。

| `BreakReward` | 触发条件 |
| --- | --- |
| `None` | 记录阶段，槽 0 不抽取素材。可用于首次裂角等中间阶段 |
| `Any(slot)` | 组内任一部位达到阈值即可，左右共用一次报酬 |
| `All(slot)` | 条件字节高位置 1，所有同组部位都达到阈值才登记 |

报酬槽为 1–5，按实体分别编号。同一部位可以有多个不同阈值。同一部位和次数只写一行，同一槽的组合条件保持一致。GU `97DDC` 在重置耐久后调用 `99F98`。收到动作时 `CB22C` 逐次补齐并重做判定。插件根据原生进度更新绘制组、肉质与特有反应。[极吼回放](../../plugins/em057_11-howling-zinogre/tests/verify_breaks.py)还检查动作包与报酬通知乱序、重发及控制权移交。

## 剥取与掉落

`gathering.json` 属于主实体，`gathering.<角色名>.json` 属于对应附属实体。每份清单都可以包含尸体 `body` 和断尾 `tail`，二者分别提供 `count`、`items` 及可选 `low`、`high`、`g`。角色名和剥取点是两个独立概念。例如[蛇王龙后半身](../../plugins/em090-dalamadur/gathering.tail.json)本身同时有尸体和断尾剥取。

MH4U 插件可另填 `shiny`，使用相同的分阶掉落格式。`count` 是每只怪物的地面掉落上限（1–127），写入 GU 的 DTB。PSB 第 14 字节指向普通掉落行。由内容插件在对应动作中通过 `MonsterContext::drop_material` 请求，例见[狱狼龙采集清单](../../plugins/em057_01-stygian-zinogre/gathering.json)。

[掉落清单解析和 PSB 写入器](src/gathering.rs)核对物品登记、权重、数量和槽位容量。系列转换器或插件提供 `CarveGeometry`。一个实体的几何点位与掉落必须对应。GU `5575C` 读取 DTP 的点位，`70D20` 读取五个 PSB，`ABA9C` 用第 5、8 字节分别索引本体与断尾。掉落清单不接受 `joint`、`radius` 或 `object`。

## 验证

```sh
cargo test --release --manifest-path tools/monster-port/Cargo.toml
python3 -m unittest tools/tests/test_mh4u_monster.py tools/tests/test_monster_rewards.py tools/tests/test_package_release.py
```
