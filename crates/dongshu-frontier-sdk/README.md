# Frontier SDK 1.4.2 · GU 1.4 ARM32

供内容插件调用的 Rust 接口库。依赖同仓库的 [mhgu-sdk](../mhgu-sdk/)，不生成单独的 NRO。本次包含视觉时钟、EMC 查询和归档预载等增补，尚待联调。

## 接入

在 plugins 下的独立插件中添加依赖，沿用该插件的 ARM32 目标和 Forge 工具链。

~~~toml
[dependencies]
dongshu-frontier-sdk = { path = "../../crates/dongshu-frontier-sdk" }
~~~

在调用插件目录中执行 cargo forge build --release。仅在游戏线程查询对应服务，未注册时跳过该功能。不要跨任务保留实例指针或借用的服务表。

~~~rust
if let Some(api) = dongshu_frontier_sdk::skill_api() {
    let _ = api.version;
}
~~~

## 接口与边界

- [入口](src/mod.rs)提供服务查询。猎人、接触、技能和武器服务由各自的提供方注册。仅引入此库不会启用这些机制。
- [技能 C 头文件](include/frontier_skills_v1.h)描述 FSK1。使用来源句柄时应在退出时关闭。
- [生命周期](src/lifecycle.rs)、[联机](src/network.rs)和[待处理状态](pending.rs)供调用方明确接入。跨任务和换主时须验证旧实例清理。
- [资源预载](src/archive_preload.rs)和[EMC 查询](src/emc.rs)涉及 GU 1.4 原生入口，合并前核对目标版本和调用条件。

尚未修改已有怪物分支对本地 SDK 的引用。移植时还需分别提供其生成表及转换输入。


## 来源与许可

本目录来自冻树维护的 [MHGU Frontier Porting Kit](https://github.com/ds1556648768-ux/MHGU-Frontier-Porting-Kit) 项目线，采用 Frontier SDK 1.4.2（含本地增补） 的本地源码。权利人对本次提交中有权授权的原创代码、配置与文档另行授予 [MIT 许可](LICENSE)。原仓库许可保持不变。第三方内容沿用原许可，游戏素材不在授权范围内。
