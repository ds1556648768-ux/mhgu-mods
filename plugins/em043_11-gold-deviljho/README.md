# 极喰恐暴龙（金瓜） · R69 CommonLarge

任务 11954851、11954852。当前提交供源码评审，尚未在团队主线独立构建或联机验收。

## 实现入口

forge-host/src/lib.rs、forge-host/src/quest_stat69.rs、src/pair_spawn_host.rs、src/native_motion.rs；tools/source-main-link 处理动作选择。

使用 forge-host 的 common-large 默认特性。local/ 下另需带追踪扩展的 mhfz-sdk 和 port-kit/yaw.rs。build/t126-inputs/ 由动作转换流程提供，包含选择器、轨迹与绑定报告。

## 本地构建准备

1. 在团队仓库内保留本目录的相对位置。查看 [port.toml](port.toml) 核对物种。任务与物品登记按 nativeNX/table 的目录结构放在 [manifests](manifests/) 下。
2. 按 [local-inputs.txt](local-inputs.txt) 补齐本地转换输出和依赖，路径以本目录为基准。列表中以斜杠结尾的条目代表完整目录。游戏资源、生成表和外部 SDK 不随分支分发。需要与本版匹配的 dongshu-Frontier-SDK 源码。
3. 插件入口为 [forge-host/Cargo.toml](forge-host/Cargo.toml)。按[团队构建说明](../../docs/build.md)配置目标工具链和对应功能开关。未补齐输入时无法直接编译。清单本身不包含任务 ARC 或模型。

## 待验证

检查单体与双体的目标切换、捕食、剥取和任务倍率。m70 复用古迹。
