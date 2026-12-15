# 边境地图

MHGU 1.4 的边境地图共用一个 `frontier_maps.nro` 和一个模组目录。插件通过 `mhgu_sdk::stage` 按 `MapId` 注册各张地图的名称和区域数，地图包提供地形、碰撞、营地设施、小地图及场地音频。

目前收录古迹 `m70`。0 区营地和 1 区战斗区分别来自 MHF-Z 的 `st460`、`st461`。新增地图在 `src/lib.rs` 的地图列表登记，并由 `package.py` 转换至同一个资源目录，按各自的 `MapId` 保存。

[古迹场景、碰撞与音画](docs/ancient-ruins.md) · [新增地图与任务](../../docs/porting/maps-and-quests.md) · [场地转换命令](../../tools/mhfz-stage-port/README.md)

## 构建与安装

按[构建说明](../../docs/build.md#本地输入和构建)设置变量，在仓库根目录执行。

```sh
python3 plugins/mhgu-sdk-runtime/package.py
python3 plugins/frontier-maps/package.py "$MHGU_ROMFS" --dat "$MHFZ_DAT"
```

将 `plugins/frontier-maps/dist/frontier-maps/` 和 `plugins/mhgu-sdk-runtime/dist/mhgu-sdk/` 作为独立 Forge 模组启用。要游玩古迹讨伐任务，再启用提供该任务的内容模组。任务在 `questData.ext` 使用地图 ID `70`，并在任务清单中指定 `"required_map": 70`。

[合包](../../docs/build.md#整合包与归档)时用 `--include-frontier-maps` 加入 `3-frontier-maps/`，无需选择任何怪物。升级时用新版地图包替换此前安装的单地图模组。

## 验证

```sh
python3 plugins/mhgu-sdk-runtime/tests/verify_stage.py
```

在已构建极吼时再执行[任务与场景回放](../em057_11-howling-zinogre/docs/validation.md#任务图标与选招)，验证营地交互、地图依赖和[陷阱与爆弹的放置限制](docs/ancient-ruins.md#陷阱与爆弹)。
