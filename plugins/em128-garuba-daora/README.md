# 金尘龙 · WorldPull / 日间烈种

任务 11023489。当前提交供源码评审，尚未在团队主线独立构建或联机验收。

## 实现入口

native-plugin/src/lib.rs、native-plugin/src/aerial.rs、source-runtime-host/src/pull.rs；quest/carve-build 组装剥取和部位奖励。

source-runtime-host 是金尘龙自己的行为模块。quest/carve-build 使用 gathering.json 组装剥取。日间配置保留独立奖励表。

## 本地构建准备

1. 在团队仓库内保留本目录的相对位置。查看 [port.toml](port.toml) 核对物种。任务与物品登记按 nativeNX/table 的目录结构放在 [manifests](manifests/) 下。
2. 按 [local-inputs.txt](local-inputs.txt) 补齐本地转换输出和依赖，路径以本目录为基准。列表中以斜杠结尾的条目代表完整目录。游戏资源、生成表和外部 SDK 不随分支分发。
3. 插件入口为 [native-plugin/Cargo.toml](native-plugin/Cargo.toml)。按[团队构建说明](../../docs/build.md)配置目标工具链和对应功能开关。未补齐输入时无法直接编译。清单本身不包含任务 ARC 或模型。

## 待验证

地图 m75 仅供隔离验证。检查拉扯、部位奖励和死亡剥取，未覆盖全部行为分支。
