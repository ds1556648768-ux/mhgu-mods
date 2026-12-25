# 大岩龙猛狂期【极】 · R22

任务 11055596。当前提交供源码评审，尚未在团队主线独立构建或联机验收。

## 实现入口

plugin/src/encounter.rs、plugin/src/network.rs、plugin/src/parts.rs、plugin/src/revive.rs；stage 和 runtime 仅供本怪物使用。

生成脚本使用 WORKSHOP_ROOT 指向工坊根目录、GU_ROOT 指向 GU 工作目录，MHF_ELF 指向本地参考文件。attacks/build.py 和 hd/visibility.py 生成判定与显隐表。quest/build.py 依赖工坊任务模块及解码数据，按 R22 使用四人、50 分钟和直接解锁。

## 本地构建准备

1. 在团队仓库内保留本目录的相对位置。查看 [port.toml](port.toml) 核对物种。任务与物品登记按 nativeNX/table 的目录结构放在 [manifests](manifests/) 下。
2. 按 [local-inputs.txt](local-inputs.txt) 补齐本地转换输出和依赖，路径以本目录为基准。列表中以斜杠结尾的条目代表完整目录。游戏资源、生成表和外部 SDK 不随分支分发。需要与本版匹配的 dongshu-Frontier-SDK 源码。
3. 插件入口为 [plugin/Cargo.toml](plugin/Cargo.toml)。按[团队构建说明](../../docs/build.md)配置目标工具链和对应功能开关。未补齐输入时无法直接编译。清单本身不包含任务 ARC 或模型。

## 待验证

四人检查五阶段、登背与结晶、换主、自动支援、异常位移和受击范围。
