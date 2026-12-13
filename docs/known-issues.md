# 待验证问题与修复记录

[验收记录格式](validation.md#验收记录) · [按现象排查](troubleshooting.md) · [更新日志](../CHANGELOG.md)

## 待跟进

保留历史编号。插件内维护复现条件和验证进度，新增问题可先按现象登记。

| 编号 | 现象 | 维护位置 |
| --- | --- | --- |
| 08 | 剑鬼期间能量装填回复 | [斩斧 F](../plugins/switch-axe-extreme/docs/implementation.md#问题记录) |
| 10 | 解放连击挂点与伤害 | [太刀](../plugins/long-sword-extreme/docs/implementation.md#问题记录) |
| 12、13 | 磁缚终结与地面受制 | [磁斩锤](../plugins/magnet-spike/docs/troubleshooting.md#问题记录) |

## 共用问题

| 编号 | 状态 | 触发条件 | 进展 |
| --- | --- | --- | --- |
| 14 | 待实机确认 | **扩展武器**任务结束回到集会所后模型消失，或停在原版底座模型。 | 集会所部件空闲后按当前装备补绑。离线回放覆盖原版模型缺失、模型和队友资料晚到、等候期间换装以及原版回退。 |
| 15 | 待实机确认 | **原生武器的注册风格**退任务后仍有装备记录，但集会所背上的武器模型偶发缺失。 | [斩斧回放](../plugins/switch-axe-extreme/tests/verify_lobby.py)复现了归档先于模型就绪的情况，并验证了[补载与超时回退](../plugins/mhgu-sdk-runtime/docs/network.md#装备与模型就绪)。 |

## 已修复

插件内的记录按原编号查阅。太刀 [01](../plugins/long-sword-extreme/docs/implementation.md#问题记录)、斩斧 F [03、05、06](../plugins/switch-axe-extreme/docs/implementation.md#问题记录)、铳枪 [04](../plugins/gunlance-extreme/docs/troubleshooting.md#问题记录)、大剑 [07](../plugins/great-sword-extreme/docs/implementation.md#问题记录)。

### 共用修复归档

| 编号 | 触发条件 | 验证 |
| --- | --- | --- |
| 02 | **持刀冲刺**中无法发动狩技。 | 六把极之型武器及磁斩锤双形态已接入冲刺/刹停狩技入口。 |
| 09 | **MHF-Z 受身**动作不生效。 | 保留接近地面时的 B 输入，GU 确认落地后发动。 |
| 11 | **猎人名片**未显示扩展装备模型。 | 自身名片加载后补绑定，联机快照通过保留字节同步装备 ID 与等级。 |

回放入口包括[公共动作](../plugins/mhgu-sdk-runtime/tests/verify_ground_recovery.py)、[狩技](../plugins/mhgu-sdk-runtime/tests/verify_weapon_arts.py)、[斩斧](../plugins/switch-axe-extreme/tests/verify_port.py)、[太刀](../plugins/long-sword-extreme/tests/verify_port.py)、[大剑](../plugins/great-sword-extreme/tests/verify_style.py)、[铳枪](../plugins/gunlance-extreme/tests/verify_port.py)和[扩展武器模型](../plugins/magnet-spike/tests/verify_magnet_spike.py)。
