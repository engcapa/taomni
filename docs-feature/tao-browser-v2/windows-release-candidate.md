# Windows x64 公网发行候选

2027-01-01 · [工作台](compact-workbench.md) · [联网范围](public-workbench.md) · [G-CEF-01](g-cef-01-review.md)

## v0.6.15 平台规则

本次发布要求 Windows、Linux 和 macOS 的 x86_64、ARM64 共六份签名包。工作流按目标固定 CEF 158.0.7 SDK 及其 SHA-256。签名前校验宿主、客户端架构和上游运行文件。macOS 使用固定证书从内到外签署库、框架、辅助应用和主应用，再更新包内文件清单。Linux 保留 Chromium 用户命名空间沙箱。Windows ARM64 使用独立的引导程序和 libcef 摘要。所有平台都由 Core 验证离线签名和安装文件。

### Windows x64 托管构建

[对照构建 53168621985](https://github.com/engcapa/taomni/actions/runs/53168621985) 在 Windows Server 2022 镜像 20261213.394.1，Visual Studio 17.14.46，MSVC 19.44.35230.0 上构建原始提交 `0d67fa60f` 和两次六平台候选。三份 DLL 一致，SDK 归档校验未变。发布校验采用以下固定值。

| 项目 | SHA-256 |
| --- | --- |
| taomni_browser.dll，1,246,208 字节 | `9962aa1a4058fb0c761edac08049adf9bf0516eae48212818c07b26cbfd25aa1` |
| cef-index.json，236 项 | `6c343ba765cffa9d2c50b443d56f0016650f6f3e66788e5795072203c053f1e1` |
| runtime/ 文件校验表 | `ad91d3df6c2f3807f1f6259cfa16e837a2ef23e8cfe711efb7d4500360a0080d` |

下述记录仅描述早期 Windows x64 资格验证。其他架构的功能结果需单独查阅对应工作流。

## 早期发布状态

Windows x64 首发候选支持普通 HTTP 和 HTTPS 公网浏览，地址栏不依赖验收站点列表。按 2027-01-01 的首发决定，[源清单](../../src-tauri/plugins/tao-browser/module.json)将 0.1.0 声明为 stable，最低 Core 为 0.6.15。用户仍需安装并启用插件。旧控制包只保留本地设置权限。正式签名和目录发布尚未执行。该轮候选仅验证 Windows x64。

### 其他平台对首发的影响

[Linux 与 macOS 专项](https://github.com/engcapa/taomni/actions/runs/53120326345)的原生用例通过 18/18，界面用例通过 32/34。两个失败都是 TC-BV2-DRAFT-002，和[上次运行](https://github.com/engcapa/taomni/actions/runs/53114584769)一样在第 3 步寻找旧侧栏入口。跨窗草稿移交尚未验证，失败发生在启动 CEF 之前。新工作台、代理设置和对话框用例通过。

[扩展回归](https://github.com/engcapa/taomni/actions/runs/53120341020)通过 611/627。macOS 的三个离线 HTML 预览失败在 [010 界面](https://github.com/engcapa/taomni/actions/runs/53129753862)、[010 原生](https://github.com/engcapa/taomni/actions/runs/53133596644)和 [009 原生](https://github.com/engcapa/taomni/actions/runs/53135142947)复测通过。其他 13 个失败涉及 TAOffice、代码工作区，以及 macOS 设置中无效代理端口错误提示。没有发现它们阻断 Windows 从设置打开插件、访问网页和关闭页面。这些是此前提交的结果，不作为本次提交的跨平台通过证明。

### 联网权限

1. [签名工具](../../scripts/plugin-package/src/browser.rs)从受信源码读取模块声明。平台限定为 Windows x64，权限为 `fs.dataDir` 和 `network.egress`。名称、入口、命令、数据目录和备份范围必须与[发行约定](../../src-tauri/crates/taomni-browser-routing/src/windows_release.rs)一致。
2. [Core](../../src-tauri/src/plugin/verify/package.rs)用内置公钥验证签名，检查全包摘要、清单和运行文件。安装后再次验证。测试密钥没有正式权限。通用插件 IPC 不能分配网页通道，只有当前启用的工作台能取得绑定窗口、身份和版本的页面。
3. `windows-cef-release` 宿主使用编译期固定的公开运行清单。清单仅含 CEF 版本和文件，未写入 QA 站点或代理端口。只允许从当前版本安装路径启动。每个页面继续接受 AppContainer、网络服务 SID 和完整性、GPU 沙箱、进程树与出口检查。代理失败时禁止回退直连。

## 组装与核对

[模块发行工作流](../../.github/workflows/release-modules.yml)在无签名凭据的 Windows 构建任务中编译宿主和 CEF 客户端。[SDK 检查](../../scripts/browser-v2/verify_cef_windows.py)固定 CEF 158.0.7、Chromium 158.0.8127.108、压缩包长度与摘要，检查 LICENSE.txt 和 CREDITS.html。构建脚本只从已验证的归档提取需要的文件。MSVC 的路径映射使不同临时目录中的 `__FILE__` 一致。

[组装脚本](../../src-tauri/plugins/tao-browser/packaging/windows.py)在复制前后核对 236 个文件，其中 235 个与已安装工作台的上游文件逐字节相同。独立前端构建绑定模块源码、构建工具版本及 index.js。受信任务先执行 `--inspect-browser`，再在单独的签名步骤中复查全部文件并签名。仓库内的 provisional 声明会在发布计划和签名检查两处被拒绝。

本机使用 Windows 11 专业版 10.0.26300、x64、Visual Studio 2022 17.14.47、MSVC 19.44.35230。两次在不同空目录中从同一份已校验的 SDK 归档重建得到同一 DLL。GitHub Windows 构建若与锁定的 CEF 运行清单有任何字节差异，任务应停止，先核对工具链与供应链变更。

## 0.1.0 正式配置的强退恢复

合入 `origin/main` 的 `1ea47ac43` 后，`e9079553b` 引入 Windows 安装副本的恢复凭据。Core 的 [强退测试](../../src-tauri/src/plugin/verify/cef_windows_qa/public_release.rs)在必应页面已绘出、页面通道仍打开时终止整个隔离作业。w222、w224 的首次页面都成功，确认作业成员归零后立即重开失败。w224 捕获到 Windows 错误 5。w225 在受控页面将进程检查和文件检查分开，首次进程检查被拒绝，文件均能独占打开，等待 20 毫秒后再次查询进程成功。

`3b9251802` 的[进程检查](../../src-tauri/plugins/tao-browser/src/pages/windows/installed/runtime/recovery/processes.rs)仅在查询返回 `ERROR_ACCESS_DENIED` 时重取完整进程快照，最多额外等待 630 毫秒。发现同一映像仍运行、持续拒绝查询或其他错误时均停止回收。[恢复逻辑](../../src-tauri/plugins/tao-browser/src/pages/windows/installed/runtime/recovery.rs)持有独占资料锁，核对资料代次、随机标识、文件与目录身份、236 项摘要、启动目录及空网络容器。用户偏好和 CEF 资料不在回收范围。旧版无凭据残留、生成凭据前中断或出现未知文件时保留现场。

本机使用 `windows-cef-release`、生产前端和仓库正式清单。组装未启用 `--rehearsal`，签名工具通过 `browser_stable_package` 执行正式声明和内容检查，签名使用一次性测试密钥。只在隔离的测试构建中接受该密钥。归档不可发布。

| 本次文件 | SHA-256 |
| --- | --- |
| Windows x64 宿主 | `d714931a6ae31ab2000241913f1ff6a348692fa82c449c4068ebee3694e4690f` |
| 测试包，198,783,328 字节 | `cf6ff49c711b6673e2ab4f7d41c2742a67e2869cfa04bf0d582ed350c0aefcf2` |

### 本机复测

- 受控页面复测 w226 通过。活跃宿主、错误资料代次、未知文件均阻止回收。用新宿主重开页面后核对绘制内容、原资料和旧副本清理，确认 5 个子进程退出。三项恢复单测通过，包括持续拒绝访问时停止回收。
- 同一版本的首次公网复测已完成强退、资料恢复和必应二次绘制。测试在收到页面关闭应答后立即终止宿主，导致资料锁残留，w226 公网复测记为失败。页面通道还需等待最后一个 CEF 退出应答和进程检查。修正测试后最多等 15 秒，并要求同一个宿主仍能响应。此处没有改动发行宿主或页面协议。
- w227 通过。正式公钥拒绝测试包，隔离测试公钥通过验签后由 Core 安装并激活。宿主拒绝回环地址，随后两次通过认证页面通道访问 `https://cn.bing.com/`。分别在 2,175 和 2,189 毫秒取得非空画面，取样均为 179 色。中途终止整个宿主作业并确认成员归零，重开前已回收旧副本，偏好逐字节一致。正常关闭后 224 毫秒释放资料锁，原宿主仍在，卸载保留偏好并清理本次隔离目录。这些时间只描述本机单次观察。
- w228 以同一归档在另一份空资料目录中连续复测通过。首次和强退重开后分别为 2,277 和 2,098 毫秒，均取样到 179 色。正常关闭后 223 毫秒释放资料锁，原宿主响应、进程树回收、卸载和偏好保留检查均通过。两轮使用的安装包对应 `3b9251802`，关闭顺序的测试修正见 `60e7308fd`。
- 本次从 Core 通用安装器、宿主 IPC 到 CEF 页面通道执行，未用桌面自动化驱动工作台。TC-BV2-WIN-005 已增加跨标签资料锁与重启后新锁的检查。该用例与 TC-BV2-001 已纳入本次选择计划，未将计划计为执行结果。

## 早期演练的构建记录

| 对象 | SHA-256 |
| --- | --- |
| CEF minimal 归档 | `023833365c59078555fc083642083dfdd047213bc91f2fbf54074089bfc3e9af` |
| taomni_browser.dll | `2f65e9fbe48bb92ffa92c310071a670db3fd52f028f5973334543e0d649e7736` |
| cef-index.json | `180d8efaa44d1a5444f90273ad894acb74c1667952a4627e293c2a1803cecf71` |
| Windows Release 宿主 | `5e522380dac41d71004f45557f42ae69411c53078e1ba099c7e9cab39f9b038c` |
| 前端 index.js | `8dff7982e2a080fc2fd10ce72017f6785030d6b0ac35599736eae301cf480f26` |
| 隔离测试包，198,760,380 字节 | `2befae80fa0564a14c3b4a669e31ef28c76d6a65dfe63cd93393f20d70010834` |

## 早期演练范围

- 组装演练只在临时目录模拟 0.1.0 正式声明，最低 Core 0.6.15 仅为演练输入。240 个文件经过检查，封装时再加入 SHA256SUMS。前端遭替换、工具版本错误、额外运行文件、未批准的源声明均被拒绝。没有读取发行私钥。
- `7e8630944` 的 Windows QA Release 通过 TC-BV2-001。w206 的 8 步和 12 个附件确认，冒充正式插件并申请联网权限的未签名模块在重启前后均未启用。发行和测试两种构建各自验证了端口规则，组装工具也拒绝了实际编译的测试宿主。
- 上一份测试包 `e23797c1099956d12d3402b384b20b62c10b8ac6f0932c5001a6848d1d76954e` 通过安装、篡改运行清单后拒绝加载、激活指针不变和恢复后重新验签。新包仅改变宿主以及对应的 SHA256SUMS。已独立复核两个归档全部 240 项摘要、清单和前端。
- [公网演练](../../src-tauri/src/plugin/verify/cef_windows_qa/public_release.rs)使用一次性公钥，经 Core 通用安装器激活实际宿主。正式公钥拒绝测试签名。引擎拒绝回环 URL，再经认证页面通道打开必应中文站，核对 HTTPS 来源、导航完成、非空内容画面、关闭应答和进程退出。该验证直接调用 Core 的宿主接口，工作台键鼠证据来自下述独立运行。
- public206 已收到内容并完成宿主退出，直接清理临时资料时 Windows 返回共享冲突 32，记录为失败。旧安装的 243 个代码与证明文件已按字节核对后回收。约 19.3 MB 的旧临时资料清理被本机自动审批拒绝。
- public207 用同一份包复测，先释放宿主，再由正式安装器执行卸载。确认卸载状态、版本与运行目录消失、偏好设置逐字节保留，最终清理新建的隔离资料。观察到从发出导航请求到收到取样包含 179 色的画面为 2,796 ms。单次观察不能用于推算 p95。测试记录与签名材料保留在本地，不进入发行目录。
- 工作台 `1d339ce7c` 的签名 QA 版本通过 22 个公网首页、代理和 TLS、真实键鼠与精确中文输入检查。本次只复测有问题的链路，未重复操作系统输入、证书和提权验证。

## 双版本离线演练

在同一台 Windows x64 设备上，使用上述 0.1.0 宿主，从隔离源码副本编译 0.1.1 宿主。版本工具只对副本的模块清单和 Cargo 版本做补丁升级，锁文件只有该包的版本变更。两个宿主均启用 `windows-cef-release`。逐项核对两份归档中的 240 项校验值，差异仅为宿主和模块清单。两份归档分别包含自己的 SHA256SUMS，前端与 236 个运行文件完全一致。

| 演练对象 | SHA-256 |
| --- | --- |
| 0.1.1 Windows 宿主 | `f0dcd92d67bf899aafb53c4dda892ef717640e84a5b99680089b39f9b9887327` |
| 0.1.1 测试包，198,760,250 字节 | `efea71ec9527af93936fcfa9b0958315977db9142d0b0ef7dcb3757e83f2d5a4` |

[打包测试](../../scripts/plugin-package/src/browser.rs)的 `browser_upgrade_rehearsal` 从 `TAOMNI_BROWSER_REHEARSAL` 下的 `initial/payload` 和 `upgrade/payload` 读取两份组装结果，使用同一个一次性签名身份，测试输出分别放在相邻的 `test-only` 目录。Core 的[切换测试](../../src-tauri/src/plugin/verify/cef_windows_qa/public_release/lifecycle.rs)限定在仓库的本地 QA 目录，分别通过 `TAOMNI_BROWSER_RELEASE_HOST_SHA256` 和 `TAOMNI_BROWSER_UPGRADE_HOST_SHA256` 对照编译产物。两项测试都需显式选择，不向桌面程序提供测试密钥。

本次 `browser_release_upgrade_rollback` 通过。正式公钥拒绝了两份测试签名。Core 使用同一个测试公钥验证两版安装内容，每次从磁盘重新读取活动指针，通过实际宿主 IPC 确认 0.1.0 → 0.1.1 → 0.1.0。初次启动经 `browser/edit` 创建第二个身份。升级和回退后，宿主返回的全部设置和偏好文件字节均与初次保存结果一致。常规降级校验拒绝旧版。破坏旧版运行清单后回退前的验签失败，活动指针仍指向新版。恢复原文件并验签后才显式执行回退。本次临时资料已移除。

演练覆盖 Core 安装器、验签、版本指针与宿主握手。它不打开网页，未经过正式在线目录与最终发行密钥，也不代替已发布版本的整机升级与回退。

## 上线前

保留 [G-CEF-01 的逐项评审](../tao-browser-v2-design.md#41-gate-g-cef-01进入完整产品开发前)。需补齐整机异常退出、跨屏 DPI、性能样本和预算批准，以及许可、安全更新和支持范围评审。内核观察的 13 次 IPv6 选址均未发包，严格检查仍保留引擎退出码 5，详见[内核记录](windows-installed-workbench.md)。不可将本机结果外推到 Windows 10。

首发采用 [Release Bundle](../../.github/workflows/release.yml) 的联合发布模式，选择 `release_mode=joint` 和 `modules=tao-browser`，同时交付 Core 0.6.15 和独立插件。若单独发布插件，需先确保兼容 Core 已发布。正式发布仍需模块、目录、更新三类签名和实际发行版本的安装、升级及回退证据。自研 Windows PE 按产品决定不额外签 Authenticode。CEF 更新须重新校验 SDK、许可文件、客户端和运行清单，并同步受信签名工具与 Core 的准入摘要。
