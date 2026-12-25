# 上级至天黑雌火龙 · R56

任务 11023605。当前提交供源码评审，尚未在团队主线独立构建或联机验收。

## 实现入口

plugin/src/flight.rs、plugin/src/projectile.rs、plugin/src/network.rs；tower/registration 为古塔注册。

古塔注册在独立 crate 中。release/ 需要本地转换器导出的物种、投射物和地形回调表。

## 本地构建准备

1. 在团队仓库内保留本目录的相对位置。查看 [port.toml](port.toml) 核对物种。任务与物品登记按 nativeNX/table 的目录结构放在 [manifests](manifests/) 下。
2. 按 [local-inputs.txt](local-inputs.txt) 补齐本地转换输出和依赖，路径以本目录为基准。列表中以斜杠结尾的条目代表完整目录。游戏资源、生成表和外部 SDK 不随分支分发。需要与本版匹配的 dongshu-Frontier-SDK 源码。
3. 插件入口为 [plugin/Cargo.toml](plugin/Cargo.toml)。按[团队构建说明](../../docs/build.md)配置目标工具链和对应功能开关。未补齐输入时无法直接编译。清单本身不包含任务 ARC 或模型。

## 待验证

检查飞行状态与落地衔接、古塔返场及联机阶段同步。
