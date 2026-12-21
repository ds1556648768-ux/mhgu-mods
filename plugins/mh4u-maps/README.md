# MH4U 地图

MHGU 1.4 的 MH4U 地图共用一个 `mh4u_maps.nro` 和一个模组目录。插件通过 `mhgu_sdk::stage` 按 `MapId` 注册各张地图的名称、区域数和按帧舞台同步回调，地图包提供地形、碰撞、营地设施、可破坏地貌、小地图及场地音频。

目前收录千剑山 `m60`（依据 MH4U 场地约定号段 `60..=69`，夜晚 `160..=169`）。0 区营地和 1 区战斗区分别来自 MH4U 的 `m08a00`、`m08a01`，天空、风暴云和闪电由独立场景表控制，需要同时更新地图包和 SDK 运行时。两区共用 [4U 资源转换器](../../tools/mh4u-resource/README.md)，按原始场景表、材质和顶点数据生成光照、泛光与高光。战斗区的第 4 组动态光由风暴场景表控制。场地保留 3 处可破坏岩石/剑峰（`k01`–`k03`）及与之联动的地形/岩柱绘制组（`50`、`51`、`52`）。

[千剑山场景、碰撞与破坏联动](docs/speartip-crag.md) · [新增地图与任务](../../docs/porting/maps-and-quests.md) · [编号与清单约定](../../docs/content-ids.md) · [场地转换命令](../../tools/mh4u-stage-port/README.md)

## 构建与安装

按[构建说明](../../docs/build.md#本地输入和构建)设置 `MHGU_ROMFS` 和 `MH4U_DAT`，在仓库根目录执行：

```sh
python3 plugins/mhgu-sdk-runtime/package.py
python3 plugins/mh4u-maps/package.py "$MHGU_ROMFS" --dat "$MH4U_DAT"
```

将 `plugins/mh4u-maps/dist/mh4u-maps/` 和 `plugins/mhgu-sdk-runtime/dist/mhgu-sdk/` 作为独立 Forge 模组启用。任务在 `questData.ext` 使用地图 ID `60`（夜晚 `160`），并在任务清单中指定 `"required_map": 60`。

[合包](../../docs/build.md#整合包与归档)时用 `--include-mh4u-maps` 加入 `7-mh4u-maps/`。

## 验证

[区域音频](docs/speartip-crag.md#5-场地音频)取自千剑山两区原始音效库和音源表。`verify_m60.py` 检查 12 份波形、14 个请求、声源几何和路径，另验碰撞、地貌切换、场景和环境音流。

```sh
.venv/bin/python3 plugins/mhgu-sdk-runtime/tests/verify_stage.py
.venv/bin/python3 plugins/mh4u-maps/tests/verify_m60.py
```
