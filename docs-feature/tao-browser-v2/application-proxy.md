# 01B · Core 应用代理

关联 [V2 设计 §3、§5.3](../tao-browser-v2-design.md) 与 [TASK-01B](implementation.md#task-01b)。01G 已移除旧在线消费者及页面复核。当前应用代理只接受主窗持有的应用配置编辑回执。

## 配置和授权

| 场景 | 预期行为 |
| --- | --- |
| 新配置没有 `taomni/proxy.json`，或开关明确关闭 | 应用代理关闭。跟随应用的调用方按其显式直连策略工作。 |
| 手工配置 | 允许分步保存地址和端口。启用后的实际连接必须校验完整端点和必要凭据，配置缺失时报告失败。 |
| 已保存的代理会话 | 编辑器通过短期选项句柄选择会话。实际连接重新读取会话与 Vault，不使用手工配置中的另一个端点。 |
| 业务功能选择 `custom` 或 `none` | 使用该功能自己的配置，或显式直连。损坏的全局设置不能强迫它改用另一条路由。 |
| 配置不可读、会话丢失或所需凭据不可用 | 跟随应用的功能返回错误。设置页的读取失败可重试，不能把损坏文件解释成空配置再覆盖。 |

- `src-tauri/src/proxy/editor/application.rs` 将应用代理绑定到当前应用配置代次和主窗口。主窗口通过原生注册及来源检查才能获得可写编辑会话。分离窗口不能获取应用代理编辑回执。读写不会创建在线身份、服务或浏览器表。
- `proxy/editor/commands.rs` 为选项、密码暂存、丢弃、测试及另存会话使用同一授权。原生与预览仅识别 `application` 作用域，外来或缺失的授权不能进入保存、测试和密码暂存。原生连接测试只使用内置目的地，完成后还要核对原编辑。存储错误只暴露稳定分类。
- `proxy/application_change.rs` 在发布前重查旧配置和编辑提案。保存时使用同目录临时文件与原子替换，成功后保留新 Vault 项。写入失败回滚本次新建的凭据。与锁定、解锁共用 Vault 生命周期锁。主窗口销毁、应用配置变更、Vault 锁定和退出使旧编辑失效，解锁不恢复旧令牌。
- `ApplicationProxySettings.tsx` 只装载当前应用配置的有效编辑。进入锁定流程时卸载原表单，丢弃未提交密码和未完成的审批。读取失败提供本地化反馈、复制与键盘重试。写回必须收到有效的应用代理回执。嵌入其他业务的 `AppProxyPanel` 继续由调用方管理草稿和提交时机。

## 01G 摘除结果

全局编辑从读取到发布都由应用配置和主窗绑定。回执不包含旧页面审批参数。预览只持有一份限时编辑状态，原始密码、已保存会话编号和凭据引用不会出现在返回的编辑视图中。另一次写入、会话删除、锁定和编辑过期均有拒绝检查。TC-BV2-002、004、009 和 TC-UIC-041-core-proxy-editing 的 Windows 首轮证据见[实测记录](windows-core-checkpoints.md#2026-12-29--01g-core-only-integration-and-real-windows)。

## 摘除前的适配记录

下列描述保留 `3d6208c85` 的复核方式，供插件接入时核查风险。列出的兼容代码及专用命令已经移除。

1. `proxy/legacy_application.rs` 检查现有旧窗口对操作的限制，调用 `browser/service/scopes/proxy_review.rs` 聚合所有已存在的消费者。没有消费者时返回空复核。新消费者在空复核和写回之间出现，会导致本次写回被拒绝。
2. 有消费者时，保留 `browser_app_proxy_preflight`。后台页面只贡献匿名数量。批准绑定到本次编辑、候选配置和受影响范围，写回时重新收集并一次性消费。取消、页面变化和过期都不得提交。仅在配置发布成功后通知现有服务更新路由。
3. `appProxyLegacyBridge.ts` 只在确有影响时装载原离开确认界面。旧 Store 的订阅器 `src/lib/browser/appProxyOwner.ts` 仅负责在已提交的身份变化后撤销待处理 UI，不分发应用代理编辑权。
4. 01G 可以一起移除旧预检命令、服务复核、旧 Store 订阅和离开确认适配。必须保留 Core 的主窗与来源检查、配置代次、编辑生命周期、脱敏投影、端点校验、凭据回滚和各业务自己的路由。正式插件和旧库停写不在本次变更范围。

## 交付验证

| 用例 | 范围 | 核对内容 |
| --- | --- | --- |
| [TC-BV2-APP-PROXY-001](../../qa-ui-auto-tests/cases/TC-BV2-APP-PROXY-001-settings-recovery.testcase.yaml) | Browser | 损坏配置、键盘重试和焦点、拒绝真实探测、过期草稿与最新值保留。 |
| [TC-BV2-APP-PROXY-002](../../qa-ui-auto-tests/cases/TC-BV2-APP-PROXY-002-native-restart-vault.testcase.yaml) | Windows Native | 同配置正常重启、保存凭据、锁定、错误密码、重新解锁、清空并重选代理会话。 |
| [TC-BV2-APP-PROXY-003](../../qa-ui-auto-tests/cases/TC-BV2-APP-PROXY-003-voice-settings.testcase.yaml) | Windows Native | 从主设置进入语音识别，三种模型下载代理模式各自持久化，切换后自定义端点不变。无录音或模型下载。 |
| TC-BV2-004、TC-MODULES-019 | Browser 与 Windows Native | 模块独立配置和应用代理的关系。 |
| TC-BROWSER-019、TC-VOICE-003 | Browser | 旧代理设置和语音预览行为。 |
| TC-BROWSER-046、TC-FILE-OPEN-038 | Windows Native | 前台直连时后台身份的离开复核、取消后保留原页面，以及 Markdown 路由。 |

当前新增用例需要与集成源码匹配的 Windows 实测回执。单测和目录审计不会证明应用实际重启、正式 Core-only 打包、真实网络出口，或整个应用进程没有装载浏览器引擎。跨平台与发布门槛独立保留。
