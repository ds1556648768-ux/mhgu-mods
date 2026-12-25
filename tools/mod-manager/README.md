# GU Mod 管理器 2.2.0

在 Windows 上管理 GU 1.4 PC 重编版及 Switch SD 卡的 Mod。需要 .NET Framework 4.8。游戏端需先装好兼容的 Mod 加载器。


「任务分类」扫描实际任务登记和资源，仅采用作者声明及玩家手动分类；未分配任务显示「未分类」，不根据任务号猜测。游戏端支持普通村下/上位、集会所下/上/G 位；特殊筛选维持原生行为。可批量设置来源、保存玩家选择，并同步本端/双端分类。游戏内玩家设置优先，桌面管理器不会覆盖。
升级后重新写入分类时，清理旧版本私有生成文件；第三方普通 MOD 不可覆盖两代私有生成目录。详细作者文件格式及游戏侧插件见 [扩展任务分类开发者适配](GU-扩展任务分类开发者适配.md)。

## 使用

1. 关闭游戏并备份存档。运行 EXE，选择「重编版」或「Switch · SD 卡」，手动确认目标目录。
2. 拖入一个 Mod 压缩包、文件夹或 NRO。ZIP 可直接读取。7z、RAR 由 Windows 的归档库处理，系统无法读取时先解压再拖入。
3. 确认预览中的安装目录、替换范围与前置。卸载会按登记范围处理。点「回退上次」可恢复本工具最近的一次安装、更新或卸载。保留目录中的 `GU-ModManager-history` 才能回退。

Switch 通过已挂载的 SD 卡管理。加载器及游戏文件另行准备。

## 从源码构建

源码在仓库的 tools/mod-manager 中。使用 64 位 Windows 的 .NET Framework 4.8 编译器，从仓库根运行以下命令。

```powershell
powershell -NoProfile -File .\tools\mod-manager\build.ps1
```

EXE 输出到 `tools/mod-manager`，编译时嵌入仓库附带的三份索引。

## 来源与许可

本目录来自冻树维护的 [MHGU Frontier Porting Kit](https://github.com/ds1556648768-ux/MHGU-Frontier-Porting-Kit) 项目线，采用 GU Mod 管理器 2.2.0 的本地源码。权利人对本次提交中有权授权的原创代码、配置与文档另行授予 [MIT 许可](LICENSE)。原仓库许可保持不变。第三方内容沿用原许可，游戏素材不在授权范围内。
