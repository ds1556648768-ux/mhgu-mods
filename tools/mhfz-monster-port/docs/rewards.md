# 怪物转换 · 剥取、主报酬与图标

[返回怪物转换器首页](../README.md)

## 部位破坏

物种的 `appearance::Plan::breaks` 提交 [GU DTP 条件](../../monster-port/README.md#部位破坏)。`Source::break_rows` 读取 Vita 的 28 字节记录，返回部位号、硬直次数和标志位编号。[极吼](../../../plugins/em057_11-howling-zinogre/assets/src/appearance.rs)将编号映射到报酬槽，[红莲狮子](../../../plugins/em111-voljang/assets/src/appearance.rs)保留破坏阶段并使用无报酬槽。[霸种冥雷龙](../../../plugins/em110-supremacy-doragyurosu/assets/src/appearance.rs)从 EMD 行 150–157 生成 DTP 和对应的绘制阈值。独立 CLI 不推断物种特有条件。

## 断尾与剥取

配置 `tail` 掉落时，转换器检查所有正权重顶点所属的 FSKL 根骨架。完全属于同一棵非本体骨架的唯一 FMOD 对象用作离体模型，缺失或候选不唯一会停止。转换器将该对象独立输出，保留原始对象编号供显隐表使用。切断规则取物种十项表的第八号指针，起始关节取身体描述符 +34，独立耐久从 EMD 写入 DTT。`mhfdat.bin` 偏移 312 所指目录提供剥取点几何数据。标志 1 的本体行提供骨骼和半径（若原表携带尸体局部偏移，因 GU DTP 无对应字段，构建时忽略偏移并保留骨骼与半径），标志 3 的尾巴行提供半径和局部落点偏移。多点和条件尾部行尚不支持。

身体描述符 `+34` 为零时按 Vita `0x81F9189E` 选关节 43，再映射到 GU 骨架。剥取偏移的水平分量同时为零时保留本地坐标轴。[炎角龙断尾回放](../../../plugins/em007_11-varusaburosu/tests/verify_tail.py)核对切断、独立对象落地和三档剥取。

在 `--profile` 的同级目录放置 [gathering.json](../../../plugins/em057_11-howling-zinogre/gathering.json) 即可生成 DTP 和五个 PSB。仅有本体剥取时只写 `body`。清单只包含次数、物品与各等级覆盖，不能指定骨号、半径或模型对象。附属实体使用 `gathering.<角色名>.json`，见[公共配置](../../monster-port/README.md)。

```json
{
  "body": {
    "count": 3,
    "items": [{"item": 1240, "quantity": 1, "weight": 100}],
    "g": [
      {"item": 1240, "quantity": 2, "weight": 98},
      {"item": 1257, "quantity": 1, "weight": 2}
    ]
  }
}
```

- 每个部位用 `count` 指定次数（1–255），所有任务共享一份 DTP。`items` 是默认表，`low`、`high`、`g` 可分别覆盖整个部位的下位、上位、G 位掉落。GU `70D20` 加载五个库，`ABA9C` 根据 `499A0(1)` 取得的 EXT 字节 48 选用 1、2、4 号库，0 和 3 号库保留默认表。
- `item` 直接写 GU 物品编号。原生物品范围为 `1..=2990`。边境自定义物品须在插件的 [materials.json](../../../plugins/em110-supremacy-doragyurosu/materials.json) 中声明 `20000..=39999` 范围内的唯一 ID、属性及多语言文本。打包器按原样发布到 `nativeNX/table/item/`。只使用 GU 物品时省略该文件。
- 每行的 `quantity` 为 1–99，`weight` 为正整数，每张非空表合计 100。剥取表不能为空，每个库内各部位的行数连同各自的终止行合计最多 80。

### 任务与主报酬

边境插件的 `package.py` 共用 [怪物打包脚本](../../frontier_monster.py)，使用 Python 3.11 以上版本。插件的 [quest.json](../../../plugins/em057_11-howling-zinogre/quest.json) 顶层 `quests` 存放 GU 任务登记项，`main_rewards` 定义共用主报酬。单个任务可用同名字段完整覆盖，空数组表示该任务无主报酬。行格式与剥取相同，最多 39 行。构建时仅将任务登记字段写入 `nativeNX/table/quest/`，主报酬写入各任务 ARC 的第一栏 REM。第二栏和支线报酬保持为空。

GU `39C8F4` 读取 REM，`381D30 → 38211C` 在讨伐结算时对类型 1 的表固定发放首行，后续格子按全表权重抽选。调整行序会改变首格。运行 `python3 tools/tests/test_monster_rewards.py` 检查逐任务覆盖、引用和容量限制。各边境怪物插件的成品回放覆盖实际任务选表和 100 个随机值。

## 任务图标

`quest-icon` 读取解码后的 PC `mhfdat.bin` 头部偏移 `0x51c` 所指的半字表，按源物种号选取 `micon128.bin` 的 PNG 成员，导出保留透明度的独立 RGBA8 TEX。极吼的物种号为 146，表值为 120。极吼打包脚本会生成散文件，也可单独转换。

```sh
cargo run --release --manifest-path tools/mhfz-monster-port/Cargo.toml --bin quest-icon -- \
  --dat "$MHFZ_DAT" --species 146 --output species_icon.tex
```

[任务清单与地图联调](../../../docs/porting/maps-and-quests.md)
