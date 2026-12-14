# 蛇王龙验收记录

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
安装          本地 MHGURecomp 的 0、6、7 三个模组目录与构建成品逐文件一致。
实机          未执行（仅完成离线构建、资源核查与 ARM32 Unicorn 回放）
双机          未执行（联机状态下双实体同步、动态 SBC 攀爬承载、过热材质视觉与陨石采矿需实机复核）
差异与遗留    1. MH4U 陨石普通矿石（Yoldspar/Gossamite/Cosmicite Ore）在 GU 中映射为等价原生矿石（Carbalite/Fucium/Eltalite），凶星的碎片与 Novacrystal/Purecrystal 保持原样。
              2. 未移植登场过场动画 d0801.arc，任务直接以姿态 0 盘柱待机入场。
              3. 动态 SBC 攀爬承载手感、过热发光层 XfB__m00_ang 的 Switch 着色器亮度及双实体联机同步需实机验收。
```

[成品回放](../tests/verify_dalamadur.py)覆盖原生采集点完整复用、拒绝初始 `1:61` 后尾部保持等待且 `k02` 完好、俯冲中拒绝或接受硬直、双端连续 `7:79`、重复动作包和 `1 → 2 → 1` 交接。三次伤害为 1000、200、100，重放首轮包和末轮包后共享 HP 保持 13700。

极光逐帧核对本体两方向共六个动作和连招 `7:80` 的姿势 3、4。第二方向第 380 帧朝向为 29258，第 448 帧开始抬升，第 506 帧 Y 为 -16969。回放同时检查正常收招和中断后的根坐标与朝向。

[蛇背检查](../tests/verify_surfaces.py)随成品回放运行。读取两份敌人 ARC 内的 MOD、LMT 和 SBC，核对 42 段动作的根骨、尾部轨道和事件表指针。取盘柱动作 `1 / 101` 的参考姿势，在 `X = -2200`、`Z = 200..-1200` 每隔 10 单位向下取样，共 141 点。旧包有 79 点落空，补齐根骨后全部命中，六处高度与原版 EMD 三角带相差小于 1 单位。另对成品绘制组 0 和 1 的顶点按权重蒙皮，核对同六点的主躯干与承载面间距均小于 60 单位。该检查排除背刺与破坏覆盖层。

ARM32 回放保留 GU 的 `0xC47DEC`、`0xC473C0` 和 `0xC18038`，核对破头、无效骨骼恢复及俯冲回到盘柱后首帧的矩阵队列。实机需另外验证沿后半身走到前半身、破头后登头、俯冲后重新上背和侧面接触，观察是否穿模或跌落。
