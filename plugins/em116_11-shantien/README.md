# 天翔龙 · R142

任务 11023585、11599500。当前提交供源码评审，尚未在团队主线独立构建或联机验收。

## 实现入口

src/runtime.rs、src/deck_cannon.rs、src/midphase_live.rs、src/phase.rs；asset-tool 提供场景和特效转换。

甲板工具还需要古塔转换器的 tower_profile.rs。场景 SDL、镜头、位移与射击表由本地资源流程提供。保留源工程的 crate 名，名称中的 R47 不代表源码版本。

## 本地构建准备

1. 在团队仓库内保留本目录的相对位置。查看 [port.toml](port.toml) 核对物种。任务与物品登记按 nativeNX/table 的目录结构放在 [manifests](manifests/) 下。
2. 按 [local-inputs.txt](local-inputs.txt) 补齐本地转换输出和依赖，路径以本目录为基准。列表中以斜杠结尾的条目代表完整目录。游戏资源、生成表和外部 SDK 不随分支分发。需要与本版匹配的 dongshu-Frontier-SDK 源码。
3. 插件入口为 [Cargo.toml](Cargo.toml)。按[团队构建说明](../../docs/build.md)配置目标工具链和对应功能开关。未补齐输入时无法直接编译。清单本身不包含任务 ARC 或模型。

## 待验证

分别进入 Lv1 和 Lv500，检查甲板拘束器、阶段转场与退出后的状态清理。
